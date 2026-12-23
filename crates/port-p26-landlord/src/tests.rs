use super::*;
use serde_json::Value;

fn db() -> CardDb {
    CardDb::embedded().expect("embedded fixture catalogue parses")
}

fn card<'a>(db: &'a CardDb, name: &str) -> &'a Card {
    db.find(name).unwrap_or_else(|| panic!("missing card {name}"))
}

fn sim(c: &Card) -> SimCard {
    SimCard {
        hash: c.hash,
        kind: c.kind,
        mana_cost: c.mana_cost,
    }
}

fn run_small(code: &str, runs: usize, seed: u64) -> Output {
    let db = db();
    let input = RunInput {
        code: code.to_string(),
        runs,
        seed: Some(seed),
        ..RunInput::default()
    };
    run_simulation(&input, &db).expect("simulation ok").output
}

#[test]
fn mana_cost_parsing_and_hybrid_branches() {
    let empty = mana_costs_from_str("");
    assert_eq!(empty.len(), 1);
    assert_eq!(empty[0], ManaCost::default());

    let simple = mana_costs_from_str("{1}{U}");
    assert_eq!(simple.len(), 1);
    assert_eq!((simple[0].c, simple[0].u, simple[0].cmc()), (1, 1, 2));
    assert_eq!(simple[0].bits, 40);

    let x = mana_costs_from_str("{X}{U}");
    assert_eq!(x.len(), 1);
    assert_eq!((x[0].c, x[0].u), (1, 1));

    let zero = mana_costs_from_str("{0}");
    assert_eq!(zero[0].cmc(), 0);

    let multi = mana_costs_from_str("{2}{W}{W}");
    assert_eq!(multi.len(), 1);
    assert_eq!((multi[0].c, multi[0].w, multi[0].cmc()), (2, 2, 4));

    let hybrid = mana_costs_from_str("{R/G}");
    assert_eq!(hybrid.len(), 2);
    assert!(hybrid.iter().any(|c| c.r == 1 && c.g == 0));
    assert!(hybrid.iter().any(|c| c.r == 0 && c.g == 1));

    let double_hybrid = mana_costs_from_str("{R/G}{R/G}");
    assert_eq!(double_hybrid.len(), 3);
    assert!(double_hybrid.iter().any(|c| c.r == 2));
    assert!(double_hybrid.iter().any(|c| c.r == 1 && c.g == 1));
    assert!(double_hybrid.iter().any(|c| c.g == 2));

    let ordered = ManaCost::from_rgbuwc(1, 2, 3, 4, 5, 6);
    assert_eq!(
        (ordered.r, ordered.g, ordered.b, ordered.u, ordered.w, ordered.c),
        (1, 2, 3, 4, 5, 6)
    );
    assert_eq!(ordered.cmc(), 21);
    assert_eq!(ordered.bits, 63);
}

#[test]
fn embedded_catalogue_classifies_lands_and_spells() {
    let db = db();
    assert_eq!(db.len(), 31);
    for c in db.cards() {
        assert!(c.image_uri.is_empty(), "no invented image URL for {}", c.name);
    }
    let plains = card(&db, "Plains");
    assert_eq!(plains.kind, CardKind::BasicLand);
    assert!(plains.is_land());
    assert_eq!((plains.mana_cost.w, plains.turn), (1, 1));
    let wastes = card(&db, "Wastes");
    assert_eq!(wastes.kind, CardKind::BasicLand);
    assert_eq!(wastes.mana_cost.c, 1);

    let steam = card(&db, "Steam Vents");
    assert_eq!(steam.kind, CardKind::ShockLand);
    assert_eq!((steam.mana_cost.r, steam.mana_cost.u), (1, 1));
    let sulfur = card(&db, "Sulfur Falls");
    assert_eq!(sulfur.kind, CardKind::CheckLand);
    assert_eq!((sulfur.mana_cost.r, sulfur.mana_cost.u), (1, 1));
    let temple = card(&db, "Temple of Triumph");
    assert_eq!(temple.kind, CardKind::TapLand);
    let tower = card(&db, "Detection Tower");
    assert_eq!(tower.kind, CardKind::OtherLand);
    assert_eq!(tower.mana_cost.c, 1);
    let city = card(&db, "City of Brass");
    assert_eq!(city.kind, CardKind::OtherLand);
    assert!(city.mana_cost.r == 1 && city.mana_cost.g == 1 && city.mana_cost.b == 1);
    assert!(city.mana_cost.u == 1 && city.mana_cost.w == 1);

    let bolt = card(&db, "Lightning Bolt");
    assert!(!bolt.is_land());
    assert_eq!(bolt.kind, CardKind::Unknown);
    assert_eq!((bolt.mana_cost.r, bolt.mana_cost.cmc(), bolt.turn), (1, 1, 1));
    assert_eq!(card(&db, "Ornithopter").turn, 1);
    assert_eq!(card(&db, "Ornithopter").mana_cost.cmc(), 0);
    let figure = card(&db, "Figure of Destiny");
    assert_eq!(figure.all_mana_costs.len(), 2);
    assert_eq!(db.find("fire // ice").unwrap().name, "Fire // Ice");
    assert_eq!(db.find("Fire").unwrap().name, "Fire // Ice");
    let hash1 = card(&db, "Opt").hash;
    assert_eq!(hash1, name_hash("Opt"));
}

