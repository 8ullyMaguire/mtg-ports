use super::*;
use std::fs;

#[test]
fn moxfield_fixture_fetch_preserves_printing_and_converts() {
    let decks = fixture_decks("moxfield", FIXTURE_USERNAME).unwrap();
    assert_eq!(decks.len(), 2);
    let arcades = &decks[0];
    assert_eq!(arcades.source, "moxfield");
    assert_eq!(arcades.name, "Arcades Aggro");
    assert_eq!(arcades.format, "commander");
    assert_eq!(
        arcades.public_url.as_deref(),
        Some("https://www.moxfield.com/decks/arcades-aggro")
    );
    assert_eq!(arcades.commanders.len(), 1);
    assert_eq!(arcades.companions.len(), 0);
    assert_eq!(arcades.mainboard.len(), 3);
    assert_eq!(arcades.sideboard.len(), 1);

    // M21/123p promo -> set M21 drops first char, collector drops trailing p.
    let bolt = &arcades.mainboard[0];
    assert_eq!(bolt.set, "21");
    assert_eq!(bolt.set_nr, "123");
    // PLST/M21-456 -> set M21, collector 456.
    let fire_ice = &arcades.mainboard[2];
    assert_eq!(fire_ice.name, "Fire // Ice");
    assert_eq!(fire_ice.set, "M21");
    assert_eq!(fire_ice.set_nr, "456");

    let conv = convert_deck_to_xmage(arcades);
    assert_eq!(
        conv.content,
        "4 [21:123] Lightning Bolt\n2 [ELD:115] Bonecrusher Giant\n1 [M21:456] Fire // Ice\nSB: 1 [M19:212] Arcades, the Strategist\n"
    );
    assert_eq!(conv.problematic, vec!["Bonecrusher Giant // Stomp"]);
    assert_eq!(
        problematic_message(1),
        "     [!] 1 card(s) might not have been imported incorrectly, check your deck."
    );

    let modern = &decks[1];
    assert_eq!(modern.name, "Fixture Modern");
    assert_eq!(modern.format, "modern");
    assert_eq!(modern.companions.len(), 1);
    let conv2 = convert_deck_to_xmage(modern);
    assert_eq!(
        conv2.content,
        "4 [M19:314] Llanowar Elves\n4 [M21:159] Shock\nSB: 2 [M21:96] Duress\n"
    );
    assert!(conv2.problematic.is_empty());
}

#[test]
fn mtggoldfish_fixture_html_fetch_and_convert() {
    let decks = fixture_decks("mtggoldfish", FIXTURE_USERNAME).unwrap();
    assert_eq!(decks.len(), 1);
    let deck = &decks[0];
    assert_eq!(deck.name, "Goldfish Goblins");
    assert_eq!(deck.format, "modern");
    assert_eq!(deck.deck_id, "1234567");
    assert_eq!(deck.mainboard.len(), 2);
    assert_eq!(deck.mainboard[0].name, "Goblin Guide");
    assert_eq!(deck.mainboard[0].set, "ZEN");
    assert_eq!(deck.mainboard[0].set_nr, "-1");
    // HTML entity plus <timeshifted> marker is stripped from the name.
    assert_eq!(deck.mainboard[1].name, "Lightning Bolt");
    assert_eq!(deck.mainboard[1].set, "M10");
    assert_eq!(deck.sideboard.len(), 1);
    assert_eq!(deck.sideboard[0].name, "Smash to Smithereens");
    let conv = convert_deck_to_xmage(deck);
    assert_eq!(
        conv.content,
        "4 [ZEN:-1] Goblin Guide\n4 [M10:-1] Lightning Bolt\nSB: 2 [ORI:-1] Smash to Smithereens\n"
    );
    assert!(conv.problematic.is_empty());
}

