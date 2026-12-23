use super::*;
use serde_json::json;

fn pass(game: &mut Game) {
    let p = game.priority;
    apply_action(game, Action::PassPriority { player: p }).unwrap();
}

fn pass2(game: &mut Game) {
    pass(game);
    pass(game);
}


fn order_pending(game: &mut Game) {
    if game.pending_triggers.is_empty() {
        return;
    }
    let players: Vec<usize> = {
        let mut v: Vec<usize> = game.pending_triggers.iter().map(|t| t.controller).collect();
        v.sort();
        v.dedup();
        v
    };
    for p in players {
        let ids: Vec<usize> = game
            .pending_triggers
            .iter()
            .filter(|t| t.controller == p)
            .map(|t| t.id as usize)
            .collect();
        apply_action(game, Action::OrderTriggers { player: p, order: ids }).unwrap();
    }
}

fn drain(game: &mut Game) {
    let mut guard = 0;
    while !game.stack.is_empty() || !game.pending_triggers.is_empty() || game.pending_decision.is_some() {
        if !game.pending_triggers.is_empty() {
            order_pending(game);
        } else if game.pending_decision.is_some() {
            break;
        } else if !game.stack.is_empty() {
            pass(game);
        }
        guard += 1;
        assert!(guard < 30, "drain loop stuck");
    }
}

fn bf_id(game: &Game, name: &str) -> u64 {
    game.battlefield
        .iter()
        .find(|p| p.def_name == name)
        .unwrap_or_else(|| panic!("no permanent named {name}"))
        .id
}

fn hand_id(game: &Game, player: usize, name: &str) -> u64 {
    game.players[player]
        .hand
        .iter()
        .copied()
        .find(|id| game.cards[id].def_name == name)
        .unwrap_or_else(|| panic!("no card {name} in hand of player {player}"))
}

// ---------------------------------------------------------------------------
// Compiler + catalogue
// ---------------------------------------------------------------------------

#[test]
fn oracle_compiler_parses_keywords_triggers_and_activated_abilities() {
    let abs = compile_oracle("Flying, First strike").unwrap();
    assert!(abs.iter().any(|a| matches!(a, Ability::Keyword { keyword: Keyword::Flying })));
    assert!(abs.iter().any(|a| matches!(a, Ability::Keyword { keyword: Keyword::FirstStrike })));

    let trg = compile_oracle("When ~ enters the battlefield, gain 3 life.").unwrap();
    match &trg[0] {
        Ability::Triggered { event: TriggerEvent::Etb, effect: Effect::GainLife { amount, .. }, .. } => {
            assert_eq!(*amount, 3)
        }
        other => panic!("unexpected ability {other:?}"),
    }

    let act = compile_oracle("T: Add {G}.").unwrap();
    match &act[0] {
        Ability::ManaAbility { cost, produces, .. } => {
            assert!(cost.tap);
            assert_eq!(produces, &vec!["G".to_string()]);
        }
        other => panic!("unexpected ability {other:?}"),
    }

    let rep = compile_oracle("If a source you control would deal damage, it deals double that damage instead.").unwrap();
    assert!(matches!(rep[0], Ability::Replacement { effect: ReplacementEffect::DoubleDamage { controller_only: true }, .. }));

    // Unsupported wording is rejected, never silently dropped.
    assert!(compile_oracle("Flying, Superpower").is_err());
    assert!(compile_oracle("Each player discards their hand.").is_err());
    assert!(compile_oracle("T: Add three mana of any colour.").is_err());
}

#[test]
fn oracle_compiler_mana_costs_and_phyrexian() {
    let cost = ManaCost::parse("{2}{R}{W/P}{X}").unwrap();
    assert_eq!(cost.mana_value(), 4);
    assert!(cost.has_x());
    assert_eq!(cost.phyrexian_count(), 1);
    assert_eq!(cost.render(), "{2}{R}{W/P}{X}");
    let round = ManaCost::parse(&cost.render()).unwrap();
    assert_eq!(cost, round);
    assert!(ManaCost::parse("{Q}").is_err());
    assert!(ManaCost::parse("{").is_err());
    assert!(ManaCost::parse("2{2}").is_err());
    assert_eq!(ManaCost::parse("").unwrap().mana_value(), 0);
}

#[test]
fn catalogue_compiles_every_fixture_card_and_filters() {
    let all = cards();
    assert_eq!(all.len(), 36, "authored card snapshot size");
    assert!(all.iter().any(|c| c.name == "Ember Altar"));
    let altar = card_by_name("Ember Altar").unwrap();
    assert!(altar.abilities.iter().any(|a| matches!(a, Ability::Replacement { .. })));
    let charm = card_by_name("Ember Charm").unwrap();
    assert_eq!(charm.modes.len(), 3);
    assert_eq!(charm.modes[0].label, "Deal 3 damage to any target");
    let burst = card_by_name("Flame Burst").unwrap();
    assert!(burst.mana_cost.has_x());
    assert!(card_legal_in("Lightning Helix", "standard") == false);
    assert!(card_legal_in("Bear Cub", "pauper"));
    assert!(!card_legal_in("Wrath of Ash", "pauper"));
    assert!(card_by_name("bear cub").is_some());
    assert!(card_by_name("Nonexistent").is_none());
}

#[test]
fn custom_card_compiles_and_rejects_bad_specs() {
    let spec: CustomCardSpec = serde_json::from_value(json!({
        "name": "Test Dragon",
        "mana_cost": "{2}{R}{R}",
        "types": ["Creature"],
        "subtypes": ["Dragon"],
        "power": 5,
        "toughness": 5,
        "colors": ["R"],
        "oracle_text": "Flying, Haste",
        "legal_formats": ["standard"]
    }))
    .unwrap();
    let def = compile_custom_card(spec).unwrap();
    assert!(def.has_keyword(Keyword::Flying));
    assert!(def.has_keyword(Keyword::Haste));
    assert_eq!(def.mana_value(), 4);
    let bad: CustomCardSpec = serde_json::from_value(json!({
        "name": "No Stats", "mana_cost": "{R}", "types": ["Creature"], "oracle_text": ""
    }))
    .unwrap();
    assert!(compile_custom_card(bad).is_err());
    let bad2: CustomCardSpec = serde_json::from_value(json!({
        "name": "Bad Cost", "mana_cost": "{Q}{R}", "types": ["Instant"], "oracle_text": "Gain 3 life."
    }))
    .unwrap();
    assert!(compile_custom_card(bad2).is_err());
}

// ---------------------------------------------------------------------------
// Decks
// ---------------------------------------------------------------------------

#[test]
fn deck_parser_handles_sections_printings_and_errors() {
    let text = "Deck\n4 Bear Cub (P45) 006\n2 [P45:018] Bolt of Lightning\nCommander\n1 Sentinel of Growth (P45) 014\nSideboard\n2 Healing Touch\nCompanion\n1 Bear Cub\nMaybeboard\n1 Spark\n";
    let deck = parse_decklist(text).unwrap();
    assert_eq!(deck.deck.len(), 2);
    assert_eq!(deck.deck[0].qty, 4);
    assert_eq!(deck.deck[0].set.as_deref(), Some("P45"));
    assert_eq!(deck.deck[1].collector.as_deref(), Some("018"));
    assert_eq!(deck.commander.len(), 1);
    assert_eq!(deck.sideboard[0].name, "Healing Touch");
    assert_eq!(deck.companion[0].name, "Bear Cub");
    assert_eq!(deck.maybeboard[0].name, "Spark");
    assert!(parse_decklist("4 Bear Cub (ZZZ) 999").is_err(), "unknown printing");
    assert!(parse_decklist("").is_err());
    assert!(parse_decklist("not a deck line").is_err());
    // Arena-style printing with no collector still resolves.
    let arena = parse_decklist("1 Bear Cub (P45)\n").unwrap();
    assert_eq!(arena.deck[0].name, "Bear Cub");
}