#[test]
fn scryfall_json_filters_tokens_and_flattens_faces() {
    let raw = r#"[
      {"name":"Token Soldier","type_line":"Token Creature — Soldier","legalities":{"standard":"not_legal","legacy":"not_legal"},"oracle_id":"t"},
      {"name":"Legal Card","mana_cost":"{1}{R}","type_line":"Instant","oracle_text":"Deal 1.","color_identity":["R"],"set":"TST","rarity":"common","legalities":{"standard":"legal"}},
      {"name":"Left // Right","type_line":"Instant // Sorcery","set":"TST","rarity":"rare","oracle_id":"faces-1","image_uris":{"normal":""},"card_faces":[
        {"name":"Left","mana_cost":"{R}","type_line":"Instant","oracle_text":"Left text.","color_identity":["R"]},
        {"name":"Right","mana_cost":"{2}{U}","type_line":"Sorcery","oracle_text":"Right text.","color_identity":["U"]}
      ]}
    ]"#;
    let cards = parse_scryfall_cards(raw).unwrap();
    let names: Vec<&str> = cards.iter().map(|c| c.name.as_str()).collect();
    assert!(names.contains(&"Legal Card"));
    assert!(!names.contains(&"Token Soldier"));
    assert!(names.contains(&"Left // Right"));
    assert!(names.contains(&"Left"));
    assert!(names.contains(&"Right"));
    let left = cards.iter().find(|c| c.name == "Left").unwrap();
    assert_eq!(left.set, "TST");
    assert_eq!(left.rarity, "rare");
    assert_eq!(left.oracle_id, "faces-1");
    assert!(left.is_face);
    assert!(parse_scryfall_cards("not json").is_err());
    assert!(parse_scryfall_cards("[]").is_err());
}

