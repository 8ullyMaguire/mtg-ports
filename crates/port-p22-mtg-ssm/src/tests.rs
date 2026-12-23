use super::*;
use tempfile::TempDir;

fn temp_app() -> (TempDir, App) {
    let dir = TempDir::new().unwrap();
    let app = App::open(dir.path()).unwrap();
    (dir, app)
}

fn sample_counts() -> CountsMap {
    let mut counts = CountsMap::new();
    counts.insert("00000000-0000-4000-8000-000000000005".into(), CardCounts { nonfoil: 4, foil: 1 }); // Shock
    counts.insert("00000000-0000-4000-8000-000000000010".into(), CardCounts { nonfoil: 1, foil: 0 }); // Hero (mbs)
    counts.insert("00000000-0000-4000-8000-000000000001".into(), CardCounts { nonfoil: 2, foil: 1 }); // LEA Bolt
    counts
}

#[test]
fn default_filter_and_oracle_index() {
    let (_dir, app) = temp_app();
    let oracle = app.filtered_oracle(&FilterOpts::default()).unwrap();
    assert_eq!(oracle.sets.len(), 6);
    assert_eq!(oracle.cards.len(), 13);
    let codes: Vec<&str> = oracle.sets.iter().map(|s| s.code.as_str()).collect();
    assert_eq!(codes, vec!["lea", "mbs", "ema", "plst", "m21", "mh2"]);
    // Promo set pmbs merged into parent mbs with collector number suffix "p".
    let mbs_cards = &oracle.setcode_to_cards["mbs"];
    assert_eq!(mbs_cards.len(), 2);
    let nums: Vec<String> = mbs_cards
        .iter()
        .map(|id| oracle.id_to_card[id].collector_number.clone())
        .collect();
    assert_eq!(nums, vec!["8", "8p"]);
    // Prefix collector numbers sort after plain numeric ones.
    let plst = &oracle.setcode_to_cards["plst"];
    assert_eq!(oracle.id_to_card[&plst[0]].collector_number, "PLST-123");
    // Default exclusions: digital set, foreign card, art/token/emblem layouts, token sets.
    assert!(!oracle.set_by_code.contains_key("vma"));
    assert!(!oracle.set_by_code.contains_key("ren"));
    assert!(!oracle.set_by_code.contains_key("tmm"));
    assert!(oracle.cards.iter().all(|c| c.layout != "art_series"));
    assert!(oracle.cards.iter().all(|c| c.lang == "en"));
    // Counts recounted to filtered set contents.
    let ema = oracle.set_by_code.get("ema").unwrap();
    assert_eq!(ema.card_count, 1);
    let lea = &oracle.setcode_to_cards["lea"];
    let lea_nums: Vec<String> = lea
        .iter()
        .map(|id| oracle.id_to_card[id].collector_number.clone())
        .collect();
    assert_eq!(lea_nums, vec!["161", "232", "288", "295"]);
}

#[test]
fn filter_flags_digital_foreign_promos_and_custom_lists() {
    let (_dir, app) = temp_app();
    let ds = app.dataset().unwrap();
    let mut opts = FilterOpts::default();
    opts.include_digital = true;
    let o = Oracle::build(&filter_dataset(&ds, &opts));
    assert!(o.set_by_code.contains_key("vma"));
    assert!(o.cards.iter().any(|c| c.name == "Black Lotus" && c.set == "vma"));

    let mut opts = FilterOpts::default();
    opts.include_foreign_only = true;
    let o = Oracle::build(&filter_dataset(&ds, &opts));
    assert!(o.set_by_code.contains_key("ren"));
    assert!(o.cards.iter().any(|c| c.lang == "fr"));

    let mut opts = FilterOpts::default();
    opts.separate_promos = true;
    let o = Oracle::build(&filter_dataset(&ds, &opts));
    assert_eq!(o.sets.len(), 7);
    assert!(o.set_by_code.contains_key("pmbs"));
    assert_eq!(o.setcode_to_cards["mbs"].len(), 1);
    assert_eq!(o.setcode_to_cards["pmbs"].len(), 1);

    let mut opts = FilterOpts::default();
    opts.exclude_set_types = ["core".to_string()].into_iter().collect();
    let o = Oracle::build(&filter_dataset(&ds, &opts));
    assert_eq!(o.sets.len(), 6);
    assert_eq!(o.cards.len(), 9);
    assert!(!o.set_by_code.contains_key("lea"));
    assert!(o.set_by_code.contains_key("mem"));
}