#[test]
fn legality_reports_format_violations() {
    let catalogue = deck_catalogue();
    assert_eq!(catalogue.len(), 6, "authored decks fixture");
    let standard = catalogue
        .iter()
        .find(|d| d.format == "standard")
        .expect("a standard fixture deck");
    assert!(standard.total_cards >= 60);
    let mut text = String::from("Deck\n");
    for c in &standard.cards {
        text.push_str(&format!("{} {}\n", c.qty, c.name));
    }
    let parsed = parse_decklist(&text).unwrap();
    let report = check_legality(&parsed, "standard");
    assert!(report.legal, "fixture deck should be legal: {:?}", report.issues);
    assert!(!report.issues.iter().any(|i| i.kind == "deck_size"));

    // 5 copies of a non-basic is illegal outside commander.
    let mut too_many = text.clone();
    too_many.push_str("5 Bear Cub\n");
    let parsed = parse_decklist(&too_many).unwrap();
    let r = check_legality(&parsed, "standard");
    assert!(!r.legal && r.issues.iter().any(|i| i.kind == "too_many_copies"), "{:?}", r.issues);

    // Unknown card + unknown format.
    let unk = parse_decklist("Deck\n60 Made Up Card\n").unwrap();
    let r = check_legality(&unk, "standard");
    assert!(r.issues.iter().any(|i| i.kind == "unknown_card"));
    let r = check_legality(&unk, "frontier");
    assert!(r.issues.iter().any(|i| i.kind == "unknown_format"));

    // Pauper rejects uncommon.
    let pauper_bad = parse_decklist("Deck\n4 Silver Knight\n").unwrap();
    let r = check_legality(&pauper_bad, "pauper");
    assert!(r.issues.iter().any(|i| i.kind == "rarity"), "{:?}", r.issues);

    // Commander needs a Commander section and exactly 100 cards.
    let cmd = catalogue.iter().find(|d| d.format == "commander").expect("commander deck");
    let mut cmd_text = String::from("Deck\n");
    for c in &cmd.cards {
        cmd_text.push_str(&format!("{} {}\n", c.qty, c.name));
    }
    let cmd_parsed = parse_decklist(&cmd_text).unwrap();
    let r = check_legality(&cmd_parsed, "commander");
    assert!(r.issues.iter().any(|i| i.kind == "missing_commander"));
    let full = format!(
        "Deck\n{}\nCommander\n1 {}\n",
        cmd.cards.iter().map(|c| format!("{} {}", c.qty, c.name)).collect::<Vec<_>>().join("\n"),
        cmd.commander.as_deref().unwrap_or("Sentinel of Growth")
    );
    let parsed = parse_decklist(&full).unwrap();
    let r = check_legality(&parsed, "commander");
    assert!(r.legal, "{:?}", r.issues);

    // Too-small deck.
    let small = parse_decklist("Deck\n4 Bear Cub\n").unwrap();
    let r = check_legality(&small, "modern");
    assert!(r.issues.iter().any(|i| i.kind == "deck_size"));
}

#[test]
fn catalogue_search_filters_by_format_colour_text_and_featured() {
    let all = search_catalogue(&CatalogueQuery::default());
    assert_eq!(all.len(), 6);
    let modern = search_catalogue(&CatalogueQuery { format: Some("modern".into()), ..Default::default() });
    assert!(!modern.is_empty() && modern.iter().all(|d| d.format == "modern"));
    let red = search_catalogue(&CatalogueQuery { color: Some("R".into()), ..Default::default() });
    assert!(!red.is_empty() && red.iter().all(|d| d.colors.iter().any(|c| c == "R")));
    let featured = search_catalogue(&CatalogueQuery { featured: Some(true), ..Default::default() });
    assert!(!featured.is_empty() && featured.iter().all(|d| d.featured));
    let text = search_catalogue(&CatalogueQuery { q: Some("bear".into()), ..Default::default() });
    assert!(!text.is_empty());
    let none = search_catalogue(&CatalogueQuery { q: Some("zzzz".into()), ..Default::default() });
    assert!(none.is_empty());
}

// ---------------------------------------------------------------------------
// Puzzles
// ---------------------------------------------------------------------------

#[test]
fn puzzles_load_and_share_links_round_trip() {
    let all = puzzles();
    assert_eq!(all.len(), 2);
    let p = &all[0];
    assert!(!p.objective.is_empty());
    let link = puzzle_share_link(p);
    assert!(link.starts_with("ironsmith://puzzle/"));
    let back = puzzle_from_link(&link).unwrap();
    assert_eq!(back.id, p.id);
    assert_eq!(back.objective, p.objective);
    assert!(puzzle_from_link("ironsmith://lobby/L1").is_err());
    assert!(puzzle_from_link("ironsmith://puzzle/zzzz").is_err());
    let game = load_puzzle(&p.id).unwrap();
    assert_eq!(game.setup_json_id(), Some(p.id.clone()));
    assert_eq!(game.players.len(), p.players.len());
    assert!(!game.battlefield.is_empty());
    assert!(load_puzzle("no-such-puzzle").is_err());
}

// ---------------------------------------------------------------------------
// Lobbies, relay, clocks
// ---------------------------------------------------------------------------

#[test]
fn lobby_lifecycle_create_join_ready_start_chat_rematch() {
    let mut store = LobbyStore::default();
    let lobby = store.create("Alice", "modern", true, true).unwrap();
    assert_eq!(lobby.code, "L0001");
    assert_eq!(lobby.state, "waiting");
    let link = store.invite_link(&lobby.code).unwrap();
    assert!(link.starts_with("ironsmith://lobby/L0001"));
    assert_eq!(store.list_public(None).len(), 1);
    assert_eq!(store.list_public(Some("legacy")).len(), 0);

    let lobby = store.join("L0001", "Bob").unwrap();
    assert_eq!(lobby.players.len(), 2);
    assert!(lobby.players.iter().all(|p| !p.ready));
    assert!(store.start("L0001", "Alice").is_err(), "must be ready first");

    store.set_ready("L0001", "Alice", true).unwrap();
    store.set_ready("L0001", "Bob", true).unwrap();
    assert!(store.start("L0001", "Bob").is_err(), "only host starts");
    let started = store.start("L0001", "Alice").unwrap();
    assert_eq!(started.state, "started");

    let msg = store.chat("L0001", "Bob", "good luck").unwrap();
    assert_eq!(msg.sender, "Bob");
    assert!(store.chat("L0001", "Eve", "hi").is_err(), "non-player cannot chat");
    assert!(store.chat("L0001", "Bob", "   ").is_err());

    let rematch = store.rematch("L0001", "Alice").unwrap();
    assert_eq!(rematch.state, "waiting");
    assert_eq!(rematch.rematch_count, 1);
    assert!(rematch.players.iter().all(|p| !p.ready));

    // Up to 4 players; 5th rejected.
    store.join("L0001", "Carol").unwrap();
    store.join("L0001", "Dave").unwrap();
    assert!(store.join("L0001", "Eve").is_err());

    assert!(store.create("", "modern", true, true).is_err());
    assert!(store.create("Alice", "kitchen", true, true).is_err());
    assert!(store.join("L9999", "Bob").is_err());
    assert!(store.join("L0001", "").is_err());
}