#[test]
fn deck_parser_handles_arena_lines_headers_comments_and_errors() {
    let db = db();
    let deck = parse_deck_list("4 Lightning Bolt (M10) 146\n2 Lightning Bolt", &db).unwrap();
    assert_eq!(deck.card_count, 6);
    assert_eq!(deck.cards.len(), 1);
    assert_eq!(deck.cards[0].count, 6);
    assert_eq!(deck.cards[0].card.set, "M10");

    let sections = parse_deck_list(
        "Deck\n# a comment\n4 Lightning Bolt\nCommander\n1 Goblin Guide\nDeck\n2 Opt\nSideboard\n4 Shock",
        &db,
    )
    .unwrap();
    assert_eq!(sections.card_count, 6);
    assert_eq!(sections.cards.len(), 2);
    assert!(sections.cards.iter().any(|dc| dc.card.name == "Opt" && dc.count == 2));
    assert!(!sections.cards.iter().any(|dc| dc.card.name == "Goblin Guide"));

    let blank = parse_deck_list("4 Lightning Bolt\n\n4 Shock", &db).unwrap();
    assert_eq!(blank.card_count, 4);
    assert_eq!(blank.cards.len(), 1);

    let split = parse_deck_list("2 Fire // Ice", &db).unwrap();
    assert_eq!(split.cards[0].card.name, "Fire // Ice");
    assert_eq!(split.cards[0].count, 2);

    let lower = parse_deck_list("4 lightning bolt", &db).unwrap();
    assert_eq!(lower.cards[0].card.name, "Lightning Bolt");

    let sets = parse_deck_list("1 Lightning Bolt (M10) 146\n1 Opt (XLN)", &db).unwrap();
    assert_eq!(sets.cards.len(), 2);

    assert_eq!(parse_deck_list("", &db).unwrap_err().code, "empty_deckcode");
    assert_eq!(parse_deck_list("# only comment", &db).unwrap_err().code, "empty_deckcode");
    assert_eq!(parse_deck_list("2x Lightning Bolt", &db).unwrap_err().code, "bad_deckcode");
    assert_eq!(parse_deck_list("1 Not A Real Card", &db).unwrap_err().code, "bad_card_name");
    assert_eq!(parse_deck_list("Lightning Bolt", &db).unwrap_err().code, "bad_deckcode");

    let advanced = parse_deck_list(FIXTURE_ADVANCED_DECK, &db).unwrap();
    assert_eq!(advanced.card_count, 50);
    let elves = advanced
        .cards
        .iter()
        .find(|dc| dc.card.name == "Llanowar Elves")
        .unwrap();
    assert_eq!(elves.count, 4);
    assert_eq!(elves.card.kind, CardKind::ForcedLand);
    assert!(elves.card.is_land());
    assert_eq!(elves.card.mana_cost.g, 1);
    assert_eq!(elves.card.turn, 1);
    let opt = advanced.cards.iter().find(|dc| dc.card.name == "Opt").unwrap();
    assert_eq!((opt.card.turn, opt.card.mana_cost.cmc()), (2, 1));
    let banefire = advanced
        .cards
        .iter()
        .find(|dc| dc.card.name == "Banefire")
        .unwrap();
    assert_eq!(banefire.card.mana_cost_string, "{4}{R}");
    assert_eq!((banefire.card.mana_cost.c, banefire.card.mana_cost.r), (4, 1));
    assert_eq!((banefire.card.mana_cost.cmc(), banefire.card.turn), (5, 5));

    let ignored_x = parse_deck_list("1 Lightning Bolt #X = 4", &db).unwrap();
    assert_eq!(ignored_x.cards[0].card.mana_cost_string, "{R}");
    assert_eq!(ignored_x.cards[0].card.turn, 1);
    let no_space = parse_deck_list("1 Opt#T=1", &db).unwrap();
    assert_eq!(no_space.cards[0].card.turn, 2);
    assert_eq!(
        parse_deck_list("1 Llanowar Elves #M = JUNK", &db).unwrap_err().code,
        "bad_deckcode"
    );
}

