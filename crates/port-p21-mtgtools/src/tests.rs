use super::*;
use crate::core::{
    card_color_identity_key, card_colors_key, create_proxy_sheets, decode_png_rgb,
    embedded_image, encode_png_rgb, filter_cards, group_cards, groups_to_json, image_extension,
    is_basic_land, materialize_images, parse_deck, parse_query_arg, parse_snapshot, query_arg_from_value,
    random_card, random_pack, random_sample, sort_cards, write_proxy_sheets, DeckParseOptions,
    ProxyOptions, Rng, SNAPSHOT_SCHEMA,
};
use std::os::unix::fs::PermissionsExt;

fn fixture_snapshot() -> Snapshot {
    parse_snapshot(FIXTURE_SNAPSHOT, None).unwrap()
}

fn fixture_cards() -> Vec<Card> {
    let mut cards = fixture_snapshot().cards;
    cards.sort_by(|a, b| a.id.cmp(&b.id));
    cards
}

fn temp_store() -> (tempfile::TempDir, Connection, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_path_buf();
    let conn = open_db(&dir, &[MIGRATION]).unwrap();
    (tmp, conn, dir)
}

fn q(raw: &str) -> QueryArg {
    parse_query_arg(raw).unwrap()
}

fn ids(cards: &[Card]) -> Vec<&str> {
    cards.iter().map(|c| c.id.as_str()).collect()
}

// ---------------------------------------------------------------------------
// Row 1: download/update/save card and set data (local snapshots only)
// ---------------------------------------------------------------------------