#[test]
fn archidekt_fixture_json_fetch_and_convert() {
    let decks = fixture_decks("archidekt", FIXTURE_USERNAME).unwrap();
    assert_eq!(decks.len(), 1);
    let deck = &decks[0];
    assert_eq!(deck.name, "Archidekt Control");
    assert_eq!(deck.format, "commander");
    assert_eq!(deck.commanders.len(), 1);
    assert_eq!(deck.commanders[0].name, "Atraxa, Praetors' Voice");
    assert_eq!(deck.commanders[0].set, "C16");
    assert_eq!(deck.companions.len(), 1);
    assert_eq!(deck.mainboard.len(), 2);
    assert_eq!(deck.mainboard[0].name, "Counterspell");
    assert_eq!(deck.mainboard[1].name, "Sol Ring");
    assert_eq!(deck.sideboard.len(), 1);
    let conv = convert_deck_to_xmage(deck);
    assert_eq!(
        conv.content,
        "4 [MH2:-1] Counterspell\n4 [C21:-1] Sol Ring\nSB: 1 [C16:-1] Atraxa, Praetors' Voice\n"
    );
}

#[test]
fn tappedout_fixture_html_fetch_and_convert() {
    let decks = fixture_decks("tappedout", FIXTURE_USERNAME).unwrap();
    assert_eq!(decks.len(), 1);
    let deck = &decks[0];
    assert_eq!(deck.name, "Tappedout Dragons");
    assert_eq!(deck.format, "commander");
    assert_eq!(deck.commanders.len(), 1);
    assert_eq!(deck.commanders[0].name, "The Ur-Dragon");
    assert_eq!(deck.companions.len(), 1);
    assert_eq!(deck.mainboard.len(), 2);
    assert_eq!(deck.mainboard[0].name, "Dragonspeaker Shaman");
    assert_eq!(deck.mainboard[0].set_nr, "88");
    assert_eq!(deck.sideboard.len(), 1);
    assert_eq!(deck.sideboard[0].name, "Negate");
    let conv = convert_deck_to_xmage(deck);
    assert_eq!(
        conv.content,
        "4 [SCG:88] Dragonspeaker Shaman\n2 [M19:230] Dragon's Hoard\nSB: 1 [C17:48] The Ur-Dragon\n"
    );
}

#[test]
fn dck_format_exact_lines_and_commander_sideboard() {
    let card = |qty, name: &str, set: &str, nr: &str, layout: &str| DeckCard {
        quantity: qty,
        name: name.to_string(),
        set: set.to_string(),
        set_nr: nr.to_string(),
        layout: layout.to_string(),
    };
    let modern = Deck {
        source: "moxfield".into(),
        username: "u".into(),
        deck_id: "d".into(),
        name: "Modern Test".into(),
        format: "modern".into(),
        public_url: None,
        commanders: vec![card(1, "Should Not Appear", "CMD", "1", "normal")],
        companions: vec![card(1, "Companion Ignored", "CMP", "2", "normal")],
        mainboard: vec![
            card(4, "Lightning Bolt", "M10", "146", "normal"),
            card(1, "Fire // Ice", "APC", "128", "split"),
            card(2, "Bonecrusher Giant // Stomp", "ELD", "115", "adventure"),
        ],
        sideboard: vec![card(2, "Negate", "M20", "62", "normal")],
    };
    let conv = convert_deck_to_xmage(&modern);
    assert_eq!(
        conv.content,
        "4 [M10:146] Lightning Bolt\n1 [APC:128] Fire // Ice\n2 [ELD:115] Bonecrusher Giant\nSB: 2 [M20:62] Negate\n"
    );
    assert_eq!(conv.problematic, vec!["Bonecrusher Giant // Stomp"]);
    assert_eq!(card_count(&modern), 9);

    let commander = Deck {
        format: "commander".into(),
        sideboard: vec![card(2, "Dropped Sideboard", "M20", "62", "normal")],
        companions: vec![card(1, "Ignored Companion", "IKO", "226", "normal")],
        commanders: vec![card(1, "Arcades, the Strategist", "M19", "212", "normal")],
        ..modern
    };
    let conv = convert_deck_to_xmage(&commander);
    assert_eq!(
        conv.content,
        "4 [M10:146] Lightning Bolt\n1 [APC:128] Fire // Ice\n2 [ELD:115] Bonecrusher Giant\nSB: 1 [M19:212] Arcades, the Strategist\n"
    );
    assert_eq!(card_count(&commander), 8);
}