#[test]
fn london_mulligan_strategies_and_acceptable_hands() {
    let db = db();
    let never = RunInput {
        code: FIXTURE_DECK.to_string(),
        runs: 80,
        seed: Some(42),
        strategy: Some("never".to_string()),
        ..RunInput::default()
    };
    let out = run_simulation(&never, &db).unwrap().output;
    assert_eq!(out.accumulated_opening_hand_size, 80 * 7);

    let always = RunInput {
        code: FIXTURE_DECK.to_string(),
        runs: 80,
        seed: Some(42),
        strategy: Some("always".to_string()),
        mulligan_down_to: 4,
        ..RunInput::default()
    };
    let out = run_simulation(&always, &db).unwrap().output;
    assert_eq!(out.accumulated_opening_hand_size, 80 * 4);

    let london = RunInput {
        code: FIXTURE_DECK.to_string(),
        runs: 120,
        seed: Some(7),
        ..RunInput::default()
    };
    let out = run_simulation(&london, &db).unwrap().output;
    assert!(out.accumulated_opening_hand_size >= 5 * 120);
    assert!(out.accumulated_opening_hand_size <= 7 * 120);
    let avg_lands = out.accumulated_opening_hand_land_count as f64 / 120.0;
    assert!((1.0..=5.0).contains(&avg_lands), "avg lands {avg_lands}");

    let accepting = RunInput {
        code: "4 Lightning Bolt\n56 Mountain".to_string(),
        runs: 200,
        seed: Some(11),
        mulligan_down_to: 1,
        mulligan_on_lands: Vec::new(),
        acceptable_hand_list: vec![vec!["Lightning Bolt".to_string()]],
        ..RunInput::default()
    };
    let out_accept = run_simulation(&accepting, &db).unwrap().output;
    let bolt_accept = out_accept
        .card_observations
        .iter()
        .find(|row| row.card.name == "Lightning Bolt")
        .unwrap();
    let rate_accept = bolt_accept.observations.in_opening_hand as f64 / 200.0;
    assert!(rate_accept > 0.8, "acceptable hand keep rate {rate_accept}");

    let baseline = RunInput {
        acceptable_hand_list: Vec::new(),
        strategy: Some("never".to_string()),
        ..accepting.clone()
    };
    let out_base = run_simulation(&baseline, &db).unwrap().output;
    let rate_base = out_base.card_observations[0].observations.in_opening_hand as f64 / 200.0;
    assert!(rate_accept > rate_base + 0.2, "{rate_accept} vs {rate_base}");

    let cards_to_keep = RunInput {
        acceptable_hand_list: Vec::new(),
        cards_to_keep: Some("Lightning Bolt\n\nNot A Card".to_string()),
        ..accepting.clone()
    };
    assert_eq!(
        parse_cards_to_keep("Lightning Bolt\n\n\nGoblin Guide\n"),
        vec![
            vec!["Lightning Bolt".to_string()],
            vec!["Goblin Guide".to_string()]
        ]
    );
    assert_eq!(parse_cards_to_keep("  \n").len(), 0);
    assert_eq!(
        run_simulation(&cards_to_keep, &db).unwrap_err().code,
        "bad_card_name"
    );

    let bad_strategy = RunInput {
        strategy: Some("vancouver".to_string()),
        ..accepting.clone()
    };
    assert_eq!(run_simulation(&bad_strategy, &db).unwrap_err().code, "bad_query");
    let zero_runs = RunInput {
        runs: 0,
        ..accepting.clone()
    };
    assert_eq!(run_simulation(&zero_runs, &db).unwrap_err().code, "bad_query");
}

#[test]
fn auto_tap_matches_colors_and_play_order() {
    let db = db();
    let bolt = sim(card(&db, "Lightning Bolt"));
    let island = card(&db, "Island");
    let mountain = card(&db, "Mountain");
    let plains = card(&db, "Plains");
    let forest = card(&db, "Forest");
    let steam = card(&db, "Steam Vents");
    let opt = card(&db, "Opt");

    let hand = Hand::from_opening_and_draws(&[mountain], &[]);
    let r = hand.auto_tap(&bolt, 1, true);
    assert!(r.paid && r.cmc && !r.in_opening_hand && !r.in_draw_hand);

    let hand = Hand::from_opening_and_draws(&[island], &[]);
    let r = hand.auto_tap(&bolt, 1, true);
    assert!(!r.paid && r.cmc && !r.in_opening_hand);

    let counterspell = sim(card(&db, "Counterspell"));
    let hand = Hand::from_opening_and_draws(&[island, mountain], &[]);
    assert!(!hand.auto_tap(&counterspell, 2, true).paid);
    let hand = Hand::from_opening_and_draws(&[island, steam], &[]);
    assert!(hand.auto_tap(&counterspell, 2, true).paid);

    let teferi = sim(card(&db, "Teferi, Time Raveler"));
    let hand = Hand::from_opening_and_draws(&[island, plains], &[]);
    let r = hand.auto_tap(&teferi, 3, true);
    assert!(!r.cmc && !r.paid);
    let hand = Hand::from_opening_and_draws(&[island, plains, mountain], &[]);
    assert!(hand.auto_tap(&teferi, 3, true).paid);

    let bears = sim(card(&db, "Grizzly Bears"));
    let hand = Hand::from_opening_and_draws(&[forest, island], &[]);
    assert!(hand.auto_tap(&bears, 2, true).paid);
    let hand = Hand::from_opening_and_draws(&[island, island], &[]);
    let r = hand.auto_tap(&bears, 2, true);
    assert!(r.cmc && !r.paid);

    let figure = card(&db, "Figure of Destiny");
    let hand = Hand::from_opening_and_draws(&[plains], &[]);
    let mut paid = false;
    for cost in &figure.all_mana_costs {
        let goal = SimCard {
            hash: figure.hash,
            kind: figure.kind,
            mana_cost: *cost,
        };
        if hand.auto_tap(&goal, 1, true).paid {
            paid = true;
            break;
        }
    }
    assert!(paid);

    // On the play turn 1 has no draw; on the draw it does.
    let opening_refs: Vec<&Card> = vec![
        card(&db, "Lightning Bolt"),
        opt,
        opt,
        opt,
        opt,
        opt,
        opt,
    ];
    let hand = Hand::from_opening_and_draws(&opening_refs, &[mountain]);
    let play = hand.auto_tap(&bolt, 1, true);
    assert!(!play.cmc && !play.paid && play.in_opening_hand);
    let draw = hand.auto_tap(&bolt, 1, false);
    assert!(draw.cmc && draw.paid);

    let zero = sim(card(&db, "Ornithopter"));
    let hand = Hand::from_opening_and_draws(&[], &[]);
    let r = hand.auto_tap(&zero, 1, true);
    assert!(r.paid && r.cmc);
}