#[test]
fn p21_snapshot_update_and_store() {
    let snapshot = fixture_snapshot();
    assert_eq!(snapshot.schema, SNAPSHOT_SCHEMA);
    assert_eq!(snapshot.source, "scryfall");
    assert_eq!(snapshot.cards.len(), 35);
    assert_eq!(snapshot.sets.len(), 9);
    let bolt = snapshot.cards.iter().find(|c| c.id == "fix-001").unwrap();
    assert_eq!(bolt.name, "Lightning Bolt");
    assert_eq!(bolt.set, "m10");
    assert_eq!(bolt.rarity, "common");
    assert_eq!(bolt.cmc, Some(1.0));
    assert_eq!(bolt.colors, Some(vec!["R".to_string()]));
    let werebear = snapshot.cards.iter().find(|c| c.id == "fix-009").unwrap();
    assert_eq!(werebear.power.as_deref(), Some("1"));
    assert_eq!(werebear.power_num, Some(1.0));
    assert_eq!(werebear.toughness_num, Some(1.0));
    let akki = snapshot.cards.iter().find(|c| c.id == "fix-021").unwrap();
    assert_eq!(akki.layout, "flip");
    assert_eq!(akki.card_faces.as_ref().unwrap().len(), 2);
    assert_eq!(
        akki.card_faces.as_ref().unwrap()[0].name,
        "Akki Lavarunner"
    );
    assert_eq!(
        akki.card_faces.as_ref().unwrap()[0].power_num,
        Some(2.0)
    );
    assert!(akki
        .image_uris
        .as_ref()
        .unwrap()
        .get("png")
        .unwrap()
        .starts_with("fixture:"));

    // mtgio camelCase normalization.
    let mtgio = json!({
        "schema": SNAPSHOT_SCHEMA,
        "source": "mtgio",
        "sets": [{"code": "tst", "name": "Test Set", "setType": "expansion", "cardCount": 1, "releaseDate": "2020-01-02"}],
        "cards": [{
            "id": "t1", "name": "Test Card", "setCode": "tst", "collectorNumber": "7",
            "manaCost": "{1}{U}", "convertedManaCost": 2, "type": "Instant",
            "text": "Draw a card.", "colors": ["U"], "colorIdentity": ["U"], "rarity": "Common"
        }]
    })
    .to_string();
    let parsed = parse_snapshot(&mtgio, Some("mtgio")).unwrap();
    assert_eq!(parsed.cards.len(), 1);
    assert_eq!(parsed.sets.len(), 1);
    let tc = &parsed.cards[0];
    assert_eq!(tc.mana_cost.as_deref(), Some("{1}{U}"));
    assert_eq!(tc.cmc, Some(2.0));
    assert_eq!(tc.type_line, "Instant");
    assert_eq!(tc.oracle_text, "Draw a card.");
    assert_eq!(tc.rarity, "common");
    assert_eq!(tc.set_name, "Test Set");
    assert_eq!(tc.collector_number, "7");
    assert_eq!(tc.color_identity, Some(vec!["U".to_string()]));
    assert_eq!(tc.set, "tst");
    assert_eq!(parsed.sets[0].set_type, "expansion");
    assert_eq!(parsed.sets[0].card_count, 1);
    assert_eq!(parsed.sets[0].released_at, "2020-01-02");
    assert_eq!(parsed.source, "mtgio");

    // Invalid snapshots are rejected with explicit reasons.
    let bad_cases: Vec<(String, &str)> = vec![
        (
            json!({"schema": "wrong", "cards": [], "sets": []}).to_string(),
            "schema",
        ),
        (
            json!({"sets": [{"code": "a", "name": "A"}]}).to_string(),
            "cards",
        ),
        (
            json!({"cards": [{"id": "x", "name": "X", "set": "a"}], "sets": []}).to_string(),
            "sets",
        ),
        (
            json!({"cards": [], "sets": [{"code": "a", "name": "A"}]}).to_string(),
            "empty",
        ),
        (
            json!({"cards": [{"id": "x", "name": "X", "set": "a"}, {"id": "x", "name": "Y", "set": "a"}], "sets": [{"code": "a", "name": "A"}]}).to_string(),
            "duplicate card",
        ),
        (
            json!({"cards": [{"id": "x", "name": "X", "set": "a"}], "sets": [{"code": "a", "name": "A"}, {"code": "A", "name": "B"}]}).to_string(),
            "duplicate set",
        ),
        (
            json!({"cards": [{"id": "x", "name": "X", "set": "nope"}], "sets": [{"code": "a", "name": "A"}]}).to_string(),
            "unknown set",
        ),
        (
            json!({"cards": [{"id": "x", "set": "a"}], "sets": [{"code": "a", "name": "A"}]}).to_string(),
            "name",
        ),
    ];
    for (raw, needle) in bad_cases {
        let err = parse_snapshot(&raw, None).unwrap_err().to_string();
        assert!(
            err.to_lowercase().contains(needle),
            "expected `{needle}` in error, got `{err}` (raw {raw})"
        );
    }

    // Seed, persistence, hashes, permissions and provenance.
    let (_tmp, conn, dir) = temp_store();
    seed_if_empty(&conn, &dir).unwrap();
    let cards = load_cards(&conn).unwrap();
    let sets = load_sets(&conn).unwrap();
    assert_eq!(cards.len(), 35);
    assert_eq!(sets.len(), 9);
    assert_eq!(ids(&cards)[0], "fix-001");
    let fixture_sha = sha256_hex(FIXTURE_SNAPSHOT.as_bytes());
    let records = read_provenance(&dir);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["source"], "embedded:fixtures/scryfall-snapshot.json");
    assert_eq!(records[0]["sha256"], fixture_sha);
    assert_eq!(records[0]["bytes"], FIXTURE_SNAPSHOT.len() as u64);
    let prov_mode = fs::metadata(dir.join("provenance.jsonl"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(prov_mode & 0o777, 0o600);
    let db_mode = fs::metadata(dir.join("port.sqlite3"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(db_mode & 0o777, 0o600);
    // Seeding is idempotent when data already exists.
    seed_if_empty(&conn, &dir).unwrap();
    assert_eq!(read_provenance(&dir).len(), 1);
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM schema_migrations", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    // WAL + foreign keys are active.
    let journal: String = conn
        .pragma_query_value(None, "journal_mode", |r| r.get(0))
        .unwrap();
    assert_eq!(journal.to_lowercase(), "wal");
    let fk: i64 = conn
        .pragma_query_value(None, "foreign_keys", |r| r.get(0))
        .unwrap();
    assert_eq!(fk, 1);
    let stats = stats_value(&conn).unwrap();
    assert_eq!(stats["cards"], 35);
    assert_eq!(stats["sets"], 9);
    assert_eq!(stats["fixture_sha256"], fixture_sha);
    assert_eq!(stats["network"], "disabled");
    assert_eq!(stats["routes"], ROUTE_COUNT);

    // Set queries: loose/exact/invert/sort/group.
    let loose = parse_sets_args(&["block=eldraine".to_string()]).unwrap();
    let filtered = filter_sets(&sets, &loose, &[], false, Some("code")).unwrap();
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].code, "eld");
    let core_loose = parse_sets_args(&["set_type=core".to_string()]).unwrap();
    let filtered = filter_sets(&sets, &core_loose, &[], false, Some("card_count")).unwrap();
    assert_eq!(filtered.iter().map(|s| s.code.as_str()).collect::<Vec<_>>(), vec!["m10", "m21", "m19"]);
    let exact = parse_sets_args(&["set_type=core".to_string()]).unwrap();
    let filtered = filter_sets(&sets, &[], &exact, false, Some("code")).unwrap();
    assert_eq!(filtered.iter().map(|s| s.code.as_str()).collect::<Vec<_>>(), vec!["m10", "m19", "m21"]);
    let inverted = filter_sets(&sets, &[], &exact, true, Some("code")).unwrap();
    assert_eq!(inverted.len(), 6);
    assert!(parse_sets_args(&["bogus=x".to_string()]).is_err());
    let grouped = sets_value(&filtered, "name").unwrap();
    assert_eq!(grouped["groups"]["Core Set 2021"][0]["code"], "m21");
    assert!(sets_value(&sets, "bogus").is_err());
    assert!(filter_sets(&sets, &[], &[], false, Some("bogus")).is_err());

    // Update from a user snapshot replaces the catalog and hashes provenance.
    let user = json!({
        "schema": SNAPSHOT_SCHEMA,
        "source": "scryfall",
        "attribution": "user test snapshot",
        "sets": [{"code": "tst", "name": "User Test Set", "set_type": "expansion", "card_count": 1}],
        "cards": [{"id": "u-1", "name": "User Card", "set": "tst", "collector_number": "1", "rarity": "common", "cmc": 1}]
    })
    .to_string();
    let summary = import_snapshot_text(&conn, &dir, &user, "file:user.json", Some("scryfall")).unwrap();
    assert_eq!(summary["object"], "snapshot_import");
    assert_eq!(summary["cards"], 1);
    assert_eq!(summary["sets"], 1);
    assert_eq!(summary["sha256"], sha256_hex(user.as_bytes()));
    assert_eq!(summary["source_label"], "file:user.json");
    let after = load_cards(&conn).unwrap();
    assert_eq!(ids(&after), vec!["u-1"]);
    assert_eq!(after[0].name, "User Card");
    assert_eq!(load_sets(&conn).unwrap()[0].code, "tst");
    assert_eq!(load_sets(&conn).unwrap()[0].name, "User Test Set");
    let records = read_provenance(&dir);
    assert_eq!(records.len(), 2);
    assert!(records
        .iter()
        .any(|r| r["source"] == "file:user.json" && r["sha256"] == sha256_hex(user.as_bytes())));
    // Rejecting an invalid update leaves the stored catalog unchanged.
    assert!(import_snapshot_text(&conn, &dir, r#"{"schema":"bad"}"#, "file:bad.json", None).is_err());
    assert_eq!(load_cards(&conn).unwrap().len(), 1);
    assert_eq!(read_provenance(&dir).len(), 2);
}

// ---------------------------------------------------------------------------
// Row 2: card list iteration/filter/sort/group helpers
// ---------------------------------------------------------------------------

#[test]
fn p21_query_filter_sort_group() {
    let cards = fixture_cards();
    assert_eq!(cards.len(), 35);

    // Loose `where`: ANY argument matches, case-insensitive substring.
    let were = filter_cards(&cards, &[q("name=were")], false, false, false, None);
    assert_eq!(were.len(), 2);
    assert_eq!(ids(&were), vec!["fix-009", "fix-010"]);
    let upper = filter_cards(&cards, &[q("name=WEREBEAR")], false, false, false, None);
    assert_eq!(ids(&upper), vec!["fix-009", "fix-010"]);
    let union = filter_cards(&cards, &[q("name=Werebear"), q("set=ody")], false, false, false, None);
    assert_eq!(union.len(), 5);
    assert_eq!(
        ids(&union),
        vec!["fix-009", "fix-010", "fix-012", "fix-013", "fix-033"]
    );
    // Exact `where_exactly`: ALL arguments must match completely.
    let exact = filter_cards(
        &cards,
        &[q("name=Werebear"), q("set=ODY")],
        true,
        false,
        false,
        None,
    );
    assert_eq!(ids(&exact), vec!["fix-009"]);
    let exact_name = filter_cards(&cards, &[q("name=werebear")], true, false, false, None);
    assert_eq!(ids(&exact_name), vec!["fix-009", "fix-010"]);
    let ody = filter_cards(&cards, &[q("set=ODY")], true, false, false, None);
    assert_eq!(ody.len(), 4);

    // Invert and limit.
    let inverted = filter_cards(&cards, &[q("name=Werebear")], false, true, false, None);
    assert_eq!(inverted.len(), 33);
    assert!(!ids(&inverted).contains(&"fix-009"));
    let exact_inverted = filter_cards(&cards, &[q("name=Werebear")], true, true, false, None);
    assert_eq!(exact_inverted.len(), 33);
    let limited = filter_cards(&cards, &[q("name=Werebear")], false, false, false, Some(1));
    assert_eq!(ids(&limited), vec!["fix-009"]);

    // Numeric attributes: loose means value >= attr, exact means equal.
    let cmc_zero = filter_cards(&cards, &[q("cmc=0")], false, false, false, None);
    assert_eq!(cmc_zero.len(), 6);
    assert!(cmc_zero.iter().all(|c| c.cmc == Some(0.0)));
    let cmc_one_loose = filter_cards(&cards, &[q("cmc=1")], false, false, false, None);
    assert!(cmc_one_loose.iter().all(|c| c.cmc.unwrap_or(0.0) <= 1.0));
    assert_eq!(cmc_one_loose.len(), 6 + 9);
    let cmc_one_exact = filter_cards(&cards, &[q("cmc=1")], true, false, false, None);
    assert_eq!(cmc_one_exact.len(), 9);
    let power_one = filter_cards(&cards, &[q("power_num=1")], false, false, false, None);
    assert_eq!(power_one.len(), 5);
    let power_one_exact = filter_cards(&cards, &[q("power_num=1")], true, false, false, None);
    assert_eq!(power_one_exact.len(), 4);
    assert_eq!(
        ids(&power_one_exact),
        vec!["fix-008", "fix-009", "fix-010", "fix-013"]
    );

    // List attributes: loose intersection; exact set equality.
    let red = filter_cards(&cards, &[q("colors=R")], false, false, false, None);
    assert_eq!(red.len(), 6);
    let red_exact = filter_cards(&cards, &[q("colors=R")], true, false, false, None);
    assert_eq!(red_exact.len(), 6);
    let white = filter_cards(&cards, &[q("colors=W")], false, false, false, None);
    assert_eq!(ids(&white), vec!["fix-018", "fix-029", "fix-031"]);
    let gi_g = filter_cards(&cards, &[q("color_identity=G")], true, false, false, None);
    assert_eq!(gi_g.len(), 10);
    let gi_guw = filter_cards(&cards, &[q("color_identity=GUW")], true, false, false, None);
    assert_eq!(ids(&gi_guw), vec!["fix-029"]);
    let colorless = filter_cards(&cards, &[q("colors=")], true, false, false, None);
    assert_eq!(colorless.len(), 8);

    // Card faces: default first face only; search_all_faces searches every face.
    let accursed_first = filter_cards(&cards, &[q("name=Accursed Witch")], true, false, false, None);
    assert_eq!(ids(&accursed_first), vec!["fix-022"]);
    let back_face = filter_cards(&cards, &[q("name=Infectious Curse")], true, false, false, None);
    assert!(back_face.is_empty());
    let back_face_all = filter_cards(&cards, &[q("name=Infectious Curse")], true, false, true, None);
    assert_eq!(ids(&back_face_all), vec!["fix-022"]);
    let enchant_default = filter_cards(&cards, &[q("type_line=Enchantment — Aura Curse")], true, false, false, None);
    assert!(enchant_default.is_empty());
    let enchant_all = filter_cards(&cards, &[q("type_line=Enchantment — Aura Curse")], true, false, true, None);
    assert_eq!(ids(&enchant_all), vec!["fix-022"]);
    let tok_default = filter_cards(&cards, &[q("name=Tok-Tok, Volcano Born")], true, false, false, None);
    assert!(tok_default.is_empty());
    let tok_all = filter_cards(&cards, &[q("name=Tok-Tok, Volcano Born")], true, false, true, None);
    assert_eq!(ids(&tok_all), vec!["fix-021"]);
    let akki_all = filter_cards(
        &cards,
        &[q("power=2"), q("toughness=2")],
        false,
        false,
        true,
        None,
    );
    assert!(ids(&akki_all).contains(&"fix-021"));
    // No-arg semantics: loose any() is empty, exact all() is everything.
    assert!(filter_cards(&cards, &[], false, false, false, None).is_empty());
    assert_eq!(filter_cards(&cards, &[], true, false, false, None).len(), 35);

    // Query parsing: aliases, numbers, list syntax, errors.
    assert_eq!(q("type=enchantment").key, "type_line");
    assert_eq!(q("set_code=ema").key, "set");
    assert_eq!(q("cmc=2").val, core::QueryVal::Num(2.0));
    assert_eq!(
        q("colors=WU").val,
        core::QueryVal::List(vec!["W".into(), "U".into()])
    );
    assert_eq!(
        q("colors=W,U").val,
        core::QueryVal::List(vec!["W".into(), "U".into()])
    );
    assert_eq!(
        q("colors=[W,U]").val,
        core::QueryVal::List(vec!["W".into(), "U".into()])
    );
    assert!(parse_query_arg("noequals").is_err());
    assert!(parse_query_arg("cmc=abc").is_err());
    assert!(query_arg_from_value("cmc", &json!("nope")).is_err());
    assert_eq!(
        query_arg_from_value("colors", &json!(["G", "U"])).unwrap().val,
        core::QueryVal::List(vec!["G".into(), "U".into()])
    );

    // Sorting.
    let by_name = sort_cards(&cards, "name").unwrap();
    assert_eq!(by_name[0].name, "Accursed Witch // Infectious Curse");
    assert_eq!(by_name[1].name, "Act of Treason");
    assert_eq!(by_name[2].name, "Akki Lavarunner // Tok-Tok, Volcano Born");
    let by_cmc = sort_cards(&cards, "cmc").unwrap();
    assert_eq!(by_cmc[0].cmc, Some(0.0));
    assert_eq!(by_cmc.last().unwrap().cmc, Some(5.0));
    let by_set = sort_cards(&cards, "set").unwrap();
    assert_eq!(by_set[0].set, "c21");
    assert_eq!(by_set.last().unwrap().set, "soi");
    assert!(sort_cards(&cards, "nope").is_err());
    assert!(sort_cards(&[], "name").unwrap().is_empty());

    // Grouping: cmc, simple type, type priority, colors, identity, id, rarity.
    let subset: Vec<Card> = ["fix-023", "fix-009", "fix-033", "fix-032", "fix-029", "fix-031"]
        .iter()
        .map(|id| cards.iter().find(|c| c.id == *id).unwrap().clone())
        .collect();
    let by_cmc_groups = group_cards(&subset, "cmc").unwrap();
    assert_eq!(
        by_cmc_groups.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
        vec!["0.0", "1.0", "2.0", "3.0", "4.0", "5.0"]
    );
    let by_type = group_cards(&subset, "type").unwrap();
    assert_eq!(
        by_type.iter().map(|(k, v)| (k.as_str(), v.len())).collect::<Vec<_>>(),
        vec![
            ("creatures", 2),
            ("lands", 1),
            ("sorceries", 3)
        ]
    );
    let simple = group_cards(&subset, "simple_type").unwrap();
    assert_eq!(
        simple.iter().map(|(k, v)| (k.as_str(), v.len())).collect::<Vec<_>>(),
        vec![("creatures", 2), ("lands", 1), ("noncreatures", 3)]
    );
    let color_subset: Vec<Card> = ["fix-023", "fix-009", "fix-001", "fix-029", "fix-004"]
        .iter()
        .map(|id| cards.iter().find(|c| c.id == *id).unwrap().clone())
        .collect();
    assert_eq!(card_colors_key(&color_subset[3]), "GUW");
    assert_eq!(card_color_identity_key(&color_subset[3]), "GUW");
    assert_eq!(card_colors_key(&color_subset[0]), "");
    let by_color = group_cards(&color_subset, "color").unwrap();
    assert_eq!(
        by_color.iter().map(|(k, v)| (k.as_str(), ids(v))).collect::<Vec<_>>(),
        vec![
            ("", vec!["fix-023", "fix-004"]),
            ("G", vec!["fix-009"]),
            ("GUW", vec!["fix-029"]),
            ("R", vec!["fix-001"])
        ]
    );
    let by_identity = group_cards(&color_subset, "color_identity").unwrap();
    assert_eq!(
        by_identity.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
        vec!["", "G", "GUW", "R"]
    );
    let dupe: Vec<Card> = vec![
        cards.iter().find(|c| c.id == "fix-009").unwrap().clone(),
        cards.iter().find(|c| c.id == "fix-009").unwrap().clone(),
        cards.iter().find(|c| c.id == "fix-023").unwrap().clone(),
    ];
    let by_id = group_cards(&dupe, "id").unwrap();
    assert_eq!(
        by_id.iter().map(|(k, v)| (k.as_str(), v.len())).collect::<Vec<_>>(),
        vec![("fix-009", 2), ("fix-023", 1)]
    );
    let by_rarity = group_cards(&cards, "rarity").unwrap();
    assert_eq!(
        by_rarity.iter().map(|(k, v)| (k.as_str(), v.len())).collect::<Vec<_>>(),
        vec![("common", 21), ("mythic", 3), ("rare", 6), ("uncommon", 5)]
    );
    let as_json = groups_to_json(&by_rarity);
    assert_eq!(as_json["common"].as_array().unwrap().len(), 21);
    assert!(group_cards(&cards, "nope").is_err());
    assert!(validate_group("color").is_ok());
    assert!(validate_group("nope").is_err());
    assert!(validate_sort("power_num").is_ok());
    assert!(validate_sort("nope").is_err());
    assert!(is_basic_land(cards.iter().find(|c| c.id == "fix-023").unwrap()));
    assert!(!is_basic_land(cards.iter().find(|c| c.id == "fix-004").unwrap()));
}

// ---------------------------------------------------------------------------
// Row 3: save own card lists and decks in the local DB
// ---------------------------------------------------------------------------

#[test]
fn p21_saved_lists_and_decks() {
    let (_tmp, conn, dir) = temp_store();
    seed_if_empty(&conn, &dir).unwrap();
    let cards = load_cards(&conn).unwrap();
    let parsed = parse_deck(
        FIXTURE_DECK,
        &cards,
        &DeckParseOptions {
            only_playable: true,
            seed: None,
        },
    );
    assert_eq!(parsed.cards.len(), 14);
    assert_eq!(parsed.sideboard.len(), 3);

    let saved_list = save_saved(&conn, &dir, "list", "Favs", &parsed.cards[..4], &[], "test").unwrap();
    assert_eq!(saved_list["object"], "saved");
    assert_eq!(saved_list["id"], 1);
    assert_eq!(saved_list["name"], "Favs");
    assert_eq!(saved_list["card_count"], 4);
    assert_eq!(saved_list["unique_cards"], 1);
    assert_eq!(saved_list["replaced"], false);
    let hash1 = saved_list["sha256"].as_str().unwrap().to_string();
    let records = read_provenance(&dir);
    assert!(records
        .iter()
        .any(|r| r["source"] == "saved:list:Favs" && r["sha256"] == hash1));

    // Saving the same kind+name replaces the existing record in place.
    let replaced = save_saved(&conn, &dir, "list", "Favs", &parsed.cards[..2], &[], "test").unwrap();
    assert_eq!(replaced["id"], 1);
    assert_eq!(replaced["replaced"], true);
    assert_eq!(replaced["card_count"], 2);

    let saved_deck = save_saved(
        &conn,
        &dir,
        "deck",
        "Sample Deck",
        &parsed.cards,
        &parsed.sideboard,
        "test",
    )
    .unwrap();
    assert_eq!(saved_deck["id"], 2);
    assert_eq!(saved_deck["card_count"], 14);
    assert_eq!(saved_deck["unique_cards"], 6);
    assert_eq!(saved_deck["sideboard_count"], 3);

    let decks = list_saved(&conn, "deck").unwrap();
    assert_eq!(decks["object"], "decks");
    assert_eq!(decks["total"], 1);
    assert_eq!(decks["items"][0]["name"], "Sample Deck");
    assert_eq!(decks["items"][0]["card_count"], 14);
    let lists = list_saved(&conn, "list").unwrap();
    assert_eq!(lists["object"], "lists");
    assert_eq!(lists["total"], 1);
    assert_eq!(lists["items"][0]["card_count"], 2);

    let full = load_saved_full(&conn, "deck", "Sample Deck").unwrap();
    assert_eq!(full["id"], 2);
    assert_eq!(full["cards"].as_array().unwrap().len(), 14);
    assert_eq!(full["sideboard"].as_array().unwrap().len(), 3);
    assert_eq!(full["cards"][0]["id"], "fix-001");
    assert_eq!(full["sideboard"][0]["id"], "fix-014");
    assert!(full.get("_cards_json").is_none());
    let by_id = load_saved_full(&conn, "deck", "2").unwrap();
    assert_eq!(by_id["name"], "Sample Deck");

    let (kind, main_cards, side_cards) = load_saved_cards(&conn, "Sample Deck").unwrap();
    assert_eq!(kind, "deck");
    assert_eq!(main_cards.len(), 14);
    assert_eq!(side_cards.len(), 3);
    let (kind2, list_cards, _) = load_saved_cards(&conn, "1").unwrap();
    assert_eq!(kind2, "list");
    assert_eq!(list_cards.len(), 2);
    assert!(load_saved_full(&conn, "deck", "missing").is_err());
    assert!(save_saved(&conn, &dir, "bogus", "X", &[], &[], "test").is_err());
    assert!(save_saved(&conn, &dir, "deck", "  ", &[], &[], "test").is_err());

    // HTTP body helpers support text, card id arrays and sideboard ids.
    let http_saved = saved_create_with_conn(
        &conn,
        &dir,
        "deck",
        &json!({"name": "HTTP Deck", "text": FIXTURE_DECK}),
    )
    .unwrap();
    assert_eq!(http_saved["name"], "HTTP Deck");
    assert_eq!(http_saved["card_count"], 14);
    assert_eq!(http_saved["sideboard_count"], 3);
    let http_ids = saved_create_with_conn(
        &conn,
        &dir,
        "list",
        &json!({"name": "ID List", "cards": ["fix-001", "fix-001", "fix-003"], "sideboard": ["fix-004"]}),
    )
    .unwrap();
    assert_eq!(http_ids["card_count"], 3);
    assert_eq!(http_ids["unique_cards"], 2);
    assert_eq!(http_ids["sideboard_count"], 1);
    let mut bad_name = json!({"text": FIXTURE_DECK});
    assert!(saved_create_with_conn(&conn, &dir, "deck", &bad_name).is_err());
    bad_name["name"] = json!("No Content");
    let named = saved_create_with_conn(&conn, &dir, "deck", &bad_name).unwrap();
    assert_eq!(named["name"], "No Content");
    assert_eq!(named["card_count"], 14);
    assert!(saved_create_with_conn(
        &conn,
        &dir,
        "deck",
        &json!({"name": "Bad ID", "cards": ["nope"]})
    )
    .is_err());

    // Export/import round-trip restores catalog + saved lists/decks.
    let export_path = dir.join("backup.json");
    let export_summary = export_file(&conn, &export_path).unwrap();
    assert_eq!(export_summary["object"], "export");
    assert_eq!(export_summary["cards"], 35);
    assert_eq!(export_summary["sets"], 9);
    assert_eq!(export_summary["saved_lists"], 5);
    assert!(export_path.exists());
    let backup_text = fs::read_to_string(&export_path).unwrap();
    let backup_json: Value = serde_json::from_str(&backup_text).unwrap();
    assert_eq!(backup_json["schema"], SNAPSHOT_SCHEMA);
    assert_eq!(backup_json["saved_lists"][0]["kind"], "deck");

    let (_tmp2, conn2, dir2) = temp_store();
    let imported = import_backup_text(&conn2, &dir2, &backup_text, "file:backup.json").unwrap();
    assert_eq!(imported["cards"], 35);
    assert_eq!(imported["sets"], 9);
    assert_eq!(imported["saved_lists_restored"], 5);
    assert_eq!(list_saved(&conn2, "deck").unwrap()["total"], 3);
    assert_eq!(list_saved(&conn2, "list").unwrap()["total"], 2);
    let restored = load_saved_full(&conn2, "deck", "Sample Deck").unwrap();
    assert_eq!(restored["card_count"], 14);
    assert_eq!(restored["sideboard_count"], 3);
    assert_eq!(restored["cards"][3]["id"], "fix-001");
    assert!(read_provenance(&dir2)
        .iter()
        .any(|r| r["source"] == "file:backup.json"));
    assert!(read_provenance(&dir2)
        .iter()
        .any(|r| r["source"] == "saved:deck:Sample Deck"));

    // Delete by id and name.
    let deleted = delete_saved(&conn, "list", "ID List").unwrap();
    assert_eq!(deleted["object"], "saved_deleted");
    assert_eq!(deleted["name"], "ID List");
    assert!(delete_saved(&conn, "list", "ID List").is_err());
    let deleted_by_id = delete_saved(&conn, "deck", "2").unwrap();
    assert_eq!(deleted_by_id["name"], "Sample Deck");
    assert_eq!(list_saved(&conn, "deck").unwrap()["total"], 2);

    // Persistence across reopening the same data dir.
    drop(conn);
    let conn3 = open_db(&dir, &[MIGRATION]).unwrap();
    seed_if_empty(&conn3, &dir).unwrap();
    assert_eq!(list_saved(&conn3, "list").unwrap()["total"], 1);
    assert_eq!(load_saved_full(&conn3, "list", "Favs").unwrap()["card_count"], 2);
}

// ---------------------------------------------------------------------------
// Row 4: read/write card lists and decks from files
// ---------------------------------------------------------------------------

#[test]
fn p21_deck_file_parse_render() {
    let cards = fixture_cards();
    let parsed = parse_deck(
        FIXTURE_DECK,
        &cards,
        &DeckParseOptions {
            only_playable: true,
            seed: None,
        },
    );
    assert_eq!(parsed.cards.len(), 14);
    assert_eq!(parsed.sideboard.len(), 3);
    assert_eq!(parsed.lines_parsed, 8);
    assert_eq!(parsed.lines_skipped, 0);
    assert!(parsed.warnings.is_empty());
    assert_eq!(ids(&parsed.cards).iter().filter(|id| **id == "fix-023").count(), 2);
    assert_eq!(
        ids(&parsed.sideboard),
        vec!["fix-014", "fix-014", "fix-023"]
    );
    assert_eq!(parsed.cards.iter().filter(|c| c.id == "fix-001").count(), 4);

    // Bracket placement, parentheses, collector numbers, unknown set fallback.
    let cases = "\
// comment
1 [ema] Rancor
2 Rancor (ema 181)
1 Rancor (ema 999)
1 Rancor [zzz]
SB: 3 Opt [eld]
3 Fake Card
1
";
    let parsed = parse_deck(
        cases,
        &cards,
        &DeckParseOptions {
            only_playable: true,
            seed: Some(0),
        },
    );
    // Rancor [ema], 2 Rancor (ema 181), and 1 Rancor [zzz] fallback by name.
    assert_eq!(parsed.cards.len(), 4);
    assert!(parsed.cards.iter().all(|c| c.id == "fix-011"));
    assert_eq!(parsed.sideboard.len(), 3);
    assert!(parsed.sideboard.iter().all(|c| c.id == "fix-003"));
    assert_eq!(parsed.lines_skipped, 3); // wrong collector, fake card, missing name
    assert!(parsed.warnings.iter().any(|w| w.contains("ema 999")));
    assert!(parsed.warnings.iter().any(|w| w.contains("Fake Card")));
    assert!(parsed.warnings.iter().any(|w| w.contains("unknown") || w.contains("matching") || w.contains("set code")));

    // Unknown set code in a line warns and falls back to name matching.
    let unknown_set = parse_deck(
        "1 Werebear (zzz)\n",
        &cards,
        &DeckParseOptions {
            only_playable: true,
            seed: Some(7),
        },
    );
    assert_eq!(unknown_set.cards.len(), 1);
    assert!(matches!(unknown_set.cards[0].id.as_str(), "fix-009" | "fix-010"));
    assert!(unknown_set
        .warnings
        .iter()
        .any(|w| w.contains("set code")));

    // only_playable filters token/art-series layouts.
    let mut token_card = cards.iter().find(|c| c.id == "fix-001").unwrap().clone();
    token_card.id = "fix-token".into();
    token_card.name = "Goblin Token".into();
    token_card.layout = "token".into();
    let mut cards_with_token = cards.clone();
    cards_with_token.push(token_card);
    let playable = parse_deck(
        "2 Goblin Token\n",
        &cards_with_token,
        &DeckParseOptions {
            only_playable: true,
            seed: Some(1),
        },
    );
    assert!(playable.cards.is_empty());
    assert_eq!(playable.lines_skipped, 1);
    let unplayable = parse_deck(
        "2 Goblin Token\n",
        &cards_with_token,
        &DeckParseOptions {
            only_playable: false,
            seed: Some(1),
        },
    );
    assert_eq!(unplayable.cards.len(), 2);
    assert_eq!(unplayable.cards[0].id, "fix-token");

    // Render exact `none` output with and without set codes.
    let none_str = deck_str(&parsed_main(&cards), &parsed_side(&cards), "none", true).unwrap();
    let expected_none = "4 Lightning Bolt [m10]\n4 Shock [m21]\n2 Opt [eld]\n1 Sol Ring [c21]\n1 Werebear [ody]\n2 Forest [m21]\n\nSB: 2 Counterspell [ema]\nSB: 1 Forest [m21]\n\n";
    assert_eq!(none_str, expected_none);
    let none_no_set = deck_str(&parsed_main(&cards), &parsed_side(&cards), "none", false).unwrap();
    assert!(none_no_set.contains("4 Lightning Bolt\n"));
    assert!(none_no_set.contains("SB: 2 Counterspell\n"));
    assert!(!none_no_set.contains("[m10]"));

    let type_str = deck_str(&parsed_main(&cards), &parsed_side(&cards), "type", true).unwrap();
    let expected_type = "// Creatures (1)\n1 Werebear [ody]\n\n// Lands (2)\n2 Forest [m21]\n\n// Artifacts (1)\n1 Sol Ring [c21]\n\n// Instants (10)\n4 Lightning Bolt [m10]\n4 Shock [m21]\n2 Opt [eld]\n\n// Sideboard (3)\nSB: 2 Counterspell [ema]\nSB: 1 Forest [m21]\n\n";
    assert_eq!(type_str, expected_type);

    let cmc_str = deck_str(&parsed_main(&cards), &parsed_side(&cards), "cmc", true).unwrap();
    assert!(cmc_str.starts_with("// 0 (2)\n2 Forest [m21]\n\n// 1 (11)\n"));
    assert!(cmc_str.contains("// 2 (1)\n1 Werebear [ody]\n"));

    let color_str = deck_str(&parsed_main(&cards), &parsed_side(&cards), "color", true).unwrap();
    assert!(color_str.starts_with("// Colorless (3)\n1 Sol Ring [c21]\n2 Forest [m21]\n\n// Red (8)\n"));
    assert!(color_str.contains("// Blue (2)\n2 Opt [eld]\n\n// Green (1)\n1 Werebear [ody]\n\n// Sideboard (3)\n"));

    // Round-trip render -> parse keeps counts and card ids.
    let round = parse_deck(
        &type_str,
        &cards,
        &DeckParseOptions {
            only_playable: true,
            seed: None,
        },
    );
    assert_eq!(round.cards.len(), 14);
    assert_eq!(round.sideboard.len(), 3);
    assert_eq!(round.lines_skipped, 0);
    let main_before = parsed_main(&cards);
    let mut before = ids(&main_before);
    let mut after = ids(&round.cards);
    before.sort();
    after.sort();
    assert_eq!(before, after);
    let round_none = parse_deck(&none_str, &cards, &DeckParseOptions::default());
    assert_eq!(round_none.cards.len(), 14);
    assert_eq!(round_none.sideboard.len(), 3);

    assert!(deck_str(&parsed_main(&cards), &parsed_side(&cards), "bogus", true).is_err());
    // File reading helper used by --file verbs.
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("deck.txt");
    fs::write(&path, FIXTURE_DECK).unwrap();
    let read_back = read_text_source(Some(&path), None).unwrap();
    assert_eq!(read_back, FIXTURE_DECK);
    assert_eq!(read_text_source(None, Some("4 Opt")).unwrap(), "4 Opt");
    assert!(read_text_source(None, None).is_err());
}

fn parsed_main(cards: &[Card]) -> Vec<Card> {
    parse_deck(FIXTURE_DECK, cards, &DeckParseOptions::default()).cards
}
fn parsed_side(cards: &[Card]) -> Vec<Card> {
    parse_deck(FIXTURE_DECK, cards, &DeckParseOptions::default()).sideboard
}

// ---------------------------------------------------------------------------
// Row 5: random samples / cards / booster packs
// ---------------------------------------------------------------------------

#[test]
fn p21_random_sample_card_pack() {
    let cards = fixture_cards();
    let mut rng1 = Rng::new(42);
    let mut rng2 = Rng::new(42);
    assert_eq!(rng1.next_u64(), rng2.next_u64());
    let mut rng = Rng::new(42);
    let sample = random_sample(&cards, 3, false, &mut rng).unwrap();
    assert_eq!(sample.len(), 3);
    let unique: BTreeSet<&str> = sample.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(unique.len(), 3);
    let mut rng = Rng::new(42);
    let sample_again = random_sample(&cards, 3, false, &mut rng).unwrap();
    assert_eq!(ids(&sample), ids(&sample_again));
    let dup = random_sample(&cards, 100, true, &mut Rng::new(1)).unwrap();
    assert_eq!(dup.len(), 100);
    assert!(dup.iter().all(|c| cards.iter().any(|x| x.id == c.id)));
    // Sample larger than the list without duplicates falls back to choices.
    let fallback = random_sample(&cards, 40, false, &mut Rng::new(2)).unwrap();
    assert_eq!(fallback.len(), 40);
    assert!(random_sample(&cards, 0, false, &mut Rng::new(3)).unwrap().is_empty());
    assert!(random_sample(&[], 1, false, &mut Rng::new(4)).is_err());
    assert!(random_sample(&[], 0, false, &mut Rng::new(4)).unwrap().is_empty());

    let mut rng = Rng::new(9);
    let c1 = random_card(&cards, &mut rng).unwrap();
    let mut rng = Rng::new(9);
    let c2 = random_card(&cards, &mut rng).unwrap();
    assert_eq!(c1.id, c2.id);
    assert!(cards.iter().any(|c| c.id == c1.id));
    assert!(random_card(&[], &mut Rng::new(1)).is_err());

    // Default pack 11/3/1, mythic upgrade 1/8 of rare slots.
    let mut mythic_slots = 0usize;
    let mut rare_slots = 0usize;
    for seed in 0..80u64 {
        let pack = random_pack(&cards, 11, 3, 1, &mut Rng::new(seed)).unwrap();
        assert_eq!(pack.cards.len(), 15);
        assert_eq!(pack.commons.len(), 11);
        assert_eq!(pack.uncommons.len(), 3);
        assert_eq!(pack.rares.len(), 1);
        assert!(pack.commons.iter().all(|c| c.rarity == "common"));
        assert!(pack.uncommons.iter().all(|c| c.rarity == "uncommon"));
        let rare = &pack.rares[0];
        assert!(matches!(rare.rarity.as_str(), "rare" | "mythic"), "{}", rare.rarity);
        rare_slots += 1;
        if rare.rarity == "mythic" {
            mythic_slots += 1;
        }
    }
    assert!(mythic_slots > 0, "expected some mythic upgrades");
    assert!(mythic_slots < rare_slots, "expected most rare slots to stay rare");

    // Custom counts and shape value.
    let pack = random_pack(&cards, 2, 1, 2, &mut Rng::new(5)).unwrap();
    assert_eq!(pack.cards.len(), 5);
    let value = pack_value(&pack, 5, 2, 1, 2);
    assert_eq!(value["object"], "random_pack");
    assert_eq!(value["counts"]["total"], 5);
    assert_eq!(value["cards"].as_array().unwrap().len(), 5);
    assert_eq!(value["rares"].as_array().unwrap().len(), 2);

    // Lists with no mythics keep rare slots rare; no rares is an error.
    let no_mythic: Vec<Card> = cards.iter().filter(|c| c.rarity != "mythic").cloned().collect();
    for seed in 0..20u64 {
        let pack = random_pack(&no_mythic, 1, 1, 1, &mut Rng::new(seed)).unwrap();
        assert_eq!(pack.rares.len(), 1);
        assert_eq!(pack.rares[0].rarity, "rare");
    }
    let no_rare: Vec<Card> = cards
        .iter()
        .filter(|c| !matches!(c.rarity.as_str(), "rare" | "mythic"))
        .cloned()
        .collect();
    assert!(random_pack(&no_rare, 1, 1, 1, &mut Rng::new(1)).is_err());
    // Insufficient commons falls back to duplicate choices, like upstream.
    let few_commons: Vec<Card> = cards.iter().filter(|c| c.rarity == "common").take(2).cloned().collect();
    let pack = random_pack(&few_commons, 5, 0, 0, &mut Rng::new(1)).unwrap();
    assert_eq!(pack.commons.len(), 5);
}

// ---------------------------------------------------------------------------
// Row 6: local image materialization
// ---------------------------------------------------------------------------

#[test]
fn p21_images_download() {
    let cards = fixture_cards();
    let subset: Vec<Card> = ["fix-001", "fix-021", "fix-023"]
        .iter()
        .map(|id| cards.iter().find(|c| c.id == *id).unwrap().clone())
        .collect();
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("images");
    let value = materialize_images(&subset, "normal", &out, true, None).unwrap();
    assert_eq!(value["object"], "image_download");
    assert_eq!(value["image_type"], "normal");
    assert_eq!(value["file_count"], 3);
    assert_eq!(value["missing"].as_array().unwrap().len(), 0);
    let files = value["files"].as_array().unwrap();
    let expected_bytes = embedded_image("normal.jpg").unwrap();
    let expected_sha = sha256_hex(expected_bytes);
    assert_eq!(files[0]["file"], "Lightning Bolt.jpg");
    assert_eq!(files[1]["file"], "Akki Lavarunner Tok-Tok, Volcano Born.jpg");
    assert_eq!(files[2]["file"], "Forest.jpg");
    for file in files {
        assert_eq!(file["bytes"], expected_bytes.len());
        assert_eq!(file["sha256"], expected_sha);
        let read = fs::read(out.join(file["file"].as_str().unwrap())).unwrap();
        assert_eq!(read, expected_bytes);
    }
    assert_eq!(image_extension("normal"), "jpg");
    assert_eq!(image_extension("png"), "png");
    assert_eq!(image_extension("weird"), "WEBP");

    // overwrite=false picks (1), (2) suffixes and keeps the original.
    let again = materialize_images(&subset, "normal", &out, false, None).unwrap();
    assert_eq!(again["file_count"], 3);
    assert_eq!(again["files"][0]["file"], "Lightning Bolt (1).jpg");
    assert!(out.join("Lightning Bolt.jpg").exists());
    assert!(out.join("Lightning Bolt (1).jpg").exists());
    let third = materialize_images(&subset[..1], "normal", &out, false, None).unwrap();
    assert_eq!(third["files"][0]["file"], "Lightning Bolt (2).jpg");
    // overwrite=true reuses the base name.
    let overwritten = materialize_images(&subset[..1], "normal", &out, true, None).unwrap();
    assert_eq!(overwritten["files"][0]["file"], "Lightning Bolt.jpg");

    // png type extension/bytes and duplicate cards processed once.
    let png_val = materialize_images(&[subset[0].clone(), subset[0].clone()], "png", &tmp.path().join("png"), true, None).unwrap();
    assert_eq!(png_val["file_count"], 1);
    let png_file = png_val["files"][0]["file"].as_str().unwrap();
    assert_eq!(png_file, "Lightning Bolt.png");
    assert_eq!(
        fs::read(tmp.path().join("png").join(png_file)).unwrap(),
        embedded_image("png.png").unwrap()
    );

    // Unknown image type is rejected; missing type records a missing card.
    let err = materialize_images(&subset, "huge", &out, true, None).unwrap_err().to_string();
    assert!(err.contains("unknown image type"));
    let mut only_normal = subset[0].clone();
    only_normal.image_uris.as_mut().unwrap().remove("small");
    let missing = materialize_images(&[only_normal], "small", &tmp.path().join("missing"), true, None).unwrap();
    assert_eq!(missing["file_count"], 0);
    assert_eq!(missing["missing"][0], "Lightning Bolt");

    // Multifaced cards without top-level image_uris use per-face images.
    let mut multi = cards.iter().find(|c| c.id == "fix-021").unwrap().clone();
    multi.image_uris = None;
    let mut face_uris = BTreeMap::new();
    face_uris.insert("normal".to_string(), "fixture:normal.jpg".to_string());
    for face in multi.card_faces.as_mut().unwrap() {
        face.image_uris = Some(face_uris.clone());
    }
    let face_val = materialize_images(&[multi], "normal", &tmp.path().join("faces"), true, None).unwrap();
    assert_eq!(face_val["file_count"], 2);
    assert_eq!(face_val["files"][0]["file"], "Akki Lavarunner.jpg");
    assert_eq!(face_val["files"][1]["file"], "Tok-Tok, Volcano Born.jpg");

    // Remote URLs are refused, never fetched.
    let mut remote = subset[0].clone();
    remote.image_uris.as_mut().unwrap().insert(
        "large".to_string(),
        "https://example.invalid/card.jpg".to_string(),
    );
    let err = materialize_images(&[remote], "large", &tmp.path().join("remote"), true, None)
        .unwrap_err()
        .to_string();
    assert!(err.contains("network_disabled"), "{err}");
    assert!(!tmp.path().join("remote").join("Lightning Bolt.jpg").exists());

    // A user-provided local image directory resolves relative paths.
    let src = tmp.path().join("src");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("my.png"), embedded_image("png.png").unwrap()).unwrap();
    let mut local = subset[0].clone();
    local.image_uris.as_mut().unwrap().insert("art_crop".to_string(), "my.png".to_string());
    let local_val = materialize_images(&[local], "art_crop", &tmp.path().join("local"), true, Some(&src)).unwrap();
    assert_eq!(local_val["file_count"], 1);
    assert_eq!(
        fs::read(tmp.path().join("local").join("Lightning Bolt.jpg")).unwrap(),
        embedded_image("png.png").unwrap()
    );
}

// ---------------------------------------------------------------------------
// Row 7: A4 proxy image sheets
// ---------------------------------------------------------------------------

#[test]
fn p21_proxy_sheets() {
    let cards = fixture_cards();
    let bolt = cards.iter().find(|c| c.id == "fix-001").unwrap().clone();
    let forest = cards.iter().find(|c| c.id == "fix-023").unwrap().clone();
    let opts = ProxyOptions {
        scaling_factor: 0.05,
        margins: (8, 10),
        cut_space: true,
        quality: 75,
        image_format: "png".into(),
        file_names: "sheet".into(),
        source_dir: None,
    };
    let pages = create_proxy_sheets(&[bolt.clone()], &[forest.clone()], &opts).unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].0, "sheet1.png");
    let (pw, ph, rgb) = decode_png_rgb(&pages[0].1).unwrap();
    assert_eq!((pw, ph), (2480, 3508));
    let (fw, fh, frgb) = decode_png_rgb(embedded_image("png.png").unwrap()).unwrap();
    assert_eq!((fw, fh), (32, 48));
    let expected = &frgb[0..3];
    assert_eq!(rgb[(10 * 2480 + 8) * 3..(10 * 2480 + 8) * 3 + 3], *expected);
    let card_w = (745.0f64 * 0.05).floor() as usize;
    assert_eq!(card_w, 37);
    // Sideboard card is placed in the next slot.
    let x2 = 8 + card_w + 1;
    assert_eq!(rgb[(10 * 2480 + x2) * 3..(10 * 2480 + x2) * 3 + 3], *expected);
    // Untouched corner stays white.
    let corner = (3490 * 2480 + 2470) * 3;
    assert_eq!(&rgb[corner..corner + 3], &[255, 255, 255]);

    // 10 cards -> 2 pages (9 per page), numbered from 1.
    let ten: Vec<Card> = (0..10).map(|_| bolt.clone()).collect();
    let two_opts = ProxyOptions {
        file_names: "proxies".into(),
        ..opts.clone()
    };
    let pages = create_proxy_sheets(&ten, &[], &two_opts).unwrap();
    assert_eq!(pages.len(), 2);
    assert_eq!(pages[0].0, "proxies1.png");
    assert_eq!(pages[1].0, "proxies2.png");
    let (_, _, page2) = decode_png_rgb(&pages[1].1).unwrap();
    assert_eq!(&page2[(10 * 2480 + 8) * 3..(10 * 2480 + 8) * 3 + 3], expected);
    // 9 cards is exactly one page.
    let nine: Vec<Card> = (0..9).map(|_| bolt.clone()).collect();
    assert_eq!(create_proxy_sheets(&nine, &[], &two_opts).unwrap().len(), 1);

    // Errors: empty list, unsupported jpeg, bad options.
    let err = create_proxy_sheets(&[], &[], &opts).unwrap_err().to_string();
    assert!(err.contains("empty"));
    let jpeg = ProxyOptions {
        image_format: "jpeg".into(),
        ..opts.clone()
    };
    assert!(create_proxy_sheets(&[bolt.clone()], &[], &jpeg)
        .unwrap_err()
        .to_string()
        .contains("unsupported_format"));
    for bad in [
        ProxyOptions { scaling_factor: 0.0, ..opts.clone() },
        ProxyOptions { scaling_factor: f64::NAN, ..opts.clone() },
        ProxyOptions { margins: (-1, 0), ..opts.clone() },
        ProxyOptions { quality: 0, ..opts.clone() },
        ProxyOptions { quality: 96, ..opts.clone() },
        ProxyOptions { file_names: "a/b".into(), ..opts.clone() },
        ProxyOptions { scaling_factor: 10.0, ..opts.clone() },
    ] {
        assert!(create_proxy_sheets(&[bolt.clone()], &[], &bad).is_err());
    }

    // write_proxy_sheets writes actual files.
    let tmp = tempfile::tempdir().unwrap();
    let written = write_proxy_sheets(&[bolt.clone()], &[], &opts, tmp.path()).unwrap();
    assert_eq!(written.len(), 1);
    assert_eq!(written[0].0, "sheet1.png");
    let bytes = fs::read(tmp.path().join("sheet1.png")).unwrap();
    assert_eq!(bytes.len(), written[0].1);
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    let (iw, ih, _) = decode_png_rgb(&bytes).unwrap();
    assert_eq!((iw, ih), (2480, 3508));
}

