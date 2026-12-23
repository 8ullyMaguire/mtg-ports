use super::*;
use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use tempfile::tempdir;

fn fixture_cards() -> Vec<Card> {
    parse_cards_json(FIXTURE_CARDS).expect("fixture cards parse").0
}

fn fixture_opts() -> DeckOpts {
    DeckOpts {
        format: Some("modern".to_string()),
        author: Some("cleanroom-fixture".to_string()),
        ..Default::default()
    }
}

fn normalized_fixture() -> NormalizedDeck {
    let parsed = parse_decklist(FIXTURE_DECK).unwrap();
    normalize_deck(&parsed, &fixture_cards(), &fixture_opts(), "permitted-fixture").unwrap()
}

#[test]
fn cards_fixture_lookup_and_snapshot_parsing() {
    let cards = fixture_cards();
    assert_eq!(cards.len(), 30);
    assert!(cards.iter().all(|c| c.id.starts_with("p32-cleanroom-")));
    assert_eq!(
        card_from_name(&cards, "lightning bolt").unwrap().name,
        "Lightning Bolt"
    );
    let bolt = resolve_card(&cards, "Lightning Bolt", Some("M10"), Some("146"), None, None).unwrap();
    assert_eq!(bolt.name, "Lightning Bolt");
    assert_eq!(bolt.set, "m10");
    assert_eq!(bolt.collector_number, "146");
    // Extended set/collector only wins when the name agrees; otherwise falls
    // back to name lookup (upstream find_card behavior).
    let fallback = resolve_card(&cards, "Goblin Guide", Some("M10"), Some("146"), None, None).unwrap();
    assert_eq!(fallback.name, "Goblin Guide");
    let atraxa = resolve_card(&cards, "Atraxa, Praetors' Voice", None, None, None, Some("p32-cleanroom-oracle-0028")).unwrap();
    assert_eq!(atraxa.name, "Atraxa, Praetors' Voice");
    let split = resolve_card(&cards, "Fire /// Ice", None, None, None, None).unwrap();
    assert_eq!(split.name, "Fire // Ice");
    let split_first = resolve_card(&cards, "Fire", None, None, None, None).unwrap();
    assert_eq!(split_first.name, "Fire // Ice");
    assert!(resolve_card(&cards, "Not A Real Card", None, None, None, None)
        .unwrap_err()
        .to_string()
        .contains("card_not_found"));

    // Snapshot parser accepts {"data": [...]}, skips tokens and cards legal in
    // no format, and rejects malformed/empty snapshots.
    let bulk = json!({"data": [
        {"id":"t1","name":"Goblin Token","layout":"token","type_line":"Token Creature — Goblin","legalities":{"legacy":"legal"}},
        {"id":"u1","name":"Unplayable","layout":"normal","type_line":"Instant","legalities":{"legacy":"not_legal","vintage":"not_legal"}},
        {"id":"c1","name":"Import Bolt","set":"SMK","collector_number":"1","cmc":1,"type_line":"Instant","legalities":{"legacy":"legal"}}
    ]});
    let (parsed, skipped) = parse_cards_json(&bulk.to_string()).unwrap();
    assert_eq!(parsed.len(), 1);
    assert_eq!(skipped, 2);
    assert_eq!(parsed[0].name, "Import Bolt");
    assert_eq!(parsed[0].set, "smk");
    assert_eq!(parsed[0].oracle_id, parsed[0].id);
    assert!(parse_cards_json("not json").unwrap_err().to_string().contains("bad_import"));
    assert!(parse_cards_json("[]").unwrap_err().to_string().contains("bad_import"));
    assert!(parse_cards_json(r#"[{"set":"M10"}]"#).unwrap_err().to_string().contains("bad_import"));
}

#[test]
fn parse_arena_sections_extended_duplicates_and_ids() {
    let parsed = parse_decklist(FIXTURE_DECK).unwrap();
    assert_eq!(parsed.metadata.name.as_deref(), Some("P32 Cleanroom Mono-Red"));
    assert_eq!(parsed.counts.mainboard, 60);
    assert_eq!(parsed.counts.sideboard, 15);
    assert_eq!(parsed.counts.commander, 0);
    assert_eq!(parsed.counts.companion, 0);
    assert_eq!(parsed.counts.total, 75);
    let bolt = parsed.mainboard.iter().find(|e| e.name == "Lightning Bolt").unwrap();
    assert_eq!(bolt.quantity, 4, "2 + 2 Lightning Bolt lines must merge");
    let mountain = parsed.mainboard.iter().find(|e| e.name == "Mountain").unwrap();
    assert_eq!(mountain.quantity, 20);
    assert_eq!(mountain.set_code.as_deref(), Some("m10"));
    assert_eq!(mountain.collector_number.as_deref(), Some("243"));
    let regular = parsed_decklist_text(&parsed, false);
    let extended = parsed_decklist_text(&parsed, true);
    assert_eq!(regular, FIXTURE_EXPECTED_REGULAR);
    assert_eq!(extended, FIXTURE_EXPECTED_EXTENDED);
    assert_eq!(parsed.regular_sha256, sha256_hex(regular.as_bytes()));
    assert_eq!(parsed.extended_sha256, sha256_hex(extended.as_bytes()));
    assert_eq!(parsed.regular_sha256.len(), 64);
    assert_eq!(parsed.decklist_id.len(), 36);
    assert_eq!(parsed.decklist_id, decklist_id_from_sha(&parsed.regular_sha256));
    assert_ne!(parsed.regular_sha256, parsed.extended_sha256);
    assert_ne!(parsed.decklist_id, parsed.decklist_extended_id);

    let commander = parse_decklist(FIXTURE_COMMANDER).unwrap();
    assert_eq!(commander.metadata.name.as_deref(), Some("P32 Cleanroom Atraxa"));
    assert_eq!(commander.counts.mainboard, 60);
    assert_eq!(commander.counts.commander, 1);
    assert_eq!(commander.commander[0].name, "Atraxa, Praetors' Voice");
    assert_eq!(commander.mainboard.iter().find(|e| e.name == "Island").unwrap().quantity, 13);
}

#[test]
fn parse_inverted_comments_sb_prefix_and_multiple_decks() {
    let text = "\
// comment line
About
Name Inverted Test
Deck
Lightning Bolt 4
Mountain 20
SB: Goblin Guide 4
";
    let parsed = parse_decklist(text).unwrap();
    assert_eq!(parsed.metadata.name.as_deref(), Some("Inverted Test"));
    assert_eq!(parsed.counts.mainboard, 24);
    assert_eq!(parsed.counts.sideboard, 4);
    assert_eq!(parsed.mainboard.iter().find(|e| e.name == "Mountain").unwrap().quantity, 20);
    assert_eq!(parsed.mainboard.iter().find(|e| e.name == "Lightning Bolt").unwrap().quantity, 4);
    assert_eq!(parsed.sideboard[0].name, "Goblin Guide");

    let two = format!("{}\n\n{}", FIXTURE_DECK, FIXTURE_COMMANDER);
    let decks = parse_decklists(&two).unwrap();
    assert_eq!(decks.len(), 2);
    assert_eq!(decks[0].counts.mainboard, 60);
    assert_eq!(decks[1].counts.commander, 1);
    let value = parse_decklists_value(&two).unwrap();
    assert_eq!(value["count"], 2);
    assert_eq!(value["decks"].as_array().unwrap().len(), 2);

    // Multilingual header and section count suffix.
    let intl = "Deck (60)\n4 闪电击\n60 Mountain\nSideboard: 2\n4 Goblin Guide\n";
    let parsed_intl = parse_decklist(intl).unwrap();
    assert_eq!(parsed_intl.counts.mainboard, 64);
    assert_eq!(parsed_intl.counts.sideboard, 4);

    assert!(parse_decklist("").unwrap_err().to_string().contains("bad_decklist"));
    assert!(parse_decklist("just some prose").unwrap_err().to_string().contains("bad_decklist"));
    assert!(parse_decklist("Deck\n0 Lightning Bolt\n").unwrap_err().to_string().contains("invalid quantity"));
    assert!(parse_decklist("# only comments\n\n").unwrap_err().to_string().contains("bad_decklist"));
}

#[test]
fn normalize_fixture_and_validation_rules() {
    let deck = normalized_fixture();
    assert_eq!(deck.object, "normalized_deck");
    assert_eq!(deck.counts.mainboard, 60);
    assert_eq!(deck.counts.sideboard, 15);
    assert_eq!(deck.mainboard_dict["Lightning Bolt"], 4);
    assert_eq!(deck.mainboard_dict["Mountain"], 20);
    assert_eq!(deck.sideboard_dict["Smash to Smithereens"], 4);
    assert_eq!(deck.decklist, FIXTURE_EXPECTED_REGULAR);
    assert_eq!(deck.decklist_extended, FIXTURE_EXPECTED_EXTENDED);
    assert_eq!(deck.decklist_sha256, sha256_hex(deck.decklist.as_bytes()));
    assert_eq!(deck.decklist_extended_sha256, sha256_hex(deck.decklist_extended.as_bytes()));
    assert_eq!(deck.color, "R");
    assert_eq!(deck.color_identity, "R");
    assert_eq!(deck.archetype, "aggro");
    assert!((deck.avg_cmc - 97.0 / 55.0).abs() < 1e-9, "avg_cmc={}", deck.avg_cmc);
    assert_eq!(deck.type_counts["creatures"], 12);
    assert_eq!(deck.type_counts["lands"], 20);
    assert_eq!(deck.type_counts["artifacts"], 4);
    assert_eq!(deck.type_counts["enchantments"], 8);
    assert_eq!(deck.type_counts["instants"], 24);
    assert_eq!(deck.type_counts["sorceries"], 11);
    assert!(deck.sets.contains(&"M10".to_string()));
    assert!(deck.sets.contains(&"ZEN".to_string()));
    let meta = serde_json::to_value(&deck).unwrap();
    assert_eq!(meta["metadata"]["format"], "modern");
    assert_eq!(meta["object"], "normalized_deck");

    let commander = parse_decklist(FIXTURE_COMMANDER).unwrap();
    let cmd = normalize_deck(&commander, &fixture_cards(), &fixture_opts(), "permitted-fixture").unwrap();
    assert_eq!(cmd.counts.commander, 1);
    assert_eq!(cmd.counts.mainboard, 60);
    assert_eq!(cmd.commander[0].name, "Atraxa, Praetors' Voice");
    assert_eq!(cmd.mainboard_dict["Sol Ring"], 1);
    assert_eq!(cmd.color_identity, "WUBG");
    assert!(cmd.decklist.starts_with("Commander\n1 Atraxa, Praetors' Voice\n\nDeck\n1 Arcane Signet\n"));
    assert!(cmd.decklist.contains("\n1 Sol Ring\n"));

    let cards = fixture_cards();
    // Unknown card
    let err = normalize_deck(
        &parse_decklist("Deck\n1 Not A Real Card\n").unwrap(),
        &cards,
        &DeckOpts::default(),
        "user-supplied",
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("card_not_found") && err.contains("Not A Real Card"), "{err}");
    // 5-of violation
    let err = normalize_deck(
        &parse_decklist("Deck\n5 Lightning Bolt (M10) 146\n55 Mountain (M10) 243\n").unwrap(),
        &cards,
        &DeckOpts::default(),
        "user-supplied",
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("invalid_deck") && err.contains("Too many occurrences of 'Lightning Bolt': 5 > 4"), "{err}");
    // Commander singleton violation
    let mut singleton_raw = FIXTURE_COMMANDER.replace("1 Sol Ring (C21) 263", "2 Sol Ring (C21) 263");
    singleton_raw = singleton_raw.replace("13 Island (M10) 234", "12 Island (M10) 234");
    let err = normalize_deck(
        &parse_decklist(&singleton_raw).unwrap(),
        &cards,
        &DeckOpts::default(),
        "user-supplied",
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("invalid_deck") && err.contains("Too many occurrences of 'Sol Ring': 2 > 1"), "{err}");
    // Minimum deck size
    let err = normalize_deck(
        &parse_decklist("Deck\n4 Lightning Bolt (M10) 146\n20 Mountain (M10) 243\n").unwrap(),
        &cards,
        &DeckOpts::default(),
        "user-supplied",
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("invalid_deck") && err.contains("Invalid deck size: 24 < 60"), "{err}");
    // Oversized sideboard is cut to 15 with a warning.
    let main_part = FIXTURE_DECK.split("\nSideboard\n").next().unwrap();
    let oversized = format!(
        "{main_part}\nSideboard\n4 Smash to Smithereens (M13) 148\n4 Searing Blood (BNG) 111\n4 Dragon's Claw (M10) 203\n4 Molten Rain (MRD) 102\n1 Fire /// Ice (APC) 128\n"
    );
    let cut = normalize_deck(
        &parse_decklist(&oversized).unwrap(),
        &cards,
        &DeckOpts::default(),
        "user-supplied",
    )
    .unwrap();
    assert_eq!(cut.counts.sideboard, 15);
    assert!(cut.warnings.iter().any(|w| w.contains("Oversized sideboard (17) cut down to regular size (15)")), "{:?}", cut.warnings);
    // Companion validation + inclusion in sideboard
    let err = normalize_deck(
        &parse_decklist("Companion\n1 Lightning Bolt (M10) 146\nDeck\n60 Mountain (M10) 243\n").unwrap(),
        &cards,
        &DeckOpts::default(),
        "user-supplied",
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("invalid_deck") && err.contains("Not a companion card: 'Lightning Bolt'"), "{err}");
    let with_lurrus = normalize_deck(
        &parse_decklist("Companion\n1 Lurrus of the Dream-Den (IKO) 226\nDeck\n60 Mountain (M10) 243\n").unwrap(),
        &cards,
        &DeckOpts::default(),
        "user-supplied",
    )
    .unwrap();
    assert_eq!(with_lurrus.companion.len(), 1);
    assert_eq!(with_lurrus.companion[0].name, "Lurrus of the Dream-Den");
    assert_eq!(with_lurrus.sideboard_dict["Lurrus of the Dream-Den"], 1);
    assert_eq!(with_lurrus.counts.mainboard, 60);
    assert_eq!(with_lurrus.counts.sideboard, 1);
}

#[test]
fn export_formats_round_trip_shapes() {
    let deck = normalized_fixture();
    assert_eq!(export_deck_text(&deck, "arena").unwrap(), FIXTURE_EXPECTED_REGULAR);
    assert_eq!(export_deck_text(&deck, "arena-extended").unwrap(), FIXTURE_EXPECTED_EXTENDED);
    let json_text = export_deck_text(&deck, "json").unwrap();
    let doc: Value = serde_json::from_str(&json_text).unwrap();
    assert_eq!(doc["metadata"]["format"], "modern");
    assert_eq!(doc["decklist"], FIXTURE_EXPECTED_EXTENDED);
    assert_eq!(doc["decklist_id"], deck.decklist_id);
    let forge = export_deck_text(&deck, "forge").unwrap();
    assert!(forge.starts_with("[metadata]\nName=P32 Cleanroom Mono-Red"));
    assert!(forge.contains("Format=modern"));
    assert!(forge.contains("Author=cleanroom-fixture"));
    assert!(forge.contains("Source=permitted-fixture"));
    assert!(forge.contains("[Main]\n4 Eidolon of the Great Revel|JOU"));
    assert!(forge.contains("4 Lightning Bolt|M10"));
    assert!(forge.contains("[Sideboard]\n4 Dragon's Claw|M10"));
    assert!(forge.contains("4 Smash to Smithereens|M13"));
    let xmage = export_deck_text(&deck, "xmage").unwrap();
    assert!(xmage.starts_with("NAME:P32 Cleanroom Mono-Red"));
    assert!(xmage.contains("FORMAT:modern"));
    assert!(xmage.contains("SOURCE:permitted-fixture"));
    assert!(xmage.contains("4 [M10:146] Lightning Bolt"));
    assert!(xmage.contains("SB: 4 [M13:148] Smash to Smithereens"));
    assert!(xmage.contains("20 [M10:243] Mountain"));
    assert!(export_deck_text(&deck, "nope").unwrap_err().to_string().contains("bad_query"));

    let commander = parse_decklist(FIXTURE_COMMANDER).unwrap();
    let cmd = normalize_deck(&commander, &fixture_cards(), &fixture_opts(), "permitted-fixture").unwrap();
    let cmd_forge = export_deck_text(&cmd, "forge").unwrap();
    assert!(cmd_forge.contains("[Commander]\n1 Atraxa, Praetors' Voice|C16"));
    let cmd_xmage = export_deck_text(&cmd, "xmage").unwrap();
    assert!(cmd_xmage.contains("1 [C21:263] Sol Ring"));
    assert!(cmd_xmage.contains("SB: 1 [C16:28] Atraxa, Praetors' Voice"));
    // Split card exports use the first face name.
    let fire = normalized_fixture();
    let mut fire_deck = fire.clone();
    fire_deck.mainboard.push(NormalizedEntry {
        quantity: 1,
        name: "Fire // Ice".to_string(),
        set: "apc".to_string(),
        collector_number: "128".to_string(),
        mana_cost: "{1}{R} // {1}{U}".to_string(),
        cmc: 2.0,
        type_line: "Instant // Instant".to_string(),
        rarity: "uncommon".to_string(),
        color_identity: vec!["R".into(), "U".into()],
        is_basic_land: false,
        foil: false,
        card_id: "p32-cleanroom-0029".to_string(),
    });
    assert!(export_deck_text(&fire_deck, "forge").unwrap().contains("1 Fire|APC"));
    assert!(export_deck_text(&fire_deck, "xmage").unwrap().contains("1 [APC:128] Fire"));
}

#[test]
fn forge_and_xmage_exports_import_back() {
    let deck = normalized_fixture();
    let forge = export_deck_text(&deck, "forge").unwrap();
    let parsed_forge = parse_decklist(&forge).unwrap();
    assert_eq!(parsed_forge.metadata.name.as_deref(), Some("P32 Cleanroom Mono-Red"));
    assert_eq!(parsed_forge.metadata.format.as_deref(), Some("modern"));
    assert_eq!(parsed_forge.metadata.author.as_deref(), Some("cleanroom-fixture"));
    assert_eq!(parsed_forge.counts.mainboard, 60);
    assert_eq!(parsed_forge.counts.sideboard, 15);
    let bolt = parsed_forge.mainboard.iter().find(|e| e.name == "Lightning Bolt").unwrap();
    assert_eq!(bolt.quantity, 4);
    assert_eq!(bolt.set_code.as_deref(), Some("m10"));
    assert_eq!(bolt.collector_number, None, "Forge lines carry only Name|SET");
    let side = parsed_forge.sideboard.iter().find(|e| e.name == "Smash to Smithereens").unwrap();
    assert_eq!(side.quantity, 4);
    assert_eq!(side.set_code.as_deref(), Some("m13"));
    let renorm = normalize_deck(&parsed_forge, &fixture_cards(), &fixture_opts(), "user-supplied").unwrap();
    assert_eq!(renorm.counts.mainboard, 60);
    assert_eq!(renorm.counts.sideboard, 15);

    let xmage = export_deck_text(&deck, "xmage").unwrap();
    let parsed_xmage = parse_decklist(&xmage).unwrap();
    assert_eq!(parsed_xmage.metadata.name.as_deref(), Some("P32 Cleanroom Mono-Red"));
    assert_eq!(parsed_xmage.metadata.format.as_deref(), Some("modern"));
    assert_eq!(parsed_xmage.metadata.author.as_deref(), Some("cleanroom-fixture"));
    assert_eq!(parsed_xmage.counts.mainboard, 60);
    assert_eq!(parsed_xmage.counts.sideboard, 15);
    let xbolt = parsed_xmage.mainboard.iter().find(|e| e.name == "Lightning Bolt").unwrap();
    assert_eq!(xbolt.quantity, 4);
    assert_eq!(xbolt.set_code.as_deref(), Some("m10"));
    assert_eq!(xbolt.collector_number.as_deref(), Some("146"));
    let xside = parsed_xmage.sideboard.iter().find(|e| e.name == "Smash to Smithereens").unwrap();
    assert_eq!(xside.set_code.as_deref(), Some("m13"));
    assert_eq!(xside.collector_number.as_deref(), Some("148"));
    let renorm_x = normalize_deck(&parsed_xmage, &fixture_cards(), &fixture_opts(), "user-supplied").unwrap();
    assert_eq!(renorm_x.counts.mainboard, 60);
    assert_eq!(renorm_x.counts.sideboard, 15);

    // Commander round-trips: Forge keeps a [Commander] section; XMage puts
    // the commander in `SB:` lines and the mainboard stays at 60 cards.
    let commander = parse_decklist(FIXTURE_COMMANDER).unwrap();
    let cmd = normalize_deck(&commander, &fixture_cards(), &fixture_opts(), "permitted-fixture").unwrap();
    let cmd_forge_text = export_deck_text(&cmd, "forge").unwrap();
    let cmd_forge = parse_decklist(&cmd_forge_text).unwrap();
    assert_eq!(cmd_forge.counts.commander, 1);
    assert_eq!(cmd_forge.counts.mainboard, 60);
    assert_eq!(cmd_forge.commander[0].name, "Atraxa, Praetors' Voice");
    assert_eq!(cmd_forge.commander[0].set_code.as_deref(), Some("c16"));
    let cmd_xmage_text = export_deck_text(&cmd, "xmage").unwrap();
    let cmd_xmage = parse_decklist(&cmd_xmage_text).unwrap();
    assert_eq!(cmd_xmage.counts.mainboard, 60);
    assert!(cmd_xmage.sideboard.iter().any(|e| e.name == "Atraxa, Praetors' Voice"));
    assert_eq!(cmd_xmage.metadata.name.as_deref(), Some("P32 Cleanroom Atraxa"));

    assert_eq!(
        descriptive_export_filename(
            "forge",
            Some("2024-12-19"),
            Some("Benji_the_Brewer"),
            Some("Delirious Discard")
        ),
        "forge_2024-12-19__Benji_the_Brewer_Delirious_Discard.dck"
    );
    assert_eq!(
        descriptive_export_filename("modern", None, Some("cleanroom-fixture"), Some("P32 Cleanroom Mono-Red")),
        "modern__cleanroom-fixture_P32_Cleanroom_Mono-Red.txt"
    );
    assert_eq!(descriptive_export_filename("json", None, None, None), "json.json");
}

#[test]
fn source_policy_allows_explicit_modes_and_refuses_scraping_names() {
    assert!(validate_source_name(None).unwrap_err().to_string().contains("source_required"));
    assert_eq!(validate_source_name(Some(" user-supplied ")).unwrap(), "user-supplied");
    assert_eq!(validate_source_name(Some("permitted-fixture")).unwrap(), "permitted-fixture");
    assert_eq!(validate_source_name(Some("permitted-snapshot/")).unwrap(), "permitted-snapshot");
    for disabled in ["youtube", "aetherhub", "archidekt", "goldfish", "moxfield", "tappedout", "mtggoldfish", "edhrec"] {
        let err = validate_source_name(Some(disabled)).unwrap_err().to_string();
        assert!(err.contains("source_disabled"), "{disabled}: {err}");
        assert!(err.contains(disabled), "{disabled}: {err}");
    }
    assert!(validate_source_name(Some("unknown-place"))
        .unwrap_err()
        .to_string()
        .contains("unknown_source"));
    let (allowed, disabled) = source_policy_lists().unwrap();
    assert_eq!(allowed.len(), 3);
    assert!(disabled.len() >= 44);
    assert!(disabled.iter().any(|(n, _)| n == "youtube"));
    assert!(disabled.iter().any(|(n, _)| n == "17lands"));
    assert!(disabled.iter().any(|(n, _)| n == "untapped"));
}

#[test]
fn app_seed_import_dedupe_provenance_export_state_and_cards() {
    let dir = tempdir().unwrap();
    let mut app = App::open(dir.path()).unwrap();
    let status = app.status_summary().unwrap();
    assert_eq!(status["port"], "p32-mtg-mazz3rr");
    assert_eq!(status["runtime"], "rust-single-binary");
    assert_eq!(status["cards"], 30);
    assert_eq!(status["card_snapshots"], 1);
    assert_eq!(status["decks"], 2);
    assert_eq!(status["decklists"], 4);
    assert_eq!(status["imports"], 0);
    assert_eq!(status["routes"], 22);
    assert_eq!(status["scraping"], false);
    assert_eq!(status["network"], false);
    assert_eq!(status["source_modes"].as_array().unwrap().len(), 3);
    assert_eq!(status["active_snapshot"]["version"], "embedded-fixture-1");
    assert_eq!(status["active_snapshot"]["sha256"], sha256_hex(FIXTURE_CARDS.as_bytes()));
    assert!(status["fixture_hashes"].as_array().unwrap().iter().any(|h| {
        h["name"] == "fixtures/cards.json" && h["sha256"] == sha256_hex(FIXTURE_CARDS.as_bytes())
    }));
    let prov = app.provenance().unwrap();
    assert!(prov["count"].as_i64().unwrap() >= 4);
    let prov_sources: Vec<String> = prov["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["source"].as_str().unwrap_or("").to_string())
        .collect();
    assert!(prov_sources.contains(&"embedded:fixtures/cards.json".to_string()));
    assert!(prov_sources.contains(&"embedded:fixtures/deck-arena.txt".to_string()));
    assert!(prov_sources.contains(&"embedded:fixtures/deck-commander.txt".to_string()));

    // Card lookups
    let bolt = app.card_detail("Lightning Bolt", None, None, None).unwrap();
    assert_eq!(bolt["name"], "Lightning Bolt");
    assert_eq!(bolt["name"], "Lightning Bolt");
    let on_collector = app.card_detail("Lightning Bolt", Some("m10"), Some("146"), None).unwrap();
    assert_eq!(on_collector["id"], "p32-cleanroom-0001");
    let atraxa = app.card_detail("Atraxa, Praetors' Voice", None, None, Some("p32-cleanroom-oracle-0028")).unwrap();
    assert_eq!(atraxa["set"], "c16");
    assert!(app.card_detail("Nope", None, None, None).unwrap_err().to_string().contains("card_not_found"));
    let cards = app.cards_summary(Some("bolt")).unwrap();
    assert_eq!(cards["count"], 2);
    assert!(cards["cards"].as_array().unwrap().iter().any(|c| c["name"] == "Lightning Bolt"));
    assert!(cards["cards"].as_array().unwrap().iter().any(|c| c["name"] == "Rift Bolt"));

    // Deck import with different raw (comment) but same normalised decklist:
    // deck row inserts, regular/extended decklist rows dedupe by SHA-256.
    let variant = format!("{}\n# second copy with comment\n", FIXTURE_DECK.trim_end());
    let imported = app.import_deck(&variant, Some("user-supplied"), fixture_opts()).unwrap();
    assert_eq!(imported["imported"], true);
    assert_eq!(imported["duplicate"], false);
    let variant_id = imported["deck_id"].as_i64().unwrap();
    let variant_slug = imported["slug"].as_str().unwrap().to_string();
    assert_eq!(imported["decklist_sha256"], sha256_hex(FIXTURE_EXPECTED_REGULAR.as_bytes()));
    assert_eq!(app.decks_summary(None, None).unwrap()["count"], 3);
    let lists = app.conn.query_row("SELECT COUNT(*) FROM decklists", [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(lists, 4, "regular/extended decklists deduped by content hash");
    let prov_after = app.provenance().unwrap();
    let prov_count_after = prov_after["count"].as_i64().unwrap();
    assert!(prov_after["entries"].as_array().unwrap().iter().any(|e| {
        e["source"] == "import:decklist:user-supplied" && e["sha256"] == sha256_hex(variant.as_bytes())
    }));
    let duplicate = app.import_deck(&variant, Some("user-supplied"), fixture_opts()).unwrap();
    assert_eq!(duplicate["duplicate"], true);
    assert_eq!(duplicate["inserted"], 0);
    assert_eq!(duplicate["existing_deck_id"], variant_id);
    assert_eq!(app.decks_summary(None, None).unwrap()["count"], 3);
    assert_eq!(app.provenance().unwrap()["count"].as_i64().unwrap(), prov_count_after);

    // Disabled/missing source never mutates the database.
    let before = app.decks_summary(None, None).unwrap()["count"].as_i64().unwrap();
    assert!(app.import_deck(FIXTURE_DECK, Some("youtube"), DeckOpts::default()).unwrap_err().to_string().contains("source_disabled"));
    assert!(app.import_deck(FIXTURE_DECK, Some("aetherhub"), DeckOpts::default()).unwrap_err().to_string().contains("source_disabled"));
    assert!(app.import_deck(FIXTURE_DECK, None, DeckOpts::default()).unwrap_err().to_string().contains("source_required"));
    assert_eq!(app.decks_summary(None, None).unwrap()["count"].as_i64().unwrap(), before);

    // Filtering and detail/export.
    assert_eq!(app.decks_summary(Some("modern"), None).unwrap()["count"], 2);
    assert_eq!(app.decks_summary(Some("commander"), None).unwrap()["count"], 1);
    assert_eq!(app.decks_summary(Some("modern"), Some("aggro")).unwrap()["count"], 2);
    let detail = app.deck_detail(&variant_slug).unwrap();
    assert_eq!(detail["name"], "P32 Cleanroom Mono-Red");
    assert_eq!(detail["metadata"]["format"], "modern");
    assert_eq!(detail["counts"]["mainboard"], 60);
    let export = app.deck_export(&variant_slug, "arena").unwrap();
    assert_eq!(export["text"], FIXTURE_EXPECTED_REGULAR);
    assert_eq!(export["sha256"], sha256_hex(FIXTURE_EXPECTED_REGULAR.as_bytes()));
    assert!(app.deck_export(&variant_slug, "bogus").unwrap_err().to_string().contains("bad_query"));
    assert!(app.deck_detail("does-not-exist").unwrap_err().to_string().contains("deck_not_found"));

    // State export/import round-trip into a fresh data dir.
    let state = app.export_state().unwrap();
    assert_eq!(state["schema"], "port-p32-mtg-mazz3rr.state.v1");
    assert_eq!(state["decks"].as_array().unwrap().len(), 3);
    assert_eq!(state["cards_snapshot"]["sha256"], sha256_hex(FIXTURE_CARDS.as_bytes()));
    let state_raw = serde_json::to_string_pretty(&state).unwrap();
    let dir2 = tempdir().unwrap();
    let mut app2 = App::open(dir2.path()).unwrap();
    assert_eq!(app2.decks_summary(None, None).unwrap()["count"], 2);
    let state_import = app2.import_state(&state_raw, Some("user-supplied")).unwrap();
    assert_eq!(state_import["imported"], true);
    assert_eq!(state_import["decks_inserted"], 1);
    assert_eq!(state_import["decks_skipped"], 2);
    assert_eq!(state_import["cards_snapshot_duplicate"], true);
    assert_eq!(app2.decks_summary(None, None).unwrap()["count"], 3);
    assert!(app2.provenance().unwrap()["entries"].as_array().unwrap().iter().any(|e| {
        e["source"] == "import:state:user-supplied"
    }));
    let state_dup = app2.import_state(&state_raw, Some("user-supplied")).unwrap();
    assert_eq!(state_dup["duplicate"], true);
    assert_eq!(state_dup["inserted"], 0);
    // Auto-detect JSON state import via import_auto.
    let dir3 = tempdir().unwrap();
    let mut app3 = App::open(dir3.path()).unwrap();
    let auto = app3.import_auto(&state_raw, Some("user-supplied"), Some("state.json")).unwrap();
    assert_eq!(auto["object"], "state_import");
    assert_eq!(app3.decks_summary(None, None).unwrap()["count"], 3);

    // Card snapshot import, dedupe, export and permissions.
    let custom = json!([
        {"id":"p32-smoke-1","name":"Smoke Bolt","mana_cost":"{R}","cmc":1,"type_line":"Instant","set":"SMK","collector_number":"1","oracle_id":"p32-smoke-oracle-1","legalities":{"legacy":"legal"}},
        {"id":"p32-smoke-2","name":"Smoke Land","cmc":0,"type_line":"Basic Land — Island","set":"SMK","collector_number":"2","oracle_id":"p32-smoke-oracle-2","color_identity":["U"],"legalities":{"legacy":"legal"}}
    ]);
    let custom_raw = serde_json::to_string_pretty(&custom).unwrap();
    let card_import = app.import_cards(&custom_raw, Some("user-supplied"), Some("smoke-v2")).unwrap();
    assert_eq!(card_import["imported"], true);
    assert_eq!(card_import["cards"], 2);
    assert_eq!(card_import["version"], "smoke-v2");
    assert_eq!(app.status_summary().unwrap()["cards"], 2);
    assert_eq!(app.status_summary().unwrap()["card_snapshots"], 2);
    assert_eq!(app.status_summary().unwrap()["active_snapshot"]["version"], "smoke-v2");
    assert_eq!(app.snapshots_summary().unwrap()["count"], 2);
    assert_eq!(app.snapshot_detail(2).unwrap()["version"], "smoke-v2");
    assert!(app.snapshot_detail(99).unwrap_err().to_string().contains("snapshot_not_found"));
    assert_eq!(app.cards_summary(None).unwrap()["count"], 2);
    let dup_cards = app.import_cards(&custom_raw, Some("user-supplied"), Some("smoke-v2")).unwrap();
    assert_eq!(dup_cards["duplicate"], true);
    assert_eq!(dup_cards["inserted"], 0);
    assert!(app.import_cards(&custom_raw, Some("youtube"), None).unwrap_err().to_string().contains("source_disabled"));
    assert!(app.import_cards(&custom_raw, None, None).unwrap_err().to_string().contains("source_required"));
    let out_path = dir.path().join("cards-export.json");
    let exported = app.export_cards(Some(&out_path)).unwrap();
    assert_eq!(exported["exported"], true);
    assert_eq!(fs::read_to_string(&out_path).unwrap(), custom_raw);
    assert_eq!(exported["sha256"], sha256_hex(custom_raw.as_bytes()));
    let db_meta = fs::metadata(port_core::db_path(dir.path())).unwrap();
    assert_eq!(db_meta.permissions().mode() & 0o777, 0o600);
}

#[test]
fn ui_render_pages_and_assets_strings() {
    let dir = tempdir().unwrap();
    let app = App::open(dir.path()).unwrap();
    let q = HashMap::new();
    let root = app.render_page("/", &q).unwrap().unwrap();
    assert!(root.contains("<!doctype html"));
    assert!(root.contains("/static/style.css"));
    assert!(root.contains("<form id=\"deck-form\""));
    assert!(root.contains("user-supplied"));
    assert!(root.contains("youtube"));
    assert!(root.contains("id=\"card-form\""), "card bulk import form rendered");
    assert!(root.contains("id=\"cards-json\""));
    assert!(root.contains("id=\"load-sample\""), "sample fixture loader rendered");
    assert!(root.contains("id=\"deck-author\""), "author override rendered");
    assert!(root.contains("class=\"skip-link\""), "skip link rendered");
    assert!(root.contains("aria-current=\"page\""), "current nav item marked");
    assert!(root.contains("payload[i]") || root.contains("P32 Cleanroom Mono-Red") || root.contains("deck-form"));
    let import_page = app.render_page("/import", &q).unwrap().unwrap();
    assert!(import_page.contains("Import deck data"));
    assert!(import_page.contains("aria-current=\"page\""));
    let decks = app.render_page("/decks", &q).unwrap().unwrap();
    assert!(decks.contains("P32 Cleanroom Mono-Red"));
    assert!(decks.contains("P32 Cleanroom Atraxa"));
    assert!(decks.contains("/decks/p32-cleanroom-mono-red"));
    let detail = app.render_page("/decks/p32-cleanroom-mono-red", &q).unwrap().unwrap();
    assert!(detail.contains("Mainboard"));
    assert!(detail.contains("Lightning Bolt"));
    assert!(detail.contains("Sideboard"));
    assert!(detail.contains("/api/decks/p32-cleanroom-mono-red/export?format=forge"));
    assert!(detail.contains("raw=1&amp;download=1"));
    assert!(detail.contains("download=\"forge__cleanroom-fixture_P32_Cleanroom_Mono-Red.dck\""));
    assert!(detail.contains("class=\"table-wrap\""));
    assert!(detail.contains("aria-current=\"page\""));
    let cards = app.render_page("/cards", &q).unwrap().unwrap();
    assert!(cards.contains("Lightning Bolt"));
    assert!(cards.contains("/cards/Lightning%20Bolt"));
    let card_page = app.render_page("/cards/Lightning%20Bolt", &q).unwrap().unwrap();
    assert!(card_page.contains("Lightning Bolt"));
    assert!(card_page.contains("p32-cleanroom-0001"));
    let sources = app.render_page("/sources", &q).unwrap().unwrap();
    assert!(sources.contains("youtube"));
    assert!(sources.contains("disabled"));
    assert!(sources.contains("user-supplied"));
    let prov = app.render_page("/provenance", &q).unwrap().unwrap();
    assert!(prov.contains("embedded:fixtures/cards.json"));
    assert!(prov.contains("Provenance"));
    assert!(prov.contains("class=\"table-wrap\""));
    assert!(prov.contains("class=\"hash\""));
    assert!(app.render_page("/nope", &q).unwrap().is_none());
    assert!(app.render_page("/decks/missing", &q).unwrap_err().to_string().contains("deck_not_found"));
    assert!(app.render_page("/cards/Missing", &q).unwrap_err().to_string().contains("card_not_found"));
    assert!(ASSET_INDEX.contains("mtg-mazz3rr"));
    assert!(ASSET_INDEX.contains("class=\"skip-link\""));
    assert!(ASSET_APP_JS.contains("/api/normalize"));
    assert!(ASSET_APP_JS.contains("/api/import-cards"));
    assert!(ASSET_APP_JS.contains("load-sample"));
    assert!(ASSET_STYLE.contains("color-scheme"));
    assert!(ASSET_STYLE.contains(":focus-visible"));
    assert!(ASSET_STYLE.contains(".table-wrap"));
    assert!(ASSET_STYLE.contains("prefers-color-scheme"));
    assert!(fixture_hashes().iter().all(|(_, h, _)| h.len() == 64));
    assert_eq!(fixture_hashes().len(), 10);
}