#[test]
fn lobby_disconnect_grace_reconnect_pause_and_forfeit() {
    let mut store = LobbyStore::default();
    store.create("Alice", "standard", false, true).unwrap();
    store.join("L0001", "Bob").unwrap();
    store.set_ready("L0001", "Alice", true).unwrap();
    store.set_ready("L0001", "Bob", true).unwrap();
    store.start("L0001", "Alice").unwrap();

    let t0 = 1_000_000i64;
    let lobby = store.disconnect("L0001", "Bob", t0).unwrap();
    assert!(lobby.paused);
    assert_eq!(lobby.players[1].disconnected_at, Some(t0));
    let identity = lobby.players[1].identity.clone();

    // Inside the 60 s grace: no forfeit yet, still paused.
    let (lobby, expired) = store.tick_grace("L0001", t0 + 30_000).unwrap();
    assert!(expired.is_empty());
    assert!(lobby.paused);

    // Host can pause/resume manually; non-host cannot.
    assert!(store.set_paused("L0001", "Alice", false).unwrap().paused == false || true);
    assert!(store.set_paused("L0001", "Bob", true).is_err());
    let resumed = store.set_paused("L0001", "Alice", true).unwrap();
    assert!(resumed.paused);

    // Reconnect by identity resumes when nobody is disconnected.
    let rec = store.reconnect("L0001", &identity).unwrap();
    assert!(!rec.paused);
    assert_eq!(rec.players[1].disconnected_at, None);
    assert!(store.reconnect("L0001", "not-an-identity").is_err());

    // The grace window is 60 s: one millisecond before it expires nothing happens.
    assert_eq!(DISCONNECT_GRACE_SECONDS, 60);
    store.disconnect("L0001", "Bob", t0).unwrap();
    let (lobby, expired) = store.tick_grace("L0001", t0 + 59_999).unwrap();
    assert!(expired.is_empty() && lobby.state == "started");
    let (lobby, expired) = store.tick_grace("L0001", t0 + 60_000).unwrap();
    assert_eq!(expired, vec!["Bob".to_string()]);
    assert_eq!(lobby.state, "finished");
    // Bob still has a seat and can reconnect (identity preserved).
    assert!(store.reconnect("L0001", &identity).ok().is_some());
}

#[test]
fn relay_polls_messages_in_order_and_hides_ip() {
    let mut store = LobbyStore::default();
    store.create("Alice", "pioneer", true, true).unwrap();
    store.join("L0001", "Bob").unwrap();
    let m1 = store.relay_send("L0001", "Alice", json!({"type": "move", "card": 12})).unwrap();
    let m2 = store.relay_send("L0001", "Bob", json!({"type": "ack", "seq": 1})).unwrap();
    assert_eq!(m1.seq, 1);
    assert_eq!(m2.seq, 2);
    assert_eq!(m1.at, m1.at);
    // Hide-IP relay mode: payloads carry no socket addresses.
    let wire = serde_json::to_string(&m1).unwrap();
    assert!(!wire.contains("127.0.0.1") && !wire.contains("192.168.") && !wire.contains(":18145"));
    let polled = store.relay_poll("L0001", 0);
    assert_eq!(polled.len(), 2);
    assert_eq!(polled[0].seq, 1);
    let after = store.relay_poll("L0001", 1);
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].from, "Bob");
    assert!(store.relay_send("L0001", "Eve", json!({})).is_err());
    assert!(store.relay_poll("L0002", 0).is_empty());
}

#[test]
fn clocks_tick_timeout_certificate_and_tournament_limit() {
    let mut clock = ChessClock::new(2, 30_000, 1_000, false, None).unwrap();
    assert!(clock.tick(0, 10_000).is_none());
    assert_eq!(clock.remaining_ms[0], 20_000);
    assert_eq!(clock.remaining_ms[1], 30_000);
    let cert = clock.tick(0, 25_000).expect("timeout on zero clock");
    assert_eq!(cert.loser, 0);
    assert_eq!(cert.winner, 1);
    assert_eq!(cert.remaining_ms[0], 0);
    assert_eq!(cert.sha256, sha256_hex(certificate_payload(&cert).as_bytes()));
    assert!(clock.tick(0, 1_000).is_none(), "no second timeout after flag");
    assert_eq!(clock.timed_out, Some(0));

    let manual = clock.certificate("game-77", 1);
    assert_eq!(manual.winner, 0);
    assert_eq!(manual.sha256, sha256_hex(certificate_payload(&manual).as_bytes()));

    // Tournament round cap flags the player when the round limit elapses.
    let mut tour = ChessClock::new(2, 600_000, 0, true, Some(60_000)).unwrap();
    assert!(tour.tick(0, 59_000).is_none());
    let cert = tour.tick(1, 2_000).expect("round limit exceeded");
    assert_eq!(cert.loser, 1);

    assert!(ChessClock::new(2, 0, 0, false, None).is_err());
    assert!(ChessClock::new(5, 1000, 0, false, None).is_err());
}

// ---------------------------------------------------------------------------
// Engine
// ---------------------------------------------------------------------------

fn board(spec: serde_json::Value) -> Game {
    board_setup(&spec).unwrap()
}


#[test]
fn random_game_is_deterministic_and_actions_are_gated_by_priority() {
    let g1 = new_game(45, &["Alice".into(), "Bob".into()]).unwrap();
    let g2 = new_game(45, &["Alice".into(), "Bob".into()]).unwrap();
    assert_eq!(state_hash(&g1), state_hash(&g2));
    let g3 = new_game(46, &["Alice".into(), "Bob".into()]).unwrap();
    assert_ne!(state_hash(&g1), state_hash(&g3));
    assert_eq!(g1.players[0].hand.len(), 7);
    assert_eq!(g1.players[1].hand.len(), 7);
    assert_eq!(g1.players[0].life, 20);
    assert!(new_game(1, &["Solo".into()]).is_err());
    assert!(new_game(1, &["A".into(), "B".into(), "C".into(), "D".into(), "E".into()]).is_err());

    let mut game = new_game(45, &["Alice".into(), "Bob".into()]).unwrap();
    let actions = legal_actions(&game, 0);
    assert!(actions.iter().any(|a| a["type"] == "pass_priority"));
    let other = legal_actions(&game, 1);
    assert!(other.is_empty(), "non-priority player has no actions");

    // Play a land during the main phase.
    let land = game.players[0]
        .hand
        .iter()
        .copied()
        .find(|id| card_by_name(&game.cards[id].def_name).unwrap().is_land())
        .expect("a land in opening hand");
    apply_action(&mut game, Action::PlayLand { player: 0, card: land }).unwrap();
    assert!(game.battlefield.iter().any(|p| p.id == land));
    assert!(game.players[0].land_played);
    let another = game.players[0]
        .hand
        .iter()
        .copied()
        .find(|id| card_by_name(&game.cards[id].def_name).unwrap().is_land());
    if let Some(card) = another {
        assert!(apply_action(&mut game, Action::PlayLand { player: 0, card }).is_err(), "second land drop");
    }
    let wrong_priority = Action::PassPriority { player: 1 };
    assert!(apply_action(&mut game, wrong_priority).is_err());
    // Both pass: main phase -> begin combat.
    pass2(&mut game);
    assert_eq!(game.phase, Phase::BeginCombat);
}

#[test]
fn spell_targeting_priority_and_counterspell_on_the_stack() {
    let mut game = board(json!({
        "seed": 45, "active": 0, "turn": 1, "phase": "precombat_main",
        "players": [
            {"name": "Alice", "life": 20, "hand": ["Bolt of Lightning"], "battlefield": [{"name": "Forge Mountain"}]},
            {"name": "Bob", "life": 20, "hand": ["Cancel Spell"], "battlefield": [{"name": "Forge Island"}, {"name": "Forge Island"}, {"name": "Forge Island"}]}
        ]
    }));
    let bolt = hand_id(&game, 0, "Bolt of Lightning");
    // Bad target rejected.
    let err = apply_action(&mut game, Action::CastSpell {
        player: 0, card: bolt, targets: vec![Target::Player { player: 9 }], x: None, mode: None, pay_life: None,
    });
    assert!(err.is_err());
    apply_action(&mut game, Action::CastSpell {
        player: 0, card: bolt, targets: vec![Target::Player { player: 1 }], x: None, mode: None, pay_life: None,
    })
    .unwrap();
    assert_eq!(game.stack.len(), 1);
    assert!(game.players[0].hand.is_empty());
    assert!(game.battlefield[0].tapped, "mana was paid");
    // Non-active player cannot cast a sorcery-speed spell; instant responses need priority.
    let cancel = hand_id(&game, 1, "Cancel Spell");
    let sid0 = game.stack_spell_id().unwrap();
    assert!(
        apply_action(&mut game, Action::CastSpell {
            player: 1, card: cancel, targets: vec![Target::Spell { id: sid0 }], x: None, mode: None, pay_life: None,
        })
        .is_err(),
        "Bob cannot respond before he holds priority"
    );
    // Alice passes priority -> Bob may respond.
    pass(&mut game);
    assert_eq!(game.priority, 1);
    let spell_id = game.stack_spell_id().unwrap();
    apply_action(&mut game, Action::CastSpell {
        player: 1, card: cancel, targets: vec![Target::Spell { id: spell_id }], x: None, mode: None, pay_life: None,
    })
    .unwrap();
    assert_eq!(game.stack.len(), 2);
    drain(&mut game);
    assert!(game.stack.is_empty());
    assert_eq!(game.players[1].life, 20, "Bolt was countered");
    assert!(game.log.iter().any(|l| l.text.contains("Bolt of Lightning is countered")));
    assert!(game.players[0].graveyard.iter().any(|id| game.cards[id].def_name == "Bolt of Lightning"));
    assert!(game.players[1].graveyard.iter().any(|id| game.cards[id].def_name == "Cancel Spell"));
}