#[test]
fn collector_number_parts_sorting() {
    assert_eq!(collector_number_parts("161"), ("".into(), 161, "".into()));
    assert_eq!(collector_number_parts("8★"), ("".into(), 8, "★".into()));
    assert_eq!(
        collector_number_parts("PLST-123"),
        ("PLST-".into(), 123, "".into())
    );
    assert_eq!(
        collector_number_parts("PLST-12a"),
        ("PLST-".into(), 12, "a".into())
    );
    let mut keys = vec![
        collector_number_parts("PLST-123"),
        collector_number_parts("161"),
        collector_number_parts("PLST-12"),
    ];
    keys.sort();
    assert_eq!(keys[0], collector_number_parts("161"));
}

#[test]
fn legacy_csv_coercion_artist_migration_and_errors() {
    let (_dir, app) = temp_app();
    let oracle = app.filtered_oracle(&FilterOpts::default()).unwrap();
    let rows = parse_csv_rows(FIXTURE_LEGACY_CSV).unwrap();
    let counts = aggregate_card_counts(&rows, &oracle).unwrap();
    let shock = &counts["00000000-0000-4000-8000-000000000005"];
    assert_eq!(shock.nonfoil, 3);
    assert_eq!(shock.foil, 1);
    let ema_bolt = &counts["00000000-0000-4000-8000-000000000014"];
    assert_eq!(ema_bolt.nonfoil, 1);
    assert_eq!(ema_bolt.foil, 0);

    // Migration merge remaps old scryfall id to the new printing.
    let migrated = parse_csv_rows(
        "scryfall_id,nonfoil,foil\n00000000-0000-4000-8000-000000000099,2,\n",
    )
    .unwrap();
    let mcounts = aggregate_card_counts(&migrated, &oracle).unwrap();
    assert_eq!(mcounts[&"00000000-0000-4000-8000-000000000005".to_string()].nonfoil, 2);
    assert!(!mcounts.contains_key("00000000-0000-4000-8000-000000000099"));

    // Delete migration is not followed; unknown id is rejected.
    let deleted = parse_csv_rows(
        "scryfall_id,nonfoil,foil\n00000000-0000-4000-8000-000000000098,1,\n",
    )
    .unwrap();
    let err = aggregate_card_counts(&deleted, &oracle).unwrap_err().to_string();
    assert!(err.contains("not found scryfall data"), "{err}");

    // Ambiguous artist-only lookup fails instead of guessing.
    let mut row = HashMap::new();
    row.insert("name".to_string(), "Hero of Bladehold".to_string());
    row.insert("artist".to_string(), "Test Artist Epsilon".to_string());
    let err = find_scryfall_id(&row, &oracle).unwrap_err().to_string();
    assert!(err.contains("Could not find scryfall card"), "{err}");
}

#[test]
fn merge_and_diff_counts_drop_zeroes() {
    let a = CountsMap::from([(
        "11111111-1111-4111-8111-111111111111".to_string(),
        CardCounts { nonfoil: 1, foil: 3 },
    )]);
    let b = CountsMap::from([
        (
            "11111111-1111-4111-8111-111111111111".to_string(),
            CardCounts { nonfoil: 5, foil: 7 },
        ),
        (
            "22222222-2222-4222-8222-222222222222".to_string(),
            CardCounts { nonfoil: 19, foil: 23 },
        ),
    ]);
    let merged = merge_card_counts(&a, &b);
    assert_eq!(
        merged["11111111-1111-4111-8111-111111111111"],
        CardCounts { nonfoil: 6, foil: 10 }
    );
    assert_eq!(
        merged["22222222-2222-4222-8222-222222222222"],
        CardCounts { nonfoil: 19, foil: 23 }
    );
    let diff = diff_card_counts(&a, &b);
    assert_eq!(
        diff["11111111-1111-4111-8111-111111111111"],
        CardCounts { nonfoil: -4, foil: -4 }
    );
    assert_eq!(
        diff["22222222-2222-4222-8222-222222222222"],
        CardCounts { nonfoil: -19, foil: -23 }
    );
    let same = diff_card_counts(&a, &a);
    assert!(same.is_empty());
}