#[test]
fn per_source_output_subfolder_layout_and_name_sanitizing() {
    let dir = tempfile::tempdir().unwrap();
    let cases = [
        ("moxfield", "Fixture Modern", "modern", "modern/Fixture Modern.dck"),
        (
            "mtggoldfish",
            "Goldfish Goblins",
            "modern",
            "MtgGoldfish/modern/Goldfish Goblins.dck",
        ),
        (
            "archidekt",
            "Archidekt Control",
            "commander",
            "Archidekt/commander/Archidekt Control.dck",
        ),
        (
            "tappedout",
            "Tappedout Dragons",
            "commander",
            "Tappedout/commander/Tappedout Dragons.dck",
        ),
    ];
    for (source, name, format, expected) in cases {
        let path = output_path(dir.path(), source, name, format);
        assert_eq!(path, dir.path().join(expected), "source {source}");
    }
    assert_eq!(
        output_path(dir.path(), "moxfield", "A/B:C*?<>|", "modern"),
        dir.path().join("modern").join("ABC.dck")
    );
    assert_eq!(sanitize_component(""), "deck");

    let deck = Deck {
        source: "mtggoldfish".into(),
        username: FIXTURE_USERNAME.into(),
        deck_id: "1234567".into(),
        name: "Goldfish Goblins".into(),
        format: "modern".into(),
        public_url: None,
        commanders: vec![],
        companions: vec![],
        mainboard: vec![DeckCard {
            quantity: 4,
            name: "Goblin Guide".into(),
            set: "ZEN".into(),
            set_nr: "-1".into(),
            layout: "normal".into(),
        }],
        sideboard: vec![],
    };
    let written = write_dck(dir.path(), &deck).unwrap();
    assert_eq!(written.bytes, 24);
    assert!(written.path.ends_with("MtgGoldfish/modern/Goldfish Goblins.dck"));
    assert_eq!(
        fs::read_to_string(&written.path).unwrap(),
        "4 [ZEN:-1] Goblin Guide\n"
    );
}

#[test]
fn legacy_config_roundtrip_and_validation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.json");
    let initial = load_config_file(&path).unwrap();
    assert_eq!(initial, LegacyConfig::default());
    let mut cfg = LegacyConfig::default();
    cfg.folder = "./decks".into();
    cfg.moxfield = "fixture_mage".into();
    cfg.tappedout = "other_user".into();
    let text = save_config_file(&path, &cfg).unwrap();
    assert!(text.contains("\n    \"folder\": \"./decks\""), "{text}");
    assert!(text.ends_with('}'));
    let loaded = load_config_file(&path).unwrap();
    assert_eq!(loaded, cfg);
    assert_eq!(loaded.mtggoldfish, "");

    fs::write(&path, "{not json").unwrap();
    let err = load_config_file(&path).unwrap_err().to_string();
    assert!(err.contains("bad_config"), "{err}");
    fs::write(&path, "[]").unwrap();
    let err = load_config_file(&path).unwrap_err().to_string();
    assert!(err.contains("bad_config"), "{err}");
    fs::write(&path, "{\"moxfield\": 12}").unwrap();
    let err = load_config_file(&path).unwrap_err().to_string();
    assert!(err.contains("bad_config"), "{err}");
}