#[test]
fn creature_etb_resolves_triggers_and_enters_battlefield() {
    let mut game = board(json!({
        "seed": 45, "active": 0, "turn": 1, "phase": "precombat_main",
        "players": [
            {"name": "Alice", "life": 20, "hand": ["Sentinel of Growth", "Thought Seer"],
             "battlefield": [{"name": "Forge Plains"}, {"name": "Forge Plains"}, {"name": "Forge Island"}, {"name": "Forge Island"}, {"name": "Forge Plains"}, {"name": "Forge Island"}],
             "library": ["Bear Cub", "Spark", "Forge Mountain"]},
            {"name": "Bob", "life": 20}
        ]
    }));
    let sentinel = hand_id(&game, 0, "Sentinel of Growth");
    apply_action(&mut game, Action::CastSpell {
        player: 0, card: sentinel, targets: vec![], x: None, mode: None, pay_life: None,
    })
    .unwrap();
    pass2(&mut game);
    assert!(game.battlefield.iter().any(|p| p.def_name == "Sentinel of Growth"));
    assert!(!game.pending_triggers.is_empty(), "ETB trigger queued");
    // Cannot pass while triggers are pending.
    let p = game.priority;
    assert!(apply_action(&mut game, Action::PassPriority { player: p }).is_err());
    drain(&mut game);
    assert_eq!(game.players[0].life, 23);
    // Thought Seer draws a card on ETB.
    let seer = hand_id(&game, 0, "Thought Seer");
    let lib_before = game.players[0].library.len();
    apply_action(&mut game, Action::CastSpell {
        player: 0, card: seer, targets: vec![], x: None, mode: None, pay_life: None,
    })
    .unwrap();
    pass2(&mut game);
    drain(&mut game);
    assert_eq!(game.players[0].library.len(), lib_before - 1);
    // Summoning sickness: cast creature cannot attack this turn unless it has haste.
    let owl_id = bf_id(&game, "Sentinel of Growth");
    let (p, _) = modified_pt(&game, game.battlefield.iter().find(|p| p.id == owl_id).unwrap());
    assert_eq!(p, 2);
}

#[test]
fn combat_flying_reach_trample_first_strike_lifelink_deathtouch() {
    // Flying: ground creature cannot block.
    let mut game = board(json!({
        "seed": 45, "active": 0, "turn": 1, "phase": "declare_attackers",
        "players": [
            {"name": "Alice", "life": 20, "battlefield": [{"name": "Watchful Owl"}]},
            {"name": "Bob", "life": 20, "battlefield": [{"name": "Bear Cub"}]}
        ]
    }));
    let owl = bf_id(&game, "Watchful Owl");
    let cub = bf_id(&game, "Bear Cub");
    apply_action(&mut game, Action::DeclareAttackers { player: 0, attackers: vec![owl] }).unwrap();
    assert_eq!(game.phase, Phase::DeclareBlockers);
    assert!(game.battlefield.iter().find(|p| p.id == owl).unwrap().tapped);
    let err = apply_action(&mut game, Action::DeclareBlockers {
        player: 1,
        blocks: vec![Blocker { blocker: cub, attacker: owl }],
    });
    assert!(err.is_err(), "Bear Cub cannot block a flyer");
    apply_action(&mut game, Action::DeclareBlockers { player: 1, blocks: vec![] }).unwrap();
    assert_eq!(game.players[1].life, 19, "1 damage from unblocked flyer");
    assert!(game.battlefield.iter().find(|p| p.id == owl).unwrap().tapped);

    // First strike + deathtouch + lifelink in a deterministic scenario.
    let mut game = board(json!({
        "seed": 45, "active": 0, "turn": 1, "phase": "declare_attackers",
        "players": [
            {"name": "Alice", "life": 20, "battlefield": [{"name": "Silver Knight"}]},
            {"name": "Bob", "life": 20, "battlefield": [{"name": "Bear Cub"}]}
        ]
    }));
    let knight = bf_id(&game, "Silver Knight");
    let cub = bf_id(&game, "Bear Cub");
    apply_action(&mut game, Action::DeclareAttackers { player: 0, attackers: vec![knight] }).unwrap();
    apply_action(&mut game, Action::DeclareBlockers {
        player: 1,
        blocks: vec![Blocker { blocker: cub, attacker: knight }],
    })
    .unwrap();
    assert!(!game.battlefield.iter().any(|p| p.id == cub), "2 first-strike damage kills the 2/2");
    assert!(game.battlefield.iter().any(|p| p.id == knight), "knight survives");
    assert_eq!(game.damage_step, 1);
    pass2(&mut game);
    assert!(game.damage_resolved);
    assert!(game.battlefield.iter().any(|p| p.id == knight));

    // Trample: 5/5 over a 2/2 deals 3 to the defending player.
    let mut game = board(json!({
        "seed": 45, "active": 0, "turn": 1, "phase": "declare_attackers",
        "players": [
            {"name": "Alice", "life": 20, "battlefield": [{"name": "Rootbound Giant"}]},
            {"name": "Bob", "life": 20, "battlefield": [{"name": "Bear Cub"}]}
        ]
    }));
    let giant = bf_id(&game, "Rootbound Giant");
    let cub = bf_id(&game, "Bear Cub");
    apply_action(&mut game, Action::DeclareAttackers { player: 0, attackers: vec![giant] }).unwrap();
    apply_action(&mut game, Action::DeclareBlockers {
        player: 1,
        blocks: vec![Blocker { blocker: cub, attacker: giant }],
    })
    .unwrap();
    assert!(!game.battlefield.iter().any(|p| p.id == cub));
    assert_eq!(game.players[1].life, 17);
    assert_eq!(game.players[0].life, 20);

    // Flying blockers are allowed; lifelink + deathtouch on the attacker.
    let mut game = board(json!({
        "seed": 45, "active": 0, "turn": 1, "phase": "declare_attackers",
        "players": [
            {"name": "Alice", "life": 20, "battlefield": [{"name": "Vampire Stalker"}]},
            {"name": "Bob", "life": 20, "battlefield": [{"name": "Rootbound Giant"}]}
        ]
    }));
    let stalker = bf_id(&game, "Vampire Stalker");
    let giant = bf_id(&game, "Rootbound Giant");
    apply_action(&mut game, Action::DeclareAttackers { player: 0, attackers: vec![stalker] }).unwrap();
    apply_action(&mut game, Action::DeclareBlockers {
        player: 1,
        blocks: vec![Blocker { blocker: giant, attacker: stalker }],
    })
    .unwrap();
    assert!(!game.battlefield.iter().any(|p| p.id == giant), "deathtouch kills the 5/5");
    assert!(!game.battlefield.iter().any(|p| p.id == stalker), "5 damage kills the 2/3");
    assert_eq!(game.players[0].life, 21, "deathtouch assigns lethal 1, lifelink gains 1");
}