#[test]
fn csv_full_terse_and_roundtrip() {
    let (_dir, app) = temp_app();
    let oracle = app.filtered_oracle(&FilterOpts::default()).unwrap();
    let counts = sample_counts();
    let full = collection_csv(&oracle, &counts, false);
    let expected_first = "set,name,collector_number,scryfall_id,nonfoil,foil\r\nLEA,Lightning Bolt,161,00000000-0000-4000-8000-000000000001,2,1\r\n";
    assert!(full.starts_with(expected_first), "{full:?}");
    assert!(full.contains("LEA,Black Lotus,232,00000000-0000-4000-8000-000000000002,,\r\n"));
    assert_eq!(full.lines().count(), 14); // header + 13 cards
    let parsed = read_csv_collection(&full, &oracle).unwrap();
    assert_eq!(parsed, counts);
    let terse = collection_csv(&oracle, &counts, true);
    assert_eq!(terse.lines().count(), 4); // header + 3 counted printings
    assert!(terse.contains("M21,Shock,159,00000000-0000-4000-8000-000000000005,4,1"));
    assert!(!terse.contains("Black Lotus"));
    let empty_terse = collection_csv(&oracle, &CountsMap::new(), true);
    assert_eq!(empty_terse, "set,name,collector_number,scryfall_id,nonfoil,foil\r\n");
}

#[test]
fn xlsx_roundtrip_sheets_and_formulas() {
    let (_dir, app) = temp_app();
    let oracle = app.filtered_oracle(&FilterOpts::default()).unwrap();
    let counts = sample_counts();
    let bytes = collection_xlsx(&oracle, &counts);
    assert_eq!(&bytes[0..4], b"PK\x03\x04");
    let sheets = xlsx::read_xlsx(&bytes).unwrap();
    let names: Vec<&str> = sheets.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        vec!["All Sets", "All Cards", "LEA", "MBS", "EMA", "PLST", "M21", "MH2"]
    );
    // All Sets header + totals + 6 sets.
    assert_eq!(sheets[0].rows.len(), 8);
    assert_eq!(sheets[0].rows[0][0], "code");
    assert_eq!(sheets[0].rows[1][0], "Total");
    assert!(sheets[0].rows[1][6].starts_with("=SUM("));
    // All Cards has a TEXTJOIN reference for Lightning Bolt (multiple printings).
    let bolt_row = sheets[1]
        .rows
        .iter()
        .find(|r| r.first().map(|s| s.as_str()) == Some("Lightning Bolt"))
        .unwrap();
    assert!(bolt_row[1].contains("_xlfn.TEXTJOIN"), "{bolt_row:?}");
    // Strict basic land gets no reference formula.
    let forest = sheets[1].rows.iter().find(|r| r.first().map(|s| s.as_str()) == Some("Forest")).unwrap();
    assert_eq!(forest.get(1).map(|s| s.as_str()).unwrap_or(""), "");
    // Set sheet header and counts survive roundtrip.
    let m21 = sheets.iter().find(|s| s.name == "M21").unwrap();
    assert_eq!(m21.rows[0][0], "have");
    assert_eq!(m21.rows[1][2], "Shock");
    assert_eq!(read_xlsx_collection(&bytes, &oracle).unwrap(), counts);
    // Reading a partially populated xlsx keeps counts and ignores All Sheets.
    let parsed = read_xlsx_collection(&bytes, &oracle).unwrap();
    assert_eq!(parsed[&"00000000-0000-4000-8000-000000000005".to_string()], CardCounts { nonfoil: 4, foil: 1 });
}

#[test]
fn xlsx_compressed_fixture_is_readable() {
    let (_dir, app) = temp_app();
    let oracle = app.filtered_oracle(&FilterOpts::default()).unwrap();
    let bytes = include_bytes!("../fixtures/compressed_sample.xlsx");
    let counts = read_xlsx_collection(bytes, &oracle).unwrap();
    assert_eq!(
        counts[&"00000000-0000-4000-8000-000000000005".to_string()],
        CardCounts { nonfoil: 2, foil: 1 }
    );
    assert_eq!(
        counts[&"00000000-0000-4000-8000-000000000006".to_string()],
        CardCounts { nonfoil: 3, foil: 0 }
    );
}