#[test]
fn simulation_output_schema_counts_and_determinism() {
    let code = "4 Lightning Bolt\n16 Mountain";
    let out1 = run_small(code, 100, 123);
    let out2 = run_small(code, 100, 123);
    assert_eq!(
        serde_json::to_value(&out1).unwrap(),
        serde_json::to_value(&out2).unwrap()
    );
    assert_eq!(out1.deck_size, 20);
    assert_eq!(out1.card_observations.len(), 1);
    assert_eq!(out1.land_counts.len(), 1);
    let bolt = &out1.card_observations[0];
    assert_eq!(bolt.card.name, "Lightning Bolt");
    assert_eq!((bolt.cmc, bolt.card_count), (1, 4));
    assert_eq!(bolt.card.mana_cost_string, "{R}");
    assert_eq!(bolt.card.turn, 1);
    assert_eq!(bolt.observations.total_runs, 100);
    assert!(bolt.observations.mana <= bolt.observations.cmc);
    assert!(bolt.observations.cmc <= 100);
    assert!(bolt.observations.play <= bolt.observations.mana);
    assert_eq!(bolt.observations.mana, 100);
    assert_eq!(bolt.observations.cmc, 100);
    assert!(bolt.observations.play > 0);
    let mountain = &out1.land_counts[0];
    assert_eq!(mountain.card.kind, CardKind::BasicLand);
    assert_eq!(mountain.card_count, 16);
    assert_eq!(mountain.observations, Observations::new());
    assert_eq!(out1.deck_average_cmc, 1.0);
    assert_eq!(out1.total_land_counts.total, 16);
    assert_eq!(out1.total_land_counts.r, 16);
    assert_eq!(out1.basic_land_counts.total, 16);
    assert_eq!(out1.non_land_counts.total, 4);
    assert_eq!(out1.non_land_counts.r, 4);
    assert_eq!(out1.accumulated_opening_hand_size, 609);

    let value = serde_json::to_value(&out1).unwrap();
    for key in [
        "card_observations",
        "land_counts",
        "deck_size",
        "accumulated_opening_hand_size",
        "accumulated_opening_hand_land_count",
        "deck_average_cmc",
        "total_land_counts",
        "basic_land_counts",
        "tap_land_counts",
        "check_land_counts",
        "shock_land_counts",
        "other_land_counts",
        "non_land_counts",
    ] {
        assert!(value.get(key).is_some(), "missing output key {key}");
    }
    let card_value = &value["card_observations"][0];
    assert_eq!(card_value["card"]["kind"], "Unknown");
    assert_eq!(card_value["card"]["mana_cost"]["bits"], 1);
    assert_eq!(card_value["card"]["mana_cost"]["r"], 1);
    assert!(card_value["card"]["mana_cost"].get("bits").is_some());
    assert_eq!(value["land_counts"][0]["card"]["kind"], "BasicLand");
    assert_eq!(value["total_land_counts"]["wu"], 0);
    assert!(value["total_land_counts"]["gu"].is_number());
}