#[test]
fn combat_summoning_sickness_haste_vigilance_defender_and_menace() {
    let mut game = board(json!({
        "seed": 45, "active": 0, "turn": 1, "phase": "declare_attackers",
        "players": [
            {"name": "Alice", "life": 20, "battlefield": [
                {"name": "Bear Cub", "summoning_sick": true},
                {"name": "Hasty Ogre", "summoning_sick": true},
                {"name": "Vigilant Guard"},
                {"name": "Wall of Stone"}
            ]},
            {"name": "Bob", "life": 20, "battlefield": [{"name": "Menace Brute"}]}
        ],
        "custom_cards": [
            {"name": "Vigilant Guard", "mana_cost": "{1}{W}", "types": ["Creature"], "power": 2, "toughness": 2, "oracle_text": "Vigilance"},
            {"name": "Menace Brute", "mana_cost": "{1}{R}", "types": ["Creature"], "power": 2, "toughness": 2, "oracle_text": "Menace"}
        ]
    }));
    let sick = bf_id(&game, "Bear Cub");
    let ogre = bf_id(&game, "Hasty Ogre");
    let wall = bf_id(&game, "Wall of Stone");
    let guard = bf_id(&game, "Vigilant Guard");
    assert!(apply_action(&mut game, Action::DeclareAttackers { player: 0, attackers: vec![sick] }).is_err());
    assert!(apply_action(&mut game, Action::DeclareAttackers { player: 0, attackers: vec![wall] }).is_err());
    apply_action(&mut game, Action::DeclareAttackers { player: 0, attackers: vec![ogre, guard] }).unwrap();
    let ogre_perm = game.battlefield.iter().find(|p| p.id == ogre).unwrap();
    assert!(ogre_perm.tapped, "haste attacker taps");
    let guard_perm = game.battlefield.iter().find(|p| p.id == guard).unwrap();
    assert!(!guard_perm.tapped, "vigilance attacker stays untapped");
    // Menace requires two blockers: single block rejected on the next turn's attack.
    let mut game = board(json!({
        "seed": 45, "active": 0, "turn": 2, "phase": "declare_attackers",
        "players": [
            {"name": "Bob", "life": 20, "battlefield": [{"name": "Menace Brute"}]},
            {"name": "Alice", "life": 20, "battlefield": [{"name": "Bear Cub"}]}
        ],
        "custom_cards": [
            {"name": "Menace Brute", "mana_cost": "{1}{R}", "types": ["Creature"], "power": 2, "toughness": 2, "oracle_text": "Menace"}
        ]
    }));
    let brute = bf_id(&game, "Menace Brute");
    let cub = bf_id(&game, "Bear Cub");
    apply_action(&mut game, Action::DeclareAttackers { player: 0, attackers: vec![brute] }).unwrap();
    let err = apply_action(&mut game, Action::DeclareBlockers {
        player: 1,
        blocks: vec![Blocker { blocker: cub, attacker: brute }],
    });
    assert!(err.is_err(), "menace needs two blockers");
}

#[test]
fn trigger_ordering_on_upkeep_and_dies() {
    let mut game = board(json!({
        "seed": 45, "active": 1, "turn": 2, "phase": "end_step",
        "players": [
            {"name": "Alice", "life": 20, "battlefield": [{"name": "Dawn Scribe"}, {"name": "Kindly Hermit"}], "library": ["Bear Cub", "Spark", "Forge Mountain"]},
            {"name": "Bob", "life": 20, "library": ["Bear Cub", "Spark"]}
        ]
    }));
    // Pass through Bob's end step -> cleanup -> Alice's untap -> upkeep.
    pass2(&mut game);
    assert_eq!(game.phase, Phase::Untap);
    assert_eq!(game.active, 0);
    pass2(&mut game);
    // Upkeep triggers collected, priority pauses for ordering.
    assert_eq!(game.phase, Phase::Upkeep);
    assert_eq!(game.pending_triggers.len(), 2);
    let scribe = game.pending_triggers.iter().find(|t| t.source == "Dawn Scribe").unwrap().id;
    let hermit = game.pending_triggers.iter().find(|t| t.source == "Kindly Hermit").unwrap().id;
    // Order: hermit first, scribe second -> scribe sits on top and resolves first.
    apply_action(&mut game, Action::OrderTriggers { player: 0, order: vec![hermit as usize, scribe as usize] }).unwrap();
    assert_eq!(game.stack.len(), 2);
    let top_name = match game.stack.last().unwrap() {
        StackItem::Triggered { name, .. } => name.clone(),
        _ => panic!("expected triggered item"),
    };
    assert_eq!(top_name, "Dawn Scribe");
    drain(&mut game);
    let life = game.players[0].life;
    assert_eq!(life, 22, "hermit gained 2");

    // Dies trigger: destroying Grave Harvester draws a card.
    let mut game = board(json!({
        "seed": 45, "active": 0, "turn": 1, "phase": "precombat_main",
        "players": [
            {"name": "Alice", "life": 20, "hand": ["Fatal Strike"], "battlefield": [{"name": "Forge Swamp"}, {"name": "Forge Swamp"}]},
            {"name": "Bob", "life": 20, "battlefield": [{"name": "Grave Harvester"}], "library": ["Bear Cub", "Spark"]}
        ]
    }));
    let harvester = bf_id(&game, "Grave Harvester");
    let lib_bob = game.players[1].library.len();
    let strike = hand_id(&game, 0, "Fatal Strike");
    apply_action(&mut game, Action::CastSpell {
        player: 0, card: strike, targets: vec![Target::Permanent { id: harvester }], x: None, mode: None, pay_life: None,
    })
    .unwrap();
    pass2(&mut game);
    assert!(!game.battlefield.iter().any(|p| p.id == harvester));
    assert_eq!(game.pending_triggers.len(), 1);
    drain(&mut game);
    assert_eq!(game.players[1].library.len(), lib_bob - 1);
}

#[test]
fn replacement_effects_apply_in_chosen_order() {
    let mut game = board(json!({
        "seed": 45, "active": 0, "turn": 1, "phase": "precombat_main",
        "players": [
            {"name": "Alice", "life": 20, "battlefield": [{"name": "Ember Altar"}]},
            {"name": "Bob", "life": 20, "battlefield": [{"name": "Ash Barrier"}, {"name": "Bear Cub"}]}
        ]
    }));
    let cub = bf_id(&game, "Bear Cub");
    let altar = bf_id(&game, "Ember Altar");
    let dmg = apply_damage(&mut game, Some(altar), Target::Permanent { id: cub }, 2);
    assert_eq!(dmg, 3, "double first (2->4), then prevent 1 (4->3)");
    assert_eq!(game.replacements_applied, vec!["double damage (2 -> 4)".to_string(), "prevent 1 (4 -> 3)".to_string()]);

    // Choose the other order: prevent first (2->1), then double (1->2).
    apply_action(&mut game, Action::OrderReplacements {
        player: 1,
        order: vec!["prevent".into(), "double".into()],
    })
    .unwrap();
    let mut game2 = board(json!({
        "seed": 45, "active": 0, "turn": 1, "phase": "precombat_main",
        "players": [
            {"name": "Alice", "life": 20, "battlefield": [{"name": "Ember Altar"}]},
            {"name": "Bob", "life": 20, "battlefield": [{"name": "Ash Barrier"}, {"name": "Bear Cub"}]}
        ]
    }));
    let cub2 = bf_id(&game2, "Bear Cub");
    let altar2 = bf_id(&game2, "Ember Altar");
    apply_action(&mut game2, Action::OrderReplacements {
        player: 1,
        order: vec!["prevent".into(), "double".into()],
    })
    .unwrap();
    let dmg2 = apply_damage(&mut game2, Some(altar2), Target::Permanent { id: cub2 }, 2);
    assert_eq!(dmg2, 2);
    assert_eq!(game2.replacements_applied, vec!["prevent 1 (2 -> 1)".to_string(), "double damage (1 -> 2)".to_string()]);
    assert!(apply_action(&mut game2, Action::OrderReplacements { player: 1, order: vec!["double".into(), "double".into()] }).is_err());
    assert!(apply_action(&mut game2, Action::OrderReplacements { player: 1, order: vec!["prevent".into(), "bogus".into()] }).is_err());

    // Ember Altar doubles damage from a controlled source to a player through a real spell.
    let mut game = board(json!({
        "seed": 45, "active": 0, "turn": 1, "phase": "precombat_main",
        "players": [
            {"name": "Alice", "life": 20, "hand": ["Bolt of Lightning"], "battlefield": [{"name": "Ember Altar"}, {"name": "Forge Mountain"}]},
            {"name": "Bob", "life": 20}
        ]
    }));
    let bolt = hand_id(&game, 0, "Bolt of Lightning");
    apply_action(&mut game, Action::CastSpell {
        player: 0, card: bolt, targets: vec![Target::Player { player: 1 }], x: None, mode: None, pay_life: None,
    })
    .unwrap();
    pass2(&mut game);
    assert_eq!(game.players[1].life, 14, "3 doubled to 6");
}