#[test]
fn legacy_help_text_matches_upstream_options() {
    let help = legacy_help_text("port-p46-mtg-to-xmage");
    for needle in [
        "usage: port-p46-mtg-to-xmage [-h] [-moxfield username] [-mtggoldfish username] [-archidekt username] [-tappedout username] [-o path]",
        "MTG-To-Xmage | Download your online MTG decks to the XMage format",
        "  -h, --help            show this help message and exit",
        "  -moxfield username    Your username for Moxfield",
        "  -mtggoldfish username",
        "                        Your username for MtgGoldfish",
        "  -archidekt username   Your username for Archidekt",
        "  -tappedout username   Your username for Tappedout",
        "  -o path               Path to the folder to download your decks to",
        "  -v                    Verbose mode",
        "  -vv                   Super Verbose mode",
    ] {
        assert!(help.contains(needle), "missing help line: {needle}");
    }
    assert!(help.ends_with("Super Verbose mode\n"));
    assert_eq!(normalize_source("Moxfield").unwrap(), "moxfield");
    assert_eq!(normalize_source("mtg-goldfish").unwrap(), "mtggoldfish");
    assert_eq!(normalize_source("archideckt").unwrap(), "archidekt");
    assert_eq!(normalize_source("TappedOut").unwrap(), "tappedout");
    let err = normalize_source("deckbox").unwrap_err().to_string();
    assert!(err.contains("bad_source"), "{err}");
}

#[test]
fn public_only_notes_and_no_public_decks_errors() {
    for (source, needle) in [
        ("moxfield", "Only public decks are searchable in Moxfield"),
        ("mtggoldfish", "Only legal decks are searchable in MtgGoldfish"),
        ("archidekt", "Only public decks are searchable in Archidekt"),
        ("tappedout", "Only public decks are searchable in Tappedout"),
    ] {
        assert_eq!(public_only_note(source), Some(needle));
        assert!(fixture_decks(source, "thebear132").unwrap().is_empty());
    }
    assert_eq!(
        legacy_start_message("moxfield", "alice"),
        "Starting Moxfield | alice"
    );
    assert_eq!(
        legacy_start_message("mtggoldfish", "alice"),
        "Starting MtgGoldfish | alice"
    );
    assert_eq!(
        legacy_start_message("archidekt", "alice"),
        "Starting Archidekt | alice"
    );
    assert_eq!(
        legacy_start_message("tappedout", "alice"),
        "Starting Tappedout | alice"
    );

    let err = parse_deck_payload("moxfield", "{}", "u", "d", None)
        .unwrap_err()
        .to_string();
    assert!(err.contains("bad_payload"), "{err}");
    let err = parse_deck_payload("mtggoldfish", "<html></html>", "u", "d", None)
        .unwrap_err()
        .to_string();
    assert!(err.contains("bad_payload"), "{err}");
    let err = parse_deck_payload("archidekt", "{\"deckFormat\":99,\"cards\":[]}", "u", "d", None)
        .unwrap_err()
        .to_string();
    assert!(err.contains("unknown_format"), "{err}");
    let err = parse_deck_payload("tappedout", "<html></html>", "u", "d", None)
        .unwrap_err()
        .to_string();
    assert!(err.contains("bad_payload"), "{err}");
}

#[test]
fn moxfield_promo_plst_and_invalid_card_rules() {
    let raw = r#"{
      "format": "modern",
      "mainboard": {
        "A": {"quantity": 1, "card": {"name": "A", "set": "m21", "cn": "123p", "layout": "normal"}},
        "B": {"quantity": 1, "card": {"name": "B", "set": "plst", "cn": "M21-456", "layout": "normal"}},
        "C": {"quantity": 1, "card": {"name": "C", "set": "m21", "cn": "7", "layout": "normal"}}
      },
      "sideboard": {"D": {"quantity": 1, "card": {"name": "D", "set": "m20", "cn": "1", "layout": "normal"}}}
    }"#;
    let deck = parse_moxfield_deck(raw, "u", "fallback", None).unwrap();
    assert_eq!(deck.name, "fallback");
    assert_eq!(deck.mainboard[0].set, "21");
    assert_eq!(deck.mainboard[0].set_nr, "123");
    assert_eq!(deck.mainboard[1].set, "M21");
    assert_eq!(deck.mainboard[1].set_nr, "456");
    assert_eq!(deck.mainboard[2].set, "M21");

    let bad_plst = r#"{"format":"modern","mainboard":{"A":{"quantity":1,"card":{"name":"A","set":"plst","cn":"M21","layout":"normal"}}}}"#;
    let err = parse_moxfield_deck(bad_plst, "u", "d", None)
        .unwrap_err()
        .to_string();
    assert!(err.contains("bad_card"), "{err}");

    let no_qty = r#"{"format":"modern","mainboard":{"A":{"card":{"name":"A","set":"m21","cn":"1"}}}}"#;
    let err = parse_moxfield_deck(no_qty, "u", "d", None)
        .unwrap_err()
        .to_string();
    assert!(err.contains("bad_payload"), "{err}");

    let empty = r#"{"format":"modern","mainboard":{}}"#;
    let err = parse_moxfield_deck(empty, "u", "d", None)
        .unwrap_err()
        .to_string();
    assert!(err.contains("bad_payload"), "{err}");

    let err = parse_moxfield_deck("[]", "u", "d", None)
        .unwrap_err()
        .to_string();
    assert!(err.contains("bad_payload"), "{err}");
}