// ---------------------------------------------------------------------------
// Rows 8-13: CLI/HTTP contract, single-binary evidence, policy rows
// ---------------------------------------------------------------------------

#[test]
fn p21_cli_http_surface() {
    // CLI verbs, flags and rejection of malformed usage.
    let cli = Cli::try_parse_from([
        "port-p21-mtgtools",
        "--headless",
        "--data-dir",
        "/tmp/p21",
        "cards",
        "--where",
        "name=were",
        "--where",
        "oracle_text=damage",
        "--exactly",
        "set=ody",
        "--invert",
        "--all-faces",
        "--sort",
        "name",
        "--group",
        "color",
        "--limit",
        "5",
        "--format",
        "text",
    ])
    .unwrap();
    assert_eq!(cli.data_dir.as_deref(), Some(std::path::Path::new("/tmp/p21")));
    assert!(cli.headless);
    match cli.command.unwrap() {
        Command::Cards(args) => {
            assert_eq!(args.where_args, vec!["name=were", "oracle_text=damage"]);
            assert_eq!(args.exactly_args, vec!["set=ody"]);
            assert!(args.invert && args.all_faces);
            assert_eq!(args.sort.as_deref(), Some("name"));
            assert_eq!(args.group.as_deref(), Some("color"));
            assert_eq!(args.limit, Some(5));
            assert_eq!(args.format, "text");
        }
        _ => panic!("expected cards command"),
    }
    let pack = Cli::try_parse_from([
        "port-p21-mtgtools",
        "random",
        "pack",
        "--commons",
        "2",
        "--uncommons",
        "1",
        "--rares",
        "3",
        "--seed",
        "42",
    ])
    .unwrap();
    match pack.command.unwrap() {
        Command::Random { cmd } => match cmd {
            RandomCmd::Pack {
                num_commons,
                num_uncommons,
                num_rares,
                seed,
            } => {
                assert_eq!((num_commons, num_uncommons, num_rares, seed), (2, 1, 3, Some(42)));
            }
            _ => panic!("expected pack"),
        },
        _ => panic!("expected random"),
    }
    let parse = Cli::try_parse_from([
        "port-p21-mtgtools",
        "deck-parse",
        "--text",
        "4 Opt [eld]",
        "--save",
        "--name",
        "d",
        "--include-unplayable",
        "--seed",
        "7",
    ])
    .unwrap();
    match parse.command.unwrap() {
        Command::DeckParse { save, name, include_unplayable, seed, .. } => {
            assert!(save && include_unplayable);
            assert_eq!(name.as_deref(), Some("d"));
            assert_eq!(seed, Some(7));
        }
        _ => panic!("expected deck-parse"),
    }
    let export = Cli::try_parse_from([
        "port-p21-mtgtools",
        "deck-export",
        "--text",
        "4 Opt [eld]",
        "--group-by",
        "none",
        "--no-set-codes",
        "--out",
        "/tmp/out.txt",
    ])
    .unwrap();
    match export.command.unwrap() {
        Command::DeckExport { group_by, no_set_codes, out, .. } => {
            assert_eq!(group_by, "none");
            assert!(no_set_codes);
            assert_eq!(out.as_deref(), Some(std::path::Path::new("/tmp/out.txt")));
        }
        _ => panic!("expected deck-export"),
    }
    let saved = Cli::try_parse_from(["port-p21-mtgtools", "lists", "save", "fav", "--text", "1 Opt [eld]"]).unwrap();
    assert!(matches!(saved.command, Some(Command::Lists { cmd: ListCmd::Save { .. } })));
    let show = Cli::try_parse_from(["port-p21-mtgtools", "decks", "show", "1"]).unwrap();
    assert!(matches!(show.command, Some(Command::Decks { cmd: ListCmd::Show { .. } })));
    let images = Cli::try_parse_from([
        "port-p21-mtgtools",
        "images",
        "download",
        "--type",
        "png",
        "--out",
        "/tmp/i",
        "--no-overwrite",
    ])
    .unwrap();
    match images.command.unwrap() {
        Command::Images { cmd: ImagesCmd::Download { image_type, no_overwrite, .. } } => {
            assert_eq!(image_type, "png");
            assert!(no_overwrite);
        }
        _ => panic!("expected images download"),
    }
    let proxies = Cli::try_parse_from([
        "port-p21-mtgtools",
        "proxies",
        "create",
        "--text",
        "1 Opt",
        "--out",
        "/tmp/p",
        "--scaling-factor",
        "0.5",
        "--margins",
        "1,2",
        "--no-cut-space",
        "--quality",
        "80",
        "--image-format",
        "png",
        "--file-names",
        "p",
    ])
    .unwrap();
    match proxies.command.unwrap() {
        Command::Proxies { cmd: ProxyCmd::Create { scaling_factor, margins, no_cut_space, quality, .. } } => {
            assert_eq!(scaling_factor, 0.5);
            assert_eq!(margins, "1,2");
            assert!(no_cut_space);
            assert_eq!(quality, 80);
        }
        _ => panic!("expected proxies create"),
    }
    let sets = Cli::try_parse_from(["port-p21-mtgtools", "sets", "--where", "name=core", "--sort", "code", "--group", "none"]).unwrap();
    match sets.command.unwrap() {
        Command::Sets { sort, group, .. } => {
            assert_eq!(sort.as_deref(), Some("code"));
            assert_eq!(group, "none");
        }
        _ => panic!("expected sets"),
    }
    let serve = Cli::try_parse_from(["port-p21-mtgtools", "serve", "--addr", "127.0.0.1:0"]).unwrap();
    assert!(matches!(serve.command, Some(Command::Serve { .. })));
    let update = Cli::try_parse_from(["port-p21-mtgtools", "update", "/tmp/snap.json", "--source", "scryfall"]).unwrap();
    match update.command.unwrap() {
        Command::Update { input, source } => {
            assert_eq!(input, std::path::PathBuf::from("/tmp/snap.json"));
            assert_eq!(source.as_deref(), Some("scryfall"));
        }
        _ => panic!("expected update"),
    }
    assert!(Cli::try_parse_from(["port-p21-mtgtools", "--bogus-flag"]).is_err());
    assert!(Cli::try_parse_from(["port-p21-mtgtools", "random", "sample", "--num", "nope"]).is_err());
    assert!(Cli::try_parse_from(["port-p21-mtgtools", "cards", "--where"]).is_err());

    // Error envelope and status mapping.
    let env = error_json(404, "not_found", "missing");
    assert_eq!(env["object"], "error");
    assert_eq!(env["code"], "not_found");
    assert_eq!(env["status"], 404);
    assert_eq!(env["details"], "missing");
    let (status, _) = internal_err(anyhow!("not_found: card `x` not found"));
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = internal_err(anyhow!("unknown sort key `x`"));
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = internal_err(anyhow!("network_disabled: remote url"));
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = internal_err(anyhow!("boom"));
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    let (_, err) = api_err(StatusCode::BAD_REQUEST, "bad_query", "nope");
    assert_eq!(err.0["code"], "bad_query");

    // Single-binary embedded assets, migrations, fixtures and health payload.
    assert!(include_str!("../assets/index.html").contains("<form"));
    assert!(include_str!("../assets/index.html").contains("<label"));
    assert!(include_str!("../assets/index.html").contains("P21 mtgtools local port"));
    assert!(include_str!("../assets/index.html").contains("Offline clean-room mtgtools port"));
    assert!(include_str!("../assets/index.html").contains("class=\"skip-link\""));
    assert!(include_str!("../assets/index.html").contains("id=\"query-cmc\""));
    assert!(include_str!("../assets/index.html").contains("id=\"images-form\""));
    assert!(include_str!("../assets/index.html").contains("id=\"proxy-form\""));
    assert!(include_str!("../assets/index.html").contains("id=\"list-form\""));
    assert!(include_str!("../assets/index.html").contains("id=\"import-form\""));
    assert!(!include_str!("../assets/index.html").contains("http://"));
    assert!(!include_str!("../assets/index.html").contains("https://"));
    assert!(!include_str!("../assets/app.js").contains("http://"));
    assert!(!include_str!("../assets/app.js").contains("https://"));
    assert!(include_str!("../assets/app.js").contains("/api/cards"));
    assert!(include_str!("../assets/app.js").contains("/api/deck/parse"));
    assert!(include_str!("../assets/app.js").contains("/api/random/pack"));
    assert!(include_str!("../assets/app.js").contains("/api/images/download"));
    assert!(include_str!("../assets/app.js").contains("/api/proxies"));
    assert!(include_str!("../assets/app.js").contains("/api/lists"));
    assert!(include_str!("../assets/app.js").contains("/api/export"));
    assert!(include_str!("../assets/app.js").contains("/api/import"));
    assert!(include_str!("../assets/app.js").contains("table-wrap"));
    assert!(include_str!("../assets/style.css").contains("focus-visible"));
    assert!(include_str!("../assets/style.css").contains(".table-wrap"));
    assert!(include_str!("../assets/style.css").contains(".skip-link"));
    assert!(!include_str!("../assets/style.css").contains("http://"));
    assert!(MIGRATION.1.contains("CREATE TABLE IF NOT EXISTS cards"));
    assert!(MIGRATION.1.contains("CREATE TABLE IF NOT EXISTS saved_lists"));
    assert!(!FIXTURE_SNAPSHOT.is_empty() && !FIXTURE_DECK.is_empty());
    assert!(NOTICE_TEXT.contains("clean-room"));
    assert!(NOTICE_TEXT.contains("MIT"));
    let health = health_payload(PORT_ID, json!({"cards": 35}));
    assert_eq!(health["status"], "ok");
    assert_eq!(health["port"], "p21-mtgtools");
    assert_eq!(health["runtime"], "rust-single-binary");
    assert_eq!(health["cards"], 35);
    assert!(!env_contains_network_url(&NOTICE_TEXT));
    assert!(port_ui::asset_count() >= 1);

    // PNG codec helper sanity.
    let png = encode_png_rgb(2, 2, &[255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255]).unwrap();
    let (w, h, rgb) = decode_png_rgb(&png).unwrap();
    assert_eq!((w, h), (2, 2));
    assert_eq!(rgb.len(), 12);
    assert!(encode_png_rgb(0, 1, &[]).is_err());
}

fn env_contains_network_url(text: &str) -> bool {
    text.contains("http://") || text.contains("https://")
}