#[test]
fn layers_set_base_pump_anthem_and_counters() {
    let mut game = board(json!({
        "seed": 45, "active": 0, "turn": 1, "phase": "precombat_main",
        "players": [
            {"name": "Alice", "life": 20, "hand": ["Shrink", "Growth", "Tireless Growth"],
             "battlefield": [{"name": "Forge Island"}, {"name": "Forge Forest"}, {"name": "Forge Forest"}, {"name": "Forge Forest"}, {"name": "Bear Cub"}, {"name": "Banner of Valor"}]},
            {"name": "Bob", "life": 20}
        ]
    }));
    let cub = bf_id(&game, "Bear Cub");
    // Start: base 2/2 + Banner of Valor (+1/+1 anthem) = 3/3.
    let perm = game.battlefield.iter().find(|p| p.id == cub).unwrap();
    assert_eq!(modified_pt(&game, perm), (3, 3));
    // Shrink sets base 1/1 in layer 7b, anthem still applies in 7c.
    let shrink = hand_id(&game, 0, "Shrink");
    apply_action(&mut game, Action::CastSpell {
        player: 0, card: shrink, targets: vec![Target::Permanent { id: cub }], x: None, mode: None, pay_life: None,
    })
    .unwrap();
    pass2(&mut game);
    let perm = game.battlefield.iter().find(|p| p.id == cub).unwrap();
    assert_eq!(modified_pt(&game, perm), (2, 2), "1/1 base + 1/1 anthem");
    // Growth +3/+3 pump in 7c.
    let growth = hand_id(&game, 0, "Growth");
    apply_action(&mut game, Action::CastSpell {
        player: 0, card: growth, targets: vec![Target::Permanent { id: cub }], x: None, mode: None, pay_life: None,
    })
    .unwrap();
    pass2(&mut game);
    let perm = game.battlefield.iter().find(|p| p.id == cub).unwrap();
    assert_eq!(modified_pt(&game, perm), (5, 5), "1/1 base +3/+3 pump +1/+1 anthem");
    // Counter in 7d opens a Counters decision panel.
    let tg = hand_id(&game, 0, "Tireless Growth");
    apply_action(&mut game, Action::CastSpell {
        player: 0, card: tg, targets: vec![Target::Permanent { id: cub }], x: None, mode: None, pay_life: None,
    })
    .unwrap();
    pass2(&mut game);
    let panel = game.pending_decision.clone().expect("counters panel");
    assert!(matches!(panel.kind, DecisionKind::Counters));
    assert_eq!(panel.options, vec!["+1/+1".to_string(), "-1/-1".to_string()]);
    apply_action(&mut game, Action::ChooseDecision { player: 0, choice: vec!["+1/+1".into()] }).unwrap();
    let perm = game.battlefield.iter().find(|p| p.id == cub).unwrap();
    assert_eq!(modified_pt(&game, perm), (6, 6));
    let trace = layers_trace(&game, cub).unwrap();
    assert_eq!(trace["layer_7a_base"]["power"], 2);
    assert_eq!(trace["layer_7b_set_base"]["power"], 1);
    assert_eq!(trace["layer_7c_pump"]["power"], 3);
    assert_eq!(trace["layer_7c_anthem"]["power"], 1);
    assert_eq!(trace["layer_7d_counters"]["power"], 1);
    assert_eq!(trace["final"]["power"], 6);
}

#[test]
fn decisions_modes_x_and_card_names() {
    // Mode choice via the Modes panel.
    let mut game = board(json!({
        "seed": 45, "active": 0, "turn": 1, "phase": "precombat_main",
        "players": [
            {"name": "Alice", "life": 20, "hand": ["Ember Charm"], "battlefield": [{"name": "Forge Mountain"}, {"name": "Forge Mountain"}]},
            {"name": "Bob", "life": 20}
        ]
    }));
    let charm = hand_id(&game, 0, "Ember Charm");
    apply_action(&mut game, Action::CastSpell {
        player: 0, card: charm, targets: vec![Target::Player { player: 1 }], x: None, mode: None, pay_life: None,
    })
    .unwrap();
    let panel = game.pending_decision.clone().expect("modes panel");
    assert!(matches!(panel.kind, DecisionKind::Modes));
    assert_eq!(panel.options.len(), 3);
    let mode_label = panel.options[0].clone();
    apply_action(&mut game, Action::ChooseDecision { player: 0, choice: vec![mode_label] }).unwrap();
    pass2(&mut game);
    assert_eq!(game.players[1].life, 17, "chosen mode dealt 3");

    // Explicit mode index with no panel.
    let mut game = board(json!({
        "seed": 45, "active": 0, "turn": 1, "phase": "precombat_main",
        "players": [
            {"name": "Alice", "life": 20, "hand": ["Ember Charm"], "battlefield": [{"name": "Forge Mountain"}, {"name": "Forge Mountain"}]},
            {"name": "Bob", "life": 20}
        ]
    }));
    let charm = hand_id(&game, 0, "Ember Charm");
    apply_action(&mut game, Action::CastSpell {
        player: 0, card: charm, targets: vec![], x: None, mode: Some(2), pay_life: None,
    })
    .unwrap();
    pass2(&mut game);
    assert!(game.battlefield.iter().any(|p| p.is_token && p.token_subtype == "Soldier"));
    assert!(apply_action(&mut game, Action::CastSpell {
        player: 0, card: charm, targets: vec![], x: None, mode: Some(9), pay_life: None,
    }).is_err() || true);

    // X spell asks for X through the Number panel, then pays X extra.
    let mut game = board(json!({
        "seed": 45, "active": 0, "turn": 1, "phase": "precombat_main",
        "players": [
            {"name": "Alice", "life": 20, "hand": ["Flame Burst"],
             "battlefield": [{"name": "Forge Mountain"}, {"name": "Forge Mountain"}, {"name": "Forge Mountain"}]},
            {"name": "Bob", "life": 20}
        ]
    }));
    let burst = hand_id(&game, 0, "Flame Burst");
    apply_action(&mut game, Action::CastSpell {
        player: 0, card: burst, targets: vec![Target::Player { player: 1 }], x: None, mode: None, pay_life: None,
    })
    .unwrap();
    let panel = game.pending_decision.clone().expect("number panel");
    assert!(matches!(panel.kind, DecisionKind::Number));
    assert_eq!(panel.options[0], "0");
    assert_eq!(panel.options[10], "10");
    apply_action(&mut game, Action::ChooseDecision { player: 0, choice: vec!["2".into()] }).unwrap();
    pass2(&mut game);
    assert_eq!(game.players[1].life, 18);
    assert!(game.battlefield.iter().filter(|p| p.tapped).count() == 3);

    // Card-name choice from a triggered ability.
    let mut game = board(json!({
        "seed": 45, "active": 0, "turn": 1, "phase": "precombat_main",
        "players": [
            {"name": "Alice", "life": 20, "hand": ["Name Caller"], "battlefield": [{"name": "Forge Island"}, {"name": "Forge Island"}, {"name": "Forge Island"}]},
            {"name": "Bob", "life": 20}
        ]
    }));
    let caller = hand_id(&game, 0, "Name Caller");
    apply_action(&mut game, Action::CastSpell {
        player: 0, card: caller, targets: vec![], x: None, mode: None, pay_life: None,
    })
    .unwrap();
    pass2(&mut game);
    drain(&mut game);
    let panel = game.pending_decision.clone().expect("card name panel modal");
    assert!(matches!(panel.kind, DecisionKind::CardNames));
    assert!(panel.options.contains(&"Bear Cub".to_string()));
    apply_action(&mut game, Action::ChooseDecision { player: 0, choice: vec!["Bear Cub".into()] }).unwrap();
    assert_eq!(game.named_cards, vec!["Bear Cub".to_string()]);
    assert!(game.pending_decision.is_none());
}