#[test]
fn fixture_hashes_and_embedded_lookup() {
    let hashes = fixture_hashes();
    assert_eq!(hashes.len(), 9);
    let names: Vec<&str> = hashes.iter().map(|(n, _, _)| n.as_str()).collect();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted);
    for (name, sha, bytes) in &hashes {
        assert_eq!(sha.len(), 64, "{name}");
        assert!(sha.chars().all(|c| c.is_ascii_hexdigit()), "{name}");
        assert!(*bytes > 0, "{name}");
    }
    let mox = embedded_fixture("fixtures/moxfield/user_decks.json").unwrap();
    assert!(mox.contains("Arcades Aggro"));
    assert!(embedded_fixture("fixtures/does-not-exist").is_none());
    assert_eq!(FIXTURE_USERNAME, "fixture_mage");
}

#[test]
fn wrapper_templates_reference_binary() {
    let (desktop, bat) = wrapper_templates("/usr/local/bin/port-p46-mtg-to-xmage");
    assert!(desktop.starts_with("[Desktop Entry]\n"));
    assert!(desktop.contains("Name=Download decks\n"));
    assert!(desktop.contains("Exec=/usr/local/bin/port-p46-mtg-to-xmage\n"));
    assert!(desktop.contains("Type=Application\n"));
    assert!(desktop.contains("Terminal=true\n"));
    assert_eq!(bat, "/usr/local/bin/port-p46-mtg-to-xmage\ntimeout 10\n");
}