#[test]
fn modifiers_and_advanced_fixture_outputs() {
    let out = run_small(FIXTURE_ADVANCED_DECK, 40, 5);
    assert_eq!(out.deck_size, 50);
    let names: Vec<&str> = out.card_observations.iter().map(|r| r.card.name.as_str()).collect();
    assert!(names.contains(&"Banefire"));
    let banefire = out
        .card_observations
        .iter()
        .find(|r| r.card.name == "Banefire")
        .unwrap();
    assert_eq!(banefire.card.mana_cost_string, "{4}{R}");
    assert_eq!((banefire.cmc, banefire.card.turn), (5, 5));
    let opt = out
        .card_observations
        .iter()
        .find(|r| r.card.name == "Opt")
        .unwrap();
    assert_eq!(opt.card.turn, 2);
    let elves = out
        .land_counts
        .iter()
        .find(|r| r.card.name == "Llanowar Elves")
        .unwrap();
    assert_eq!(elves.card.kind, CardKind::ForcedLand);
    assert_eq!(elves.card_count, 4);
    assert_eq!(elves.card.mana_cost.g, 1);
    assert!(out.land_counts.windows(2).all(|w| w[0].card.kind <= w[1].card.kind));
    assert_eq!(out.total_land_counts.total, 38);
    assert_eq!(out.non_land_counts.total, 16);
    assert!((out.deck_average_cmc - (20.0 / 12.0)).abs() < 1e-9);
}

#[test]
fn analysis_tables_turns_and_statistics() {
    let db = db();
    let input = RunInput {
        code: FIXTURE_DECK.to_string(),
        runs: 80,
        seed: Some(23),
        ..RunInput::default()
    };
    let norm = normalize_run(&input, &db).unwrap();
    let analysis = build_analysis(&norm);
    assert_eq!(analysis.object, "analysis");
    assert_eq!(analysis.statistics.deck_size, 60);
    assert_eq!(analysis.statistics.lands, 24);
    assert_eq!(analysis.statistics.spells, 36);
    assert!(analysis.statistics.average_opening_hand_size >= 5.0);
    assert!(analysis.statistics.average_opening_hand_size <= 7.0);
    assert!((0.0..=7.0).contains(&analysis.statistics.average_lands_in_opening_hand));
    assert_eq!(
        analysis.statistics.recommended_land_count,
        recommended_land_count(analysis.output.deck_average_cmc, 60)
    );
    assert_eq!(analysis.table.len(), 10);
    let bolt = analysis.table.iter().find(|r| r.name == "Lightning Bolt").unwrap();
    assert_eq!(bolt.mana_cost_string, "{R}");
    assert_eq!(bolt.cmc, 1);
    assert_eq!(bolt.turn, 1);
    assert_eq!(bolt.turn_offset, 0);
    assert!((0.0..=100.0).contains(&bolt.p_mana_cmc));
    assert_eq!(bolt.highlighted, bolt.p_mana_cmc >= 90.0);
    assert!(bolt.p_mana <= 100.0 && bolt.p_play <= 100.0);
    assert_eq!(analysis.lands.len(), 4);
    assert!(analysis.lands.iter().any(|l| l.name == "Steam Vents" && l.kind == CardKind::ShockLand));
    assert_eq!(analysis.turn_table.len(), 2);
    assert_eq!(analysis.turn_table[0].turn, 1);
    assert_eq!(analysis.turn_table[0].draws, 0);
    assert_eq!(analysis.turn_table[1].draws, 1);
    assert!(analysis.turn_table[0].expected_lands > 0.0);
    assert!((0.0..=1.0).contains(&analysis.turn_table[0].p_at_least_turn_lands));
    assert_eq!(analysis.charts.metric, "p_mana_cmc");
    assert_eq!(analysis.charts.bars.len(), 10);
    assert!(analysis.assumptions.iter().any(|s| s.contains("London mulligan")));

    let draw_input = RunInput {
        on_the_play: false,
        ..input.clone()
    };
    let draw_norm = normalize_run(&draw_input, &db).unwrap();
    let draw_an = build_analysis(&draw_norm);
    assert_eq!(draw_an.turn_table[0].draws, 1);

    let bad = RunInput {
        mulligan_on_lands: vec![0, 1],
        ..input
    };
    let bad_an = build_analysis(&normalize_run(&bad, &db).unwrap());
    assert!(bad_an.statistics.average_lands_in_opening_hand >= 0.0);
}