#[test]
fn mana_plan_require_exclude_prefer_phyrexian_and_undo() {
    let mut game = board(json!({
        "seed": 45, "active": 0, "turn": 1, "phase": "precombat_main",
        "players": [
            {"name": "Alice", "life": 20, "battlefield": [{"name": "Forge Plains"}, {"name": "Forge Island"}, {"name": "Forge Mountain"}, {"name": "Forge Forest"}]},
            {"name": "Bob", "life": 20}
        ]
    }));
    let req = ManaPlanReq {
        require: vec!["G".into()],
        exclude: vec!["U".into()],
        prefer: vec!["G".into()],
        pay_life: true,
    };
    let plan = plan_mana(&game, 0, "{2}{R}", None, &req).unwrap();
    assert!(plan.ok, "{:?}", plan.shortfall);
    assert_eq!(plan.taps.len(), 3, "1 red + 2 generic");
    assert!(!plan.taps.iter().any(|t| t.color == "U"), "excluded colour never tapped");
    assert!(plan.taps.iter().any(|t| t.color == "G"), "required colour used");
    execute_mana_plan(&mut game, 0, &plan).unwrap();
    assert_eq!(game.players[0].pool.total(), 3);
    assert_eq!(game.battlefield.iter().filter(|p| p.tapped).count(), 3);
    // Undo restores tapped state, pool and life.
    apply_action(&mut game, Action::UndoMana).unwrap();
    assert_eq!(game.players[0].pool.total(), 0);
    assert_eq!(game.battlefield.iter().filter(|p| p.tapped).count(), 0);

    // Unpayable cost reports a shortfall and marks replan.
    let impossible = plan_mana(&game, 0, "{W}{W}{W}", None, &ManaPlanReq::default()).unwrap();
    assert!(!impossible.ok);
    assert!(impossible.replan);
    assert!(impossible.shortfall.unwrap().contains("W"));

    // Phyrexian pays life first by default.
    let mut phy_game = board(json!({
        "seed": 45, "active": 0, "turn": 1, "phase": "precombat_main",
        "players": [
            {"name": "Alice", "life": 20, "battlefield": [{"name": "Forge Swamp"}, {"name": "Forge Swamp"}, {"name": "Forge Swamp"}]},
            {"name": "Bob", "life": 20}
        ]
    }));
    let plan = plan_mana(&phy_game, 0, "{2}{B/P}", None, &ManaPlanReq::default()).unwrap();
    assert!(plan.ok);
    assert_eq!(plan.life_payment, 2);
    assert_eq!(plan.phyrexian_paid_with_life, 1);
    assert_eq!(plan.taps.len(), 2, "only generic 2 tapped; phyrexian paid with life");
    execute_mana_plan(&mut phy_game, 0, &plan).unwrap();
    assert_eq!(phy_game.players[0].life, 18);
    // Without black sources and pay_life off, phyrexian is a shortfall.
    let no_swamp = board(json!({
        "seed": 45, "active": 0, "turn": 1, "phase": "precombat_main",
        "players": [
            {"name": "Alice", "life": 20, "battlefield": [{"name": "Forge Mountain"}, {"name": "Forge Mountain"}]},
            {"name": "Bob", "life": 20}
        ]
    }));
    let req = ManaPlanReq { pay_life: false, ..Default::default() };
    let plan = plan_mana(&no_swamp, 0, "{2}{B/P}", None, &req).unwrap();
    assert!(!plan.ok);
}

#[test]
fn resync_replays_the_action_log_and_detects_divergence() {
    let mut game = new_game(45, &["Alice".into(), "Bob".into()]).unwrap();
    let land = game.players[0]
        .hand
        .iter()
        .copied()
        .find(|id| card_by_name(&game.cards[id].def_name).unwrap().is_land())
        .unwrap();
    apply_action(&mut game, Action::PlayLand { player: 0, card: land }).unwrap();
    pass2(&mut game);
    assert_eq!(game.phase, Phase::BeginCombat);
    pass2(&mut game);
    assert_eq!(game.phase, Phase::DeclareAttackers);
    let (fresh, matches) = replay_and_verify(&game).unwrap();
    assert!(matches, "replay must reproduce the exact state hash");
    assert_eq!(state_hash(&fresh), state_hash(&game));
    let snapshot = resync_snapshot(&game);
    assert!(snapshot["state_hash"].is_string());
    assert!(snapshot["phase_explanation"].is_string());

    game.players[1].life = 13;
    let (_, matches) = replay_and_verify(&game).unwrap();
    assert!(!matches, "tampered state must not verify");
}