#[test]
fn import_and_state_export_import_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let conn = port_core::open_db(dir.path(), &[("0001_init", MIGRATION_SQL)]).unwrap();
    let seeded = seed_fixture_decks(&conn, dir.path()).unwrap();
    assert_eq!(seeded, 5);
    assert_eq!(seed_fixture_decks(&conn, dir.path()).unwrap(), 0);
    let prov = fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap();
    assert_eq!(prov.lines().count(), 9);
    let decks = load_decks(&conn, None, None).unwrap();
    assert_eq!(decks.len(), 5);
    assert_eq!(load_decks(&conn, Some("moxfield"), Some(FIXTURE_USERNAME)).unwrap().len(), 2);

    let imported = import_deck_payload(
        &conn,
        dir.path(),
        "moxfield",
        "custom_user",
        "custom-1",
        FIXTURE_MOXFIELD_1,
        Some("Imported Deck"),
        "file:tests/arcades.json",
    )
    .unwrap();
    assert_eq!(imported.deck.name, "Imported Deck");
    assert_eq!(imported.deck.username, "custom_user");
    assert_eq!(imported.summary["imported"], true);
    assert_eq!(imported.summary["cards"], 8);
    assert_eq!(load_decks(&conn, None, None).unwrap().len(), 6);
    assert_eq!(
        load_decks(&conn, Some("moxfield"), Some("custom_user"))
            .unwrap()[0]
            .dck_content,
        imported.dck_content
    );

    let mut cfg = db_config(&conn).unwrap();
    assert_eq!(cfg, LegacyConfig::default());
    cfg.folder = "/tmp/decks".into();
    cfg.archidekt = "fixture_mage".into();
    save_db_config(&conn, &cfg).unwrap();
    assert_eq!(db_config(&conn).unwrap(), cfg);
    set_config_key(&conn, "moxfield", "saved_user").unwrap();
    assert_eq!(db_config(&conn).unwrap().moxfield, "saved_user");
    let err = set_config_key(&conn, "bogus", "x").unwrap_err().to_string();
    assert!(err.contains("bad_config"), "{err}");

    let state = export_state(&conn).unwrap();
    assert_eq!(state["schema"], STATE_SCHEMA);
    assert_eq!(state["count"], 6);
    assert_eq!(state["config"]["folder"], "/tmp/decks");
    let text = serde_json::to_string_pretty(&state).unwrap();

    let dir2 = tempfile::tempdir().unwrap();
    let conn2 = port_core::open_db(dir2.path(), &[("0001_init", MIGRATION_SQL)]).unwrap();
    let summary = import_state_document(&conn2, dir2.path(), &text, "file:state.json").unwrap();
    assert_eq!(summary["imported"], true);
    assert_eq!(summary["deck_count"], 6);
    assert_eq!(load_decks(&conn2, None, None).unwrap().len(), 6);
    assert_eq!(db_config(&conn2).unwrap().folder, "/tmp/decks");
    assert_eq!(db_config(&conn2).unwrap().moxfield, "saved_user");

    let err = import_state_document(&conn2, dir2.path(), "{}", "file:bad.json")
        .unwrap_err()
        .to_string();
    assert!(err.contains("bad_payload"), "{err}");
    let err = import_state_document(
        &conn2,
        dir2.path(),
        "{\"schema\":\"other\",\"decks\":[]}",
        "file:bad.json",
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("bad_payload"), "{err}");
}

#[test]
fn legacy_saved_config_pairs_skip_blanks_in_source_order() {
    let empty = LegacyConfig::default();
    assert!(legacy_saved_pairs(&empty).is_empty());

    let mut cfg = LegacyConfig::default();
    cfg.tappedout = " tap_user ".into();
    cfg.moxfield = "mox_user".into();
    cfg.mtggoldfish = "   ".into();
    cfg.archidekt = "arch_user".into();
    assert_eq!(
        legacy_saved_pairs(&cfg),
        vec![
            ("moxfield", "mox_user".to_string()),
            ("archidekt", "arch_user".to_string()),
            ("tappedout", "tap_user".to_string()),
        ]
    );
}

#[test]
fn import_payload_validation_and_db_errors() {
    let dir = tempfile::tempdir().unwrap();
    let conn = port_core::open_db(dir.path(), &[("0001_init", MIGRATION_SQL)]).unwrap();
    let err = import_deck_payload(
        &conn,
        dir.path(),
        "moxfield",
        "",
        "d1",
        FIXTURE_MOXFIELD_1,
        None,
        "file:x",
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("bad_request"), "{err}");
    let err = import_deck_payload(
        &conn,
        dir.path(),
        "moxfield",
        "u",
        "",
        FIXTURE_MOXFIELD_1,
        None,
        "file:x",
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("bad_request"), "{err}");
    let err = import_deck_payload(
        &conn,
        dir.path(),
        "unknown",
        "u",
        "d1",
        FIXTURE_MOXFIELD_1,
        None,
        "file:x",
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("bad_source"), "{err}");

    // Archidekt/TappedOut parses also reject structurally invalid payloads.
    let err = parse_archidekt_deck("{\"deckFormat\":3}", "u", "d", None)
        .unwrap_err()
        .to_string();
    assert!(err.contains("bad_payload"), "{err}");
    let err = parse_tappedout_deck(
        "<a class=\"btn btn-success btn-xs\">Modern</a>",
        "u",
        "d",
        None,
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("bad_payload"), "{err}");
}