#[test]
fn write_update_merge_diff_with_backup() {
    let dir = TempDir::new().unwrap();
    let app = App::open(dir.path()).unwrap();
    let oracle = app.filtered_oracle(&FilterOpts::default()).unwrap();
    let work = dir.path().join("work");
    fs::create_dir_all(&work).unwrap();

    // create
    let coll = work.join("collection.csv");
    write_collection_file(&oracle, &CountsMap::new(), &coll, DialectKind::CsvFull, Some("20150101_000000")).unwrap();
    let initial = fs::read_to_string(&coll).unwrap();
    assert_eq!(initial.lines().count(), 14);

    // update partial file
    let original = "scryfall_id,nonfoil,foil\n00000000-0000-4000-8000-000000000005,4,9\n";
    fs::write(&coll, original).unwrap();
    let counts = read_collection_file(&coll, &oracle, &BTreeMap::new()).unwrap();
    let (_, backup) = write_collection_file(
        &oracle,
        &counts,
        &coll,
        DialectKind::CsvFull,
        Some("20150628_010203"),
    )
    .unwrap();
    let backup = backup.unwrap();
    assert_eq!(backup.file_name().unwrap(), "collection.20150628_010203.csv");
    assert_eq!(fs::read_to_string(&backup).unwrap(), original);
    let updated = fs::read_to_string(&coll).unwrap();
    assert!(updated.contains("M21,Shock,159,00000000-0000-4000-8000-000000000005,4,9\r\n"));

    // merge existing + legacy imports
    let import = work.join("import.csv");
    fs::write(
        &import,
        "scryfall_id,nonfoil,foil\n00000000-0000-4000-8000-000000000005,5,7\n",
    )
    .unwrap();
    let base = read_collection_file(&coll, &oracle, &BTreeMap::new()).unwrap();
    let inc = read_collection_file(&import, &oracle, &BTreeMap::new()).unwrap();
    let merged = merge_card_counts(&base, &inc);
    write_collection_file(&oracle, &merged, &coll, DialectKind::CsvFull, Some("20150628_040506")).unwrap();
    assert!(work.join("collection.20150628_040506.csv").exists());
    let merged_text = fs::read_to_string(&coll).unwrap();
    assert!(merged_text.contains("M21,Shock,159,00000000-0000-4000-8000-000000000005,9,16\r\n"));

    // diff left - right
    let left = work.join("left.csv");
    let right = work.join("right.csv");
    let out = work.join("out.csv");
    fs::write(
        &left,
        "scryfall_id,nonfoil,foil\n00000000-0000-4000-8000-000000000005,8,\n",
    )
    .unwrap();
    fs::write(
        &right,
        "scryfall_id,nonfoil,foil\n00000000-0000-4000-8000-000000000005,1,3\n00000000-0000-4000-8000-000000000006,4,\n",
    )
    .unwrap();
    let lcounts = read_collection_file(&left, &oracle, &BTreeMap::new()).unwrap();
    let rcounts = read_collection_file(&right, &oracle, &BTreeMap::new()).unwrap();
    let diff = diff_card_counts(&lcounts, &rcounts);
    write_collection_file(&oracle, &diff, &out, DialectKind::CsvFull, None).unwrap();
    let out_text = fs::read_to_string(&out).unwrap();
    assert!(out_text.contains("M21,Shock,159,00000000-0000-4000-8000-000000000005,7,-3\r\n"));
    assert!(out_text.contains("M21,Llanowar Elves,176,00000000-0000-4000-8000-000000000006,-4,\r\n"));

    // terse dialect via dialect map
    let mut map = BTreeMap::new();
    map.insert("csv".to_string(), "terse".to_string());
    assert_eq!(dialect_for_path(&coll, &map).unwrap(), DialectKind::CsvTerse);
    let err = resolve_dialect("json", &BTreeMap::new()).unwrap_err().to_string();
    assert!(err.contains("not found in registry"), "{err}");
}