#[test]
fn inspection_reports_land_and_card_play_lines() {
    let db = db();
    let report = inspect_deck(FIXTURE_ADVANCED_DECK, &db).unwrap();
    assert_eq!(report.object, "inspect");
    assert_eq!(report.deck_size, 50);
    assert_eq!(report.cards.len(), 4);
    assert_eq!(report.lands.len(), 6);
    let elves = report
        .lands
        .iter()
        .find(|c| c.name == "Llanowar Elves")
        .unwrap();
    assert!(elves.is_land);
    assert_eq!(elves.kind, CardKind::ForcedLand);
    let banefire = report
        .cards
        .iter()
        .find(|c| c.name == "Banefire")
        .unwrap();
    assert_eq!((banefire.cmc, banefire.turn, banefire.turn_offset), (5, 5, 0));
    let opt = report.cards.iter().find(|c| c.name == "Opt").unwrap();
    assert_eq!((opt.cmc, opt.turn, opt.turn_offset), (1, 2, 1));
    assert!(report
        .play_lines
        .iter()
        .any(|l| l.contains("Llanowar Elves | land ForcedLand")));
    assert!(report
        .play_lines
        .iter()
        .any(|l| l.contains("Banefire | cost {4}{R} | turn 5 (+0)")));
    assert_eq!(inspect_deck("", &db).unwrap_err().code, "empty_deckcode");
}