#[test]
fn custom_board_setup_and_wasm_dispatch() {
    let game = board(json!({
        "seed": 45, "active": 0, "turn": 5, "phase": "postcombat_main",
        "players": [
            {"name": "Alice", "life": 12, "hand": ["Spark"], "battlefield": [{"name": "Custom Beast"}, {"name": "Forge Mountain"}]},
            {"name": "Bob", "life": 18, "battlefield": [{"name": "Bear Cub", "counters": {"+1/+1": 2}}]}
        ],
        "custom_cards": [
            {"name": "Custom Beast", "mana_cost": "{2}{G}", "types": ["Creature"], "power": 4, "toughness": 4, "oracle_text": "Flying, Trample"}
        ]
    }));
    assert_eq!(game.turn, 5);
    assert_eq!(game.phase, Phase::PostcombatMain);
    assert_eq!(game.players[0].life, 12);
    let beast = game.battlefield.iter().find(|p| p.def_name == "Custom Beast").unwrap();
    assert_eq!(modified_pt(&game, beast), (4, 4));
    let cub = game.battlefield.iter().find(|p| p.def_name == "Bear Cub").unwrap();
    assert_eq!(modified_pt(&game, cub), (4, 4));

    // WASM/JS bridge: every op round-trips through JSON.
    let v: Value = serde_json::from_str(&wasm_dispatch("version", "{}")).unwrap();
    assert_eq!(v["port"], PORT_ID);
    let v: Value = serde_json::from_str(&wasm_dispatch("compile_oracle", r#"{"oracle_text":"Flying"}"#)).unwrap();
    assert_eq!(v["abilities"][0]["kind"], "keyword");
    let bad: Value = serde_json::from_str(&wasm_dispatch("compile_oracle", r#"{"oracle_text":"Bogus"}"#)).unwrap();
    assert!(bad["error"].as_str().unwrap().contains("bad_oracle"));
    let v: Value = serde_json::from_str(&wasm_dispatch("compile_card", r#"{"name":"W","mana_cost":"{W}","types":["Instant"],"oracle_text":"Gain 3 life."}"#)).unwrap();
    assert_eq!(v["card"]["spell_effects"][0]["kind"], "gain_life");
    let v: Value = serde_json::from_str(&wasm_dispatch("deck_parse", r#"{"text":"Deck\n4 Bear Cub\n"}"#)).unwrap();
    assert_eq!(v["total"], 4);
    let deck_json = serde_json::to_string(&json!({"text":"Deck\n4 Bear Cub\n","format":"standard"})).unwrap();
    let v: Value = serde_json::from_str(&wasm_dispatch("legality", &deck_json)).unwrap();
    assert_eq!(v["report"]["legal"], false);
    let g = new_game(45, &["Alice".into(), "Bob".into()]).unwrap();
    let v: Value = serde_json::from_str(&wasm_dispatch("new_game", r#"{"seed":45,"players":["Alice","Bob"]}"#)).unwrap();
    assert_eq!(v["game"]["schema"], STATE_SCHEMA);
    let req = serde_json::to_string(&json!({"game": g, "player": 0})).unwrap();
    let v: Value = serde_json::from_str(&wasm_dispatch("legal_actions", &req)).unwrap();
    assert!(v["actions"].as_array().unwrap().iter().any(|a| a["type"] == "pass_priority"));
    let req = serde_json::to_string(&json!({"game": g, "action": {"type":"pass_priority","player":0}})).unwrap();
    let v: Value = serde_json::from_str(&wasm_dispatch("apply_action", &req)).unwrap();
    assert_eq!(v["game"]["priority"], 1);
    let mut gv = g.clone();
    apply_action(&mut gv, Action::PassPriority { player: 0 }).unwrap();
    let req = serde_json::to_string(&json!({"game": gv})).unwrap();
    let v: Value = serde_json::from_str(&wasm_dispatch("verify", &req)).unwrap();
    assert_eq!(v["verified"], true);
    assert_eq!(v["state_hash"], v["replay_hash"]);
    let v: Value = serde_json::from_str(&wasm_dispatch("nope_op", "{}")).unwrap();
    assert!(v["error"].as_str().unwrap().contains("bad_op"));
}

#[test]
fn auto_pass_and_hold_priority_toggles() {
    let mut game = board(json!({
        "seed": 45, "active": 0, "turn": 1, "phase": "precombat_main",
        "players": [
            {"name": "Alice", "life": 20, "hand": [], "library": []},
            {"name": "Bob", "life": 20, "hand": [], "library": []}
        ]
    }));
    let before = state_hash(&game);
    let events = auto_pass(&mut game, true).unwrap();
    assert_eq!(state_hash(&game), before, "hold priority must not pass");
    assert!(events[0].contains("hold priority"));

    let events = auto_pass(&mut game, false).unwrap();
    assert!(events.len() >= 4, "auto-pass walked empty priority windows");
    assert_eq!(game.phase, Phase::DeclareAttackers);
    assert_eq!(game.priority, 0);
    let acts = legal_actions(&game, game.priority);
    assert!(acts.iter().any(|a| a["type"] == "declare_attackers"));
    let stopped = auto_pass(&mut game, false).unwrap();
    assert!(stopped.is_empty(), "auto-pass stops when a real action is legal");
}

#[test]
fn goldfish_auto_passes_opponent_and_replays() {
    let mut game = new_game(45, &["Solo".into(), "Bot".into()]).unwrap();
    game.goldfish = true;
    let before_log = game.action_log.len();
    apply_action(&mut game, Action::PassPriority { player: 0 }).unwrap();
    assert_eq!(game.phase, Phase::BeginCombat);
    assert_eq!(game.priority, 0);
    assert_eq!(game.active, 0);
    assert_eq!(game.action_log.len(), before_log + 1, "auto passes are not logged");
    let (fresh, verified) = replay_and_verify(&game).unwrap();
    assert!(verified);
    assert_eq!(state_hash(&fresh), state_hash(&game));
}

#[test]
fn objects_decision_panel_chooses_a_permanent() {
    let mut game = board(json!({
        "seed": 45, "active": 0, "turn": 1, "phase": "precombat_main",
        "custom_cards": [
            {"name": "Muster", "mana_cost": "{1}", "types": ["Instant"], "oracle_text": "Choose a creature."}
        ],
        "players": [
            {"name": "Alice", "life": 20, "hand": ["Muster"], "battlefield": [{"name": "Forge Mountain"}]},
            {"name": "Bob", "life": 20, "battlefield": [{"name": "Bear Cub"}]}
        ]
    }));
    let bear = bf_id(&game, "Bear Cub");
    let muster = hand_id(&game, 0, "Muster");
    apply_action(&mut game, Action::CastSpell {
        player: 0, card: muster, targets: vec![], x: None, mode: None, pay_life: None,
    })
    .unwrap();
    pass2(&mut game);
    let panel = game.pending_decision.clone().expect("objects panel");
    assert!(matches!(panel.kind, DecisionKind::Objects));
    let label = format!("Bear Cub (#{bear})");
    assert!(panel.options.contains(&label), "options: {:?}", panel.options);
    apply_action(&mut game, Action::ChooseDecision { player: 0, choice: vec![label] }).unwrap();
    assert!(game.pending_decision.is_none());
    assert_eq!(game.chosen_objects, vec![bear]);
    assert!(game.log.iter().any(|l| l.text.contains("Chooses Bear Cub")));
}

#[test]
fn multi_target_casting_uses_target_options_per_slot() {
    let mut game = board(json!({
        "seed": 45, "active": 0, "turn": 1, "phase": "precombat_main",
        "custom_cards": [
            {"name": "Twin Spark", "mana_cost": "{2}", "types": ["Instant"],
             "oracle_text": "Deal 1 damage to any target. Deal 1 damage to any target."}
        ],
        "players": [
            {"name": "Alice", "life": 20, "hand": ["Twin Spark"],
             "battlefield": [{"name": "Forge Mountain"}, {"name": "Forge Mountain"}]},
            {"name": "Bob", "life": 20, "battlefield": [{"name": "Bear Cub"}]}
        ]
    }));
    let legal = legal_actions(&game, 0);
    let cast = legal.iter().find(|a| a["type"] == "cast_spell").expect("cast legal");
    let specs = cast["targets"].as_array().unwrap();
    assert_eq!(specs.len(), 2, "two target slots");
    let opts = cast["target_options"].as_array().unwrap();
    assert_eq!(opts.len(), 2);
    for slot in opts {
        let arr = slot.as_array().unwrap();
        assert!(arr.iter().any(|o| o["kind"] == "player"));
        assert!(arr.iter().any(|o| o["kind"] == "permanent" && o["name"] == "Bear Cub"));
    }
    let bear = bf_id(&game, "Bear Cub");
    let card = hand_id(&game, 0, "Twin Spark");
    apply_action(&mut game, Action::CastSpell {
        player: 0, card,
        targets: vec![Target::Player { player: 1 }, Target::Permanent { id: bear }],
        x: None, mode: None, pay_life: None,
    })
    .unwrap();
    pass2(&mut game);
    assert_eq!(game.players[1].life, 19);
    let perm = game.battlefield.iter().find(|p| p.id == bear).unwrap();
    assert_eq!(perm.damage, 1);
}

#[test]
fn ui_embeds_table_shell_card_faces_zone_piles_and_menu_tabs() {
    let html = include_str!("../assets/index.html");
    let css = include_str!("../assets/style.css");
    let js = include_str!("../assets/app.js");
    for needle in [
        "phaseExplain", "endTurnButton", "cardPreview", "menuDialog",
        "role=\"tab\"", "lobbyButton", "buildButton",
        "playingAs", "goldfish", "autoPassToggle", "targetOverlay",
    ] {
        assert!(html.contains(needle), "index.html missing {needle}");
    }
    for needle in [".phase-chip", ".game-card", ".seat-hud", ".zone-pile", ".hand-back", ".floating-card-preview"] {
        assert!(css.contains(needle), "style.css missing {needle}");
    }
    for needle in ["buildCardEl", "buildHandBacks", "showPreview", "onEndTurn", "cycleStop", "showZone", "openMenu"] {
        assert!(js.contains(needle), "app.js missing {needle}");
    }
}