#[test]
fn value_summary_totals_and_set_rows() {
    let (_dir, app) = temp_app();
    let oracle = app.filtered_oracle(&FilterOpts::default()).unwrap();
    let counts = sample_counts();
    let summary = value_summary(&oracle, &counts, Some("test"));
    assert_eq!(summary["cards"], 3);
    assert_eq!(summary["unique"], 3);
    assert_eq!(summary["total_cards"], 9);
    assert_eq!(summary["nonfoil"], 7);
    assert_eq!(summary["foil"], 2);
    assert_eq!(summary["playsets"], 1);
    assert_eq!(summary["extras"], 1);
    assert_eq!(summary["value_usd"], 16.15);
    let items = summary["items"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    let shock = items.iter().find(|i| i["name"] == "Shock").unwrap();
    assert_eq!(shock["value_usd"], 2.65);
    assert_eq!(shock["have"], 5);
    let bolt = items.iter().find(|i| i["name"] == "Lightning Bolt").unwrap();
    assert_eq!(bolt["set"], "LEA");
    assert_eq!(bolt["value_usd"], 11.0); // 2 * 5.50 + 1 * no foil price
    let by_set = summary["by_set"].as_array().unwrap();
    let m21 = by_set.iter().find(|s| s["code"] == "M21").unwrap();
    assert_eq!(m21["printed"], 2);
    assert_eq!(m21["have"], 5);
    assert_eq!(m21["playsets"], 1);
    assert_eq!(m21["extras"], 1);
    assert_eq!(m21["value_usd"], 2.65);
}

#[test]
fn query_filters_and_card_metadata() {
    let (_dir, app) = temp_app();
    let oracle = app.filtered_oracle(&FilterOpts::default()).unwrap();
    let opts = QueryOpts { q: Some("bolt".into()), ..Default::default() };
    let hits = query_cards(&oracle, &opts);
    let names: Vec<(String, String)> = hits
        .iter()
        .map(|c| (c.set.clone(), c.name.clone()))
        .collect();
    assert_eq!(
        names,
        vec![
            ("lea".into(), "Lightning Bolt".into()),
            ("ema".into(), "Lightning Bolt".into()),
            ("plst".into(), "Lightning Bolt".into()),
        ]
    );
    let by_set = query_cards(
        &oracle,
        &QueryOpts { set: Some("MBS".into()), ..Default::default() },
    );
    assert_eq!(by_set.len(), 2);
    let by_layout = query_cards(
        &oracle,
        &QueryOpts { layout: Some("saga".into()), ..Default::default() },
    );
    assert_eq!(by_layout.len(), 1);
    assert_eq!(by_layout[0].name, "Urza's Saga");
    let by_type = query_cards(
        &oracle,
        &QueryOpts { set_type: Some("promo".into()), ..Default::default() },
    );
    assert_eq!(by_type.len(), 1);
    assert_eq!(by_type[0].set, "plst");
    let limited = query_cards(
        &oracle,
        &QueryOpts { limit: Some(2), offset: 1, ..Default::default() },
    );
    assert_eq!(limited.len(), 2);

    let shock = &oracle.id_to_card["00000000-0000-4000-8000-000000000005"];
    let detail = card_detail(shock, &oracle);
    assert_eq!(detail["set_code"], "M21");
    assert_eq!(detail["set_name"], "Core Set 2021");
    assert_eq!(detail["artist"], "Test Artist Beta");
    assert_eq!(detail["prices"]["usd"], 0.35);
    assert_eq!(detail["prices"]["usd_foil"], 1.25);
    assert_eq!(detail["multiverse_ids"][0], 2001);
    let dfc = &oracle.id_to_card["00000000-0000-4000-8000-000000000021"];
    let dfc_detail = card_detail(dfc, &oracle);
    assert_eq!(dfc_detail["card_faces"][0], "Test DFC Front");
    assert_eq!(dfc_detail["card_faces"][1], "Test DFC Back");
}

#[test]
fn provenance_seed_permissions_and_state_roundtrip() {
    let (dir, mut app) = temp_app();
    let prov = app.provenance_summary().unwrap();
    assert_eq!(prov["count"], 3);
    assert_eq!(prov["imports"].as_array().unwrap().len(), 3);
    let hashes = fixture_hashes();
    let sources: Vec<String> = prov["records"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["source"].as_str().unwrap().to_string())
        .collect();
    assert!(sources.contains(&"embedded:fixtures/sets.json".to_string()));
    assert_eq!(prov["records"][0]["sha256"], hashes["sets"]);

    let meta = fs::metadata(dir.path()).unwrap();
    assert_eq!(meta.permissions().mode() & 0o777, 0o700);
    let dbmeta = fs::metadata(db_path(dir.path())).unwrap();
    assert_eq!(dbmeta.permissions().mode() & 0o777, 0o600);

    let counts = sample_counts();
    app.save_collection("My Collection", &counts).unwrap();
    let summary = app.collection_summary("My Collection", &FilterOpts::default()).unwrap().unwrap();
    assert_eq!(summary["value_usd"], 16.15);
    assert_eq!(app.list_collections().unwrap().len(), 1);
    assert!(app.collection_summary("missing", &FilterOpts::default()).unwrap().is_none());

    let state = app.export_state().unwrap();
    let text = serde_json::to_string(&state).unwrap();
    let dir2 = TempDir::new().unwrap();
    let mut app2 = App::open(dir2.path()).unwrap();
    let imported = app2.import_state(&text, "test:state").unwrap();
    assert_eq!(imported["sets"], 12);
    assert_eq!(imported["cards"], 21);
    assert_eq!(imported["collections"], 1);
    let restored = app2
        .collection_summary("My Collection", &FilterOpts::default())
        .unwrap()
        .unwrap();
    assert_eq!(restored["value_usd"], 16.15);
    assert_eq!(restored["total_cards"], 9);
    let prov2 = app2.provenance_summary().unwrap();
    assert!(prov2["records"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["source"] == "test:state"));
    assert!(app2.delete_collection("My Collection").unwrap());
    assert!(!app2.delete_collection("My Collection").unwrap());
}

#[test]
fn snapshot_import_cli_shape_and_invalid_payloads() {
    let dir = TempDir::new().unwrap();
    let mut app = App::open(dir.path()).unwrap();
    // Import a new set/card snapshot and log provenance.
    let sets = r#"{"object":"list","data":[{"id":"aaaaaaaa-0000-4000-8000-000000000001","code":"zzz","name":"Zzz Set","set_type":"core","released_at":"2025-01-01","card_count":1,"digital":false}]}"#;
    let cards = br#"{"object":"card","id":"bbbbbbbb-0000-4000-8000-000000000001","name":"Zzz Card","set":"zzz","collector_number":"1","layout":"normal","lang":"en","digital":false,"prices":{"usd":1.5,"usd_foil":3.0},"artist":"Test Artist Zzz"}"#;
    let result = app.import_snapshot(Some(sets), Some(cards), None, "test:snapshot").unwrap();
    assert_eq!(result["sets"], 1);
    assert_eq!(result["cards"], 1);
    assert_eq!(app.status_summary().unwrap()["sets"], 13);
    let oracle = app.filtered_oracle(&FilterOpts::default()).unwrap();
    assert!(oracle.set_by_code.contains_key("zzz"));

    let err = parse_sets_json(r#"[{"id":"x","code":"x","set_type":"core"}]"#).unwrap_err().to_string();
    assert!(err.contains("missing required string field 'name'"), "{err}");
    let err = parse_cards_snapshot(br#"{"id":"x","name":"X","set":"zzz","collector_number":"1","layout":"bogus"}"#)
        .unwrap_err()
        .to_string();
    assert!(err.contains("unknown layout"), "{err}");
    let err = parse_cards_snapshot(b"not json\n").unwrap_err().to_string();
    assert!(err.contains("invalid_cards"), "{err}");
    let err = FilterOpts::set_types_from_csv("token,bogus").unwrap_err().to_string();
    assert!(err.contains("not a valid set_type"), "{err}");
    let err = FilterOpts::layouts_from_csv("normal,bogus").unwrap_err().to_string();
    assert!(err.contains("not a valid layout_type"), "{err}");
    let usage = FilterOpts::layouts_from_csv("bogus").unwrap_err();
    assert!(usage.downcast_ref::<UsageError>().is_some());
}

#[test]
fn xlsx_layout_styles_freeze_and_date_serial() {
    let (_dir, app) = temp_app();
    let oracle = app.filtered_oracle(&FilterOpts::default()).unwrap();
    let counts = sample_counts();
    let bytes = collection_xlsx(&oracle, &counts);
    let entries = xlsx::read_zip(&bytes).unwrap();
    let xml = |name: &str| {
        entries
            .iter()
            .find(|(path, _)| path == name)
            .map(|(_, data)| String::from_utf8_lossy(data).to_string())
            .unwrap_or_default()
    };
    assert!(xml("xl/styles.xml").contains("numFmtId=\"164\""));
    assert!(xml("xl/styles.xml").contains("formatCode=\"&quot;$&quot;#,##0.00\""));
    assert!(xml("xl/styles.xml").contains("formatCode=\"yyyy-mm-dd\""));
    let all_sets = xml("xl/worksheets/sheet1.xml");
    assert!(all_sets.contains("<pane xSplit=\"2\" ySplit=\"2\" topLeftCell=\"C3\" activePane=\"bottomRight\" state=\"frozen\"/>"), "{all_sets}");
    assert!(all_sets.contains("<col min=\"1\" max=\"1\" width=\"8\" customWidth=\"1\"/>"), "{all_sets}");
    assert!(all_sets.contains("<col min=\"3\" max=\"3\" width=\"12\" hidden=\"1\" customWidth=\"1\"/>"), "{all_sets}");
    assert!(all_sets.contains("<col min=\"13\" max=\"13\" width=\"10\" style=\"1\" customWidth=\"1\"/>"), "{all_sets}");
    // 1993-08-05 is the observance date of Alpha's release row in the fixture.
    assert!(all_sets.contains("s=\"2\""), "{all_sets}");
    let all_cards = xml("xl/worksheets/sheet2.xml");
    assert!(all_cards.contains("<pane ySplit=\"1\" topLeftCell=\"A2\" activePane=\"bottomLeft\" state=\"frozen\"/>"), "{all_cards}");
    let m21 = xml("xl/worksheets/sheet7.xml");
    assert!(m21.contains("<pane xSplit=\"4\" ySplit=\"1\" topLeftCell=\"E2\" activePane=\"bottomRight\" state=\"frozen\"/>"), "{m21}");
    assert!(m21.contains("<col min=\"2\" max=\"2\" width=\"9\" style=\"1\" customWidth=\"1\"/>"), "{m21}");
    assert!(m21.contains("<col min=\"7\" max=\"7\" width=\"9\" style=\"1\" hidden=\"1\" customWidth=\"1\"/>"), "{m21}");

    assert_eq!(date_to_excel_serial("1970-01-01"), Some(25569.0));
    assert_eq!(date_to_excel_serial("1993-08-05"), Some(34186.0));
    assert_eq!(date_to_excel_serial("2021-07-23"), Some(44400.0));
    assert_eq!(date_to_excel_serial(""), None);
    assert_eq!(date_to_excel_serial("2021-13-01"), None);
    assert_eq!(date_to_excel_serial("2021-07"), None);
    // Styled numeric dates and currency cells survive the reader roundtrip.
    let parsed = xlsx::read_xlsx(&bytes).unwrap();
    let m21_sheet = parsed.iter().find(|s| s.name == "M21").unwrap();
    assert!(m21_sheet.rows[1].iter().any(|value| value == "4"), "{:?}", m21_sheet.rows[1]);
}

#[test]
fn legacy_trace_messages_use_upstream_wording() {
    let mut row = HashMap::new();
    row.insert("set".to_string(), "M21".to_string());
    row.insert("name".to_string(), "Shock".to_string());
    row.insert("number".to_string(), "159".to_string());
    row.insert("multiverseid".to_string(), "2001".to_string());
    assert_eq!(
        legacy_search_message(&row),
        "Searching => Set: M21; Name: Shock; Number: 159; MVID: 2001"
    );
    let mut blank = HashMap::new();
    blank.insert("set".to_string(), String::new());
    blank.insert("name".to_string(), "X".to_string());
    assert_eq!(
        legacy_search_message(&blank),
        "Searching => Set: ; Name: X; Number: None; MVID: -1"
    );
    let (_dir, app) = temp_app();
    let oracle = app.filtered_oracle(&FilterOpts::default()).unwrap();
    let shock = oracle.id_to_card.get("00000000-0000-4000-8000-000000000005").unwrap();
    assert_eq!(
        legacy_found_message(shock),
        "Found ==> Set: m21; Name: Shock; Number: 159; MVIDs: [2001]"
    );
}

#[test]
fn backup_timestamp_and_temp_paths() {
    assert_eq!(format_backup_timestamp(Some("20150628_010203")), "20150628_010203");
    let now_ts = format_backup_timestamp(None);
    assert_eq!(now_ts.len(), 15);
    assert_eq!(&now_ts[8..9], "_");
    let p = Path::new("/tmp/dir/collection.csv");
    assert_eq!(temp_path_for(p), Path::new("/tmp/dir/collection.tmp.csv"));
    assert_eq!(
        backup_path_for(p, Some("20150628_010203")),
        Path::new("/tmp/dir/collection.20150628_010203.csv")
    );
}