#[test]
fn permalink_round_trip_and_base64_edges() {
    let inputs = PermalinkInputs {
        code: "4 Lightning Bolt\n16 Mountain".to_string(),
        on_the_play: false,
        initial_hand_size: 7,
        mulligan_down_to: 5,
        mulligan_on_lands: vec![0, 1, 6, 7],
        cards_to_keep: "Lightning Bolt".to_string(),
    };
    let v0 = encode_permalink(&inputs).unwrap();
    let decoded = decode_permalink(&v0).unwrap();
    assert_eq!(decoded, inputs);
    let run_input = decoded.to_run_input();
    assert_eq!(run_input.cards_to_keep.as_deref(), Some("Lightning Bolt"));
    assert_eq!(PermalinkInputs::from_run_input(&run_input), inputs);

    assert_eq!(base64_encode(b""), "");
    assert_eq!(base64_encode(b"f"), "Zg==");
    assert_eq!(base64_encode(b"fo"), "Zm8=");
    assert_eq!(base64_encode(b"foo"), "Zm9v");
    assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
    assert_eq!(base64_decode("Zg==").unwrap(), b"f");
    assert_eq!(base64_decode("Zm8=").unwrap(), b"fo");
    assert_eq!(base64_decode("Zm9v").unwrap(), b"foo");
    assert_eq!(base64_decode("Zm9vYg==").unwrap(), b"foob");
    assert!(base64_decode("!!!!").is_err());
    assert!(base64_decode("Zg").is_err());
    assert!(base64_decode("Z=Zg").is_err());
    assert!(base64_decode("Zg====").is_err());
    assert!(decode_permalink("bm90IGpzb24=").is_err());
    let bad_hand = base64_encode(br#"{"code":"4 Lightning Bolt","on_the_play":true,"initial_hand_size":0,"mulligan_down_to":5,"mulligan_on_lands":[],"cards_to_keep":""}"#);
    assert!(decode_permalink(&bad_hand).is_err());

    let db = db();
    assert!(db.find("Lightning Bolt").is_some());
}

#[test]
fn statistics_helpers_and_card_listing() {
    assert_eq!(recommended_land_count(0.79, 60), 18.0);
    assert_eq!(recommended_land_count(0.8, 60), 19.0);
    assert_eq!(recommended_land_count(2.4, 60), 24.0);
    assert_eq!(recommended_land_count(3.68, 60), 28.0);
    assert!((recommended_land_count(2.4, 40) - 16.0).abs() < 1e-9);

    let mut counts = ManaColorCount::new();
    counts.count(&ManaCost::from_rgbuwc(1, 0, 0, 1, 0, 0));
    assert_eq!(counts.total, 1);
    assert_eq!(counts.ur, 1);
    assert_eq!((counts.r, counts.u, counts.w), (1, 1, 0));
    let mut wu = ManaColorCount::new();
    wu.count(&ManaCost::from_rgbuwc(0, 0, 0, 1, 1, 0));
    assert_eq!(wu.wu, 1);
    let mut mixed = ManaColorCount::new();
    mixed.count(&ManaCost::from_rgbuwc(1, 1, 1, 1, 1, 0));
    assert_eq!(mixed.total, 1);
    assert_eq!((mixed.r, mixed.g, mixed.b, mixed.u, mixed.w), (1, 1, 1, 1, 1));
    assert_eq!(mixed.rg, 0);

    let obs = Observations::new();
    assert_eq!(obs.p_mana(), 0.0);
    assert_eq!(obs.p_mana_given_cmc(), 0.0);
    assert_eq!(obs.p_play(), 0.0);

    let db = db();
    let value = card_list_value(&db);
    assert_eq!(value["count"], 31);
    assert_eq!(value["cards"].as_array().unwrap().len(), 31);
    let hashes = fixture_hashes();
    assert_eq!(hashes.len(), 5);
    assert!(hashes.iter().all(|(_, h, b)| h.len() == 64 && *b > 0));

    // Values borrowed above remain valid JSON.
    assert!(serde_json::to_string(&Value::Null).is_ok());
}

#[test]
fn embedded_ui_shell_contract() {
    let index = include_str!("../assets/index.html");
    let css = include_str!("../assets/style.css");
    let js = include_str!("../assets/app.js");

    // Brand, tagline, navigation and the single header Copy link action.
    assert!(index.contains("<title>MTG On Curve Calculator"));
    assert!(index.contains("<h1 class=\"navbar-brand\""));
    assert!(index.contains("MTG On Curve"));
    assert!(index.contains("Calculate the probability to play cards on curve"));
    assert!(index.contains("id=\"copy-link\""));
    assert_eq!(index.matches("id=\"copy-link\"").count(), 1);
    assert!(index.contains("class=\"brand-mark\""));

    // Calculator shell controls and accessibility markup.
    for needle in [
        "id=\"deck-code\"",
        "class=\"textarea is-danger\"",
        "id=\"mulligan-down-to\"",
        "id=\"mulligan-on-lands\"",
        "mulligan-lands-label\">[ 0, 1, 6, 7 ]",
        "id=\"chart-bars\"",
        "role=\"list\"",
        "id=\"stats-panel\" hidden",
        "scope=\"col\"",
        "href=\"/about\"",
    ] {
        assert!(index.contains(needle), "index.html missing {needle}");
    }
    // About sections mirror the original page's structure.
    for heading in [
        "<h2>Usage</h2>",
        "Interpreting the results",
        "Assumptions",
        "London mulligan",
        "So what is the simulation capable of modeling?",
        "<h2>Advanced</h2>",
        "Acknowledgments",
    ] {
        assert!(index.contains(heading), "about section missing {heading}");
    }
    // The single embedded UI must stay free of remote references.
    assert!(!index.contains("http://") && !index.contains("https://"));
    assert!(!js.contains("http://") && !js.contains("https://"));

    // Hidden state must win over the flex column rules (regression for empty panels).
    assert!(css.contains("[hidden] { display: none !important; }"));
    assert!(css.contains("@media (max-width: 820px)"));
    assert!(css.contains("@media (max-width: 520px)"));
    // Chart fills need a block box so the inline width percentage applies.
    assert!(css.contains(".chart-track {\n  display: block;"));
    assert!(css.contains(".chart-fill {\n  display: block;"));
    // AA-compliant green for white button text and the red invalid-deck border.
    assert!(css.contains("--success: #2e8449;"));
    assert!(css.contains(".textarea.is-danger { border-color: var(--danger); }"));

    // Behaviour contract hooks in the controller.
    for needle in [
        "is-danger",
        "toLocaleString",
        "lands.join(\", \")",
        "updateRunCount(0, currentRuns())",
        "navigator.clipboard",
    ] {
        assert!(js.contains(needle), "app.js missing {needle}");
    }
}
