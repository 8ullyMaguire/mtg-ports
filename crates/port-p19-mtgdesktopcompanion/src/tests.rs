use super::*;
use crate::core::*;

fn fixture_cards() -> Vec<Card> {
    parse_cards_json(FIXTURE_CARDS).unwrap().cards
}

fn fixture_formats_db(conn: &Connection) -> Vec<FormatDef> {
    load_formats(conn).unwrap()
}

fn temp_store() -> (tempfile::TempDir, Connection, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = resolve_data_dir(PORT_ID, Some(tmp.path())).unwrap();
    let conn = open_db(&dir, &[MIGRATION]).unwrap();
    seed_if_empty(&conn, &dir).unwrap();
    (tmp, conn, dir)
}

fn line(name: &str, set: &str, qty: i64, board: &str) -> DeckLine {
    let cards = fixture_cards();
    let card = resolve_card(&cards, name, Some(set), None).unwrap_or_else(|| panic!("card {name} {set}"));
    DeckLine {
        name: card.name.clone(),
        set_code: card.set_code.clone(),
        collector_number: card.collector_number.clone(),
        qty,
        board: board.to_string(),
        foil: false,
        etched: false,
        condition: "NM".into(),
    }
}

fn deck_lines_lookup(cards: &[Card], spec: &[(&str, &str, i64, &str)]) -> Vec<DeckLine> {
    spec.iter()
        .map(|(name, set, qty, board)| {
            let card = resolve_card(cards, name, Some(set), None).unwrap_or_else(|| panic!("missing fixture card {name} {set}"));
            DeckLine {
                name: card.name.clone(),
                set_code: card.set_code.clone(),
                collector_number: card.collector_number.clone(),
                qty: *qty,
                board: board.to_string(),
                foil: false,
                etched: false,
                condition: "NM".into(),
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// P19-01 / P19-02 / P19-11: collection, stock, wishlist, foil/etched/condition
// ---------------------------------------------------------------------------

#[test]
fn p19_collection_stock_wishlist_crud_and_variants() {
    let (_tmp, conn, _dir) = temp_store();
    let normal = CollectionLine {
        name: "Sol Ring".into(), set_code: "C21".into(), collector_number: "263".into(),
        foil: false, etched: false, condition: "NM".into(), quantity: 2, purchase_price_cents: Some(250),
    };
    let foil = CollectionLine { foil: true, condition: "LP".into(), quantity: 1, purchase_price_cents: None, ..normal.clone() };
    let etched = CollectionLine { etched: true, condition: "MP".into(), quantity: 1, purchase_price_cents: None, ..normal.clone() };
    let id1 = insert_collection_line(&conn, &normal).unwrap();
    let id2 = insert_collection_line(&conn, &normal).unwrap();
    assert_eq!(id1, id2, "same key upserts into one row");
    let id3 = insert_collection_line(&conn, &foil).unwrap();
    assert_ne!(id1, id3, "foil key is distinct");
    let id4 = insert_collection_line(&conn, &etched).unwrap();
    assert_ne!(id3, id4, "etched key is distinct");
    let coll = collection_value(&conn).unwrap();
    assert_eq!(coll["total_rows"], 3);
    assert_eq!(coll["total_copies"], 6, "2+2 added to normal = 4, plus foil 1, etched 1");
    assert_eq!(coll["finishes"]["normal"], 1);
    assert_eq!(coll["finishes"]["foil"], 1);
    assert_eq!(coll["finishes"]["etched"], 1);
    assert_eq!(coll["conditions"]["NM"], 1);
    assert_eq!(coll["conditions"]["LP"], 1);
    assert_eq!(coll["conditions"]["MP"], 1);
    let item = collection_item_value(&conn, id1).unwrap();
    assert_eq!(item["item"]["quantity"], 4);
    assert_eq!(item["item"]["purchase_price_cents"], 250);
    assert!(insert_collection_line(&conn, &CollectionLine { quantity: 0, ..normal.clone() }).is_err());
    assert!(insert_collection_line(&conn, &CollectionLine { condition: "XX".into(), ..normal.clone() }).is_err());

    let stock_id = insert_stock_item(&conn, "Sol Ring", "C21", "263", false, false, "NM", 2, Some(300)).unwrap();
    let stock2 = insert_stock_item(&conn, "Sol Ring", "C21", "263", true, false, "LP", 1, None).unwrap();
    assert_ne!(stock_id, stock2);
    let upd = update_stock_item(&conn, stock_id, Some(5), Some(275)).unwrap();
    assert_eq!(upd["item"]["quantity"], 5);
    assert_eq!(upd["item"]["ask_cents"], 275);
    assert_eq!(stock_value(&conn).unwrap()["total_rows"], 2);
    assert!(update_stock_item(&conn, stock_id, None, None).is_err());
    assert!(update_stock_item(&conn, 9999, Some(1), None).is_err());

    let wl = insert_wishlist_item(&conn, "Brazen Borrower", "ELD", "39", false, false, "NM", 2, Some(800), "trade binder").unwrap();
    let wish = wishlist_item_value(&conn, wl).unwrap();
    assert_eq!(wish["item"]["target_cents"], 800);
    assert_eq!(wish["item"]["notes"], "trade binder");
    assert_eq!(wishlist_value(&conn).unwrap()["total_copies"], 2);
    assert!(insert_wishlist_item(&conn, "Opt", "ELD", "59", false, false, "NM", 1, Some(-1), "").is_err());
}

#[test]
fn p19_collection_csv_shapes_and_provenance() {
    let imp = parse_collection_csv(FIXTURE_COLLECTION).unwrap();
    assert_eq!(imp.rows, 6);
    assert_eq!(imp.unique_rows, 6);
    assert_eq!(imp.total_copies, 19);
    assert_eq!(imp.foil_rows, 1);
    assert_eq!(imp.etched_rows, 0);
    assert_eq!(imp.conditions.get("LP"), Some(&1));
    assert_eq!(imp.conditions.get("MP"), Some(&1));
    let sol_foil = imp.lines.iter().find(|l| l.name == "Sol Ring" && l.foil).unwrap();
    assert_eq!(sol_foil.set_code, "C21");
    assert_eq!(sol_foil.condition, "NM");

    // Header aliases, purchase price, comments and duplicate keys.
    let aliased = "# comment\nCard Name,Set Code,Card Number,Condition,Etching,Quantity,Purchase Price,Custom\nSol Ring,c21,263,near mint,false,2,$9.50,ignored\nSol Ring,c21,263,NM,false,1,,ignored\n";
    let imp2 = parse_collection_csv(aliased).unwrap();
    assert_eq!(imp2.rows, 2);
    assert_eq!(imp2.unique_rows, 1, "duplicate key merged in summary");
    assert_eq!(imp2.total_copies, 3);
    assert_eq!(imp2.lines[0].condition, "NM");
    assert_eq!(imp2.lines[0].purchase_price_cents, Some(950));
    assert_eq!(imp2.lines[0].set_code, "C21");

    assert!(parse_collection_csv("not,a,collection\n1,2,3\n").is_err());
    assert!(parse_collection_csv("name,quantity\nSol Ring,0\n").is_err());
    assert!(parse_collection_csv("name,quantity\nSol Ring,-2\n").is_err());
    assert!(parse_collection_csv("name,condition,quantity\nSol Ring,broken,1\n").is_err());
    assert!(parse_collection_csv("name,foil,quantity\nSol Ring,maybe,1\n").is_err());
    assert!(parse_collection_csv("name,quantity\n,1\n").is_err());
    assert!(parse_collection_csv("").is_err());

    assert_eq!(normalize_condition("Near Mint").unwrap(), "NM");
    assert_eq!(normalize_condition("lp").unwrap(), "LP");
    assert_eq!(normalize_condition("Lightly Played").unwrap(), "LP");
    assert_eq!(normalize_condition("moderately_played").unwrap(), "MP");
    assert_eq!(normalize_condition("HP").unwrap(), "HP");
    assert_eq!(normalize_condition("damaged").unwrap(), "DM");
    assert!(normalize_condition("cardboard").is_err());

    let (_tmp, conn, dir) = temp_store();
    let summary = import_collection_text(&conn, &dir, FIXTURE_COLLECTION, "test:fixture").unwrap();
    assert_eq!(summary["rows"], 6);
    assert_eq!(summary["total_copies"], 19);
    assert_eq!(summary["foil_rows"], 1);
    assert_eq!(summary["sha256"], sha256_hex(FIXTURE_COLLECTION.as_bytes()));
    assert_eq!(collection_value(&conn).unwrap()["total_rows"], 6);
    // Import the same CSV again: quantities merge without new rows.
    import_collection_text(&conn, &dir, FIXTURE_COLLECTION, "test:fixture").unwrap();
    let coll = collection_value(&conn).unwrap();
    assert_eq!(coll["total_rows"], 6);
    assert_eq!(coll["total_copies"], 38);

    // Export/re-import round-trip into a second store.
    let exported = export_collection_csv(&collection_lines(&conn).unwrap());
    assert!(exported.starts_with("name,set_code,collector_number,foil,etched,condition,quantity\n"));
    let parsed = parse_collection_csv(&exported).unwrap();
    assert_eq!(parsed.total_copies, 38);
    let (_tmp2, conn2, dir2) = temp_store();
    import_collection_text(&conn2, &dir2, &exported, "test:roundtrip").unwrap();
    let coll2 = collection_value(&conn2).unwrap();
    assert_eq!(coll2["total_rows"], 6);
    assert_eq!(coll2["total_copies"], 38);
    assert_eq!(coll2["finishes"]["foil"], 1, "foil row stays one row with doubled quantity");
    let foil_row = coll2["items"].as_array().unwrap().iter().find(|i| i["foil"] == true).unwrap();
    assert_eq!(foil_row["quantity"], 2, "quantity was 2 copies of foil Sol Ring after double import");

    let prov_text = fs::read_to_string(dir.join("provenance.jsonl")).unwrap();
    assert!(prov_text.contains("embedded:fixtures/cards.json"));
    assert!(prov_text.contains("embedded:fixtures/prices.csv"));
    assert!(prov_text.contains("embedded:fixtures/formats.json"));
    assert!(prov_text.contains("embedded:fixtures/providers.json"));
    assert!(prov_text.contains("test:fixture"));
    let prov = provenance_value(&conn, &dir).unwrap();
    assert_eq!(prov["imports"], 2);
    assert_eq!(prov["fixtures"].as_array().unwrap().len(), 4);
    assert_eq!(prov["embedded_fixture_sha256"], sha256_hex(FIXTURE_CARDS.as_bytes()));
    assert!(!NOTICE_TEXT.is_empty());
}

// ---------------------------------------------------------------------------
// P19-10: catalogue search
// ---------------------------------------------------------------------------

#[test]
fn p19_card_search_grammar_and_catalogue() {
    let cards = fixture_cards();
    let q = parse_search_query("type:creature cmc<=3").unwrap();
    let res = run_search(&cards, &q, 50, 0).unwrap();
    assert!(res.cards.iter().any(|c| c.name == "Grizzly Bears"));
    assert!(res.cards.iter().all(|c| c.cmc <= 3.0 && c.type_line.to_lowercase().contains("creature")));
    assert!(!res.cards.iter().any(|c| c.name == "Sun Titan"));

    let q = parse_search_query("color:R cmc<=1").unwrap();
    let res = run_search(&cards, &q, 50, 0).unwrap();
    let names: Vec<&str> = res.cards.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, vec!["Lightning Bolt", "Ragavan, Nimble Pilferer", "Shock"]);

    let q = parse_search_query("set:M21 rarity:common type:land").unwrap();
    let res = run_search(&cards, &q, 50, 0).unwrap();
    assert_eq!(res.total, 5);
    assert!(res.cards.iter().all(|c| c.set_code == "M21" && c.rarity == "common"));

    let q = parse_search_query("name:\"Sol Ring\"").unwrap();
    let res = run_search(&cards, &q, 50, 0).unwrap();
    assert_eq!(res.cards.len(), 1);
    assert_eq!(res.cards[0].name, "Sol Ring");

    let q = parse_search_query("text:damage cmc>=1").unwrap();
    let res = run_search(&cards, &q, 50, 0).unwrap();
    assert!(res.cards.iter().any(|c| c.name == "Lightning Bolt"));
    assert!(res.cards.iter().all(|c| c.oracle_text.to_lowercase().contains("damage")));

    let q = parse_search_query("cmc>=4 color:W").unwrap();
    let res = run_search(&cards, &q, 50, 0).unwrap();
    assert!(res.cards.iter().any(|c| c.name == "Sun Titan"));
    assert!(res.cards.iter().all(|c| c.cmc >= 4.0 && c.colors.iter().any(|x| x == "W")));

    let q = parse_search_query("draw").unwrap();
    let res = run_search(&cards, &q, 50, 0).unwrap();
    assert!(res.cards.iter().any(|c| c.name == "Opt"));
    assert!(res.cards.iter().all(|c| c.name.to_lowercase().contains("draw")
        || c.type_line.to_lowercase().contains("draw")
        || c.oracle_text.to_lowercase().contains("draw")));

    let q = parse_search_query("color:colorless identity:colorless").unwrap();
    let res = run_search(&cards, &q, 50, 0).unwrap();
    assert!(res.cards.iter().any(|c| c.name == "Sol Ring"));
    assert!(res.cards.iter().all(|c| c.colors.is_empty()));

    // Pagination boundaries.
    let q = parse_search_query("").unwrap();
    let page1 = run_search(&cards, &q, 2, 0).unwrap();
    let page2 = run_search(&cards, &q, 2, 2).unwrap();
    assert_eq!(page1.total, cards.len());
    assert_eq!(page1.cards.len(), 2);
    assert_ne!(page1.cards[0].name, page2.cards[0].name);
    assert!(run_search(&cards, &q, 0, 0).is_err());
    assert!(run_search(&cards, &q, 201, 0).is_err());

    assert!(parse_search_query("bogus:value").is_err());
    assert!(parse_search_query("name:\"unterminated").is_err());
    assert!(parse_search_query("cmc:abc").is_err());
    assert!(parse_search_query("cmc>=-1").is_err());
    assert!(parse_search_query("name:").is_err());
    assert!(parse_search_query("name:\"\"").is_err());
}

// ---------------------------------------------------------------------------
// P19-03 / P19-04: deck import/export formats
// ---------------------------------------------------------------------------

#[test]
fn p19_deck_import_export_formats_and_db() {
    assert_eq!(detect_deck_format(FIXTURE_DECK), "mtga");
    let parsed = parse_deck_text(FIXTURE_DECK, "auto").unwrap();
    let main: i64 = parsed.iter().filter(|l| l.board == "main").map(|l| l.qty).sum();
    let side: i64 = parsed.iter().filter(|l| l.board == "side").map(|l| l.qty).sum();
    assert_eq!(main, 46);
    assert_eq!(side, 4);
    let bolt = parsed.iter().find(|l| l.name == "Lightning Bolt").unwrap();
    assert_eq!(bolt.qty, 4);
    assert_eq!(bolt.set_code, "M10");
    assert_eq!(bolt.collector_number, "146");
    let sideburn = parsed.iter().find(|l| l.name == "Path to Exile").unwrap();
    assert_eq!(sideburn.board, "side");
    assert_eq!(sideburn.set_code, "MH2");

    // MTGA render/parse round-trip keeps printing metadata.
    let rendered_mtga = render_deck("mtga", &parsed).unwrap();
    assert!(rendered_mtga.contains("Lightning Bolt (M10) 146"));
    let reparsed = parse_deck_text(&rendered_mtga, "mtga").unwrap();
    assert_eq!(parsed.len(), reparsed.len());
    for l in &parsed {
        assert!(reparsed.iter().any(|r| r.name == l.name && r.set_code == l.set_code
            && r.collector_number == l.collector_number && r.qty == l.qty && r.board == l.board));
    }

    // MTGO text with SB: prefix and sections.
    let mtgo = "Deck\n4 Sol Ring\n2 Opt\nSB: 2 Shock\n";
    assert_eq!(detect_deck_format(mtgo), "mtgo");
    let m = parse_deck_text(mtgo, "auto").unwrap();
    assert_eq!(m.len(), 3);
    assert_eq!(m.iter().find(|l| l.name == "Shock").unwrap().board, "side");
    let m2 = parse_deck_text(&render_deck("mtgo", &m).unwrap(), "auto").unwrap();
    for l in &m {
        assert!(m2.iter().any(|r| r.name == l.name && r.qty == l.qty && r.board == l.board));
    }

    // Plain text with 4x, sections and commander.
    let plain = "4x Lightning Bolt\n1 Sol Ring\nCommander\n1 Ragavan, Nimble Pilferer\nSideboard\n2 Shock\n";
    let p = parse_deck_text(plain, "plain").unwrap();
    assert_eq!(p.len(), 4);
    assert_eq!(p.iter().find(|l| l.name == "Ragavan, Nimble Pilferer").unwrap().board, "commander");
    let p2 = parse_deck_text(&render_deck("plain", &p).unwrap(), "plain").unwrap();
    assert_eq!(p.len(), p2.len());
    for l in &p {
        assert!(p2.iter().any(|r| r.name == l.name && r.qty == l.qty && r.board == l.board));
    }

    // Moxfield CSV round-trip.
    let mox = "Count,Name,Set code,Collector number,Board\n4,Lightning Bolt,M10,146,main\n2,Opt,ELD,59,sideboard\n1,\"Sol Ring\",C21,263,main\n";
    assert_eq!(detect_deck_format(mox), "moxfield");
    let x = parse_deck_text(mox, "auto").unwrap();
    assert_eq!(x.len(), 3);
    assert_eq!(x.iter().find(|l| l.name == "Opt").unwrap().board, "side");
    let x2 = parse_deck_text(&render_deck("moxfield", &x).unwrap(), "moxfield").unwrap();
    assert_eq!(x.len(), x2.len());
    for l in &x {
        assert!(x2.iter().any(|r| r.name == l.name && r.qty == l.qty && r.board == l.board
            && r.set_code == l.set_code && r.collector_number == l.collector_number));
    }
    let plain_simple = parse_deck_text("3 Sol Ring\n", "plain").unwrap();
    assert_eq!(plain_simple.len(), 1);
    assert_eq!(detect_deck_format("3 Sol Ring\n"), "plain");

    assert!(parse_deck_text("oops not a deck\n", "plain").is_err());
    assert!(parse_deck_text("4 Bogus Card\n", "plain").is_ok(), "parser does not resolve names; importer does");
    assert!(parse_deck_text("4 Lightning Bolt (M10\n", "mtga").is_err());
    assert!(render_deck("bogus", &parsed).is_err());
    assert!(normalize_board("sideboard").unwrap() == "side");
    assert!(normalize_board("commander").unwrap() == "commander");
    assert!(normalize_board("maybeboard").is_err());

    // DB import + export + stats + legality.
    let (_tmp, conn, dir) = temp_store();
    let summary = import_deck_text(&conn, &dir, FIXTURE_DECK, "Fixture MTGA Deck", "auto", "constructed", "modern", None, "test:deck").unwrap();
    assert_eq!(summary["detected_format"], "mtga");
    assert_eq!(summary["total_cards"], 50);
    let deck_id = summary["deck_id"].as_i64().unwrap();
    let deck = deck_value(&conn, deck_id).unwrap();
    assert_eq!(deck["cards"].as_array().unwrap().len(), 13);
    assert_eq!(deck["stats"]["main_count"], 46);
    assert_eq!(deck["stats"]["sideboard_count"], 4);
    let content = deck_export_content(&conn, deck_id, "mtga").unwrap();
    assert!(content.contains("Lightning Bolt (M10) 146"));
    let legality = deck_legality_value(&conn, deck_id, "modern").unwrap();
    assert_eq!(legality["report"]["format"], "modern");
    let issues = legality["report"]["issues"].as_array().unwrap();
    assert!(issues.iter().any(|i| i["code"] == "banned" && i["card"] == "Lightning Bolt"));
    assert!(issues.iter().all(|i| i["code"] != "unknown_card"));

    assert!(import_deck_text(&conn, &dir, "4 Unknown Card\n", "bad", "plain", "constructed", "standard", None, "test:bad").is_err());
    assert!(import_deck_text(&conn, &dir, FIXTURE_DECK, "bad mode", "auto", "bogus", "standard", None, "test:bad").is_err());
    assert!(deck_value(&conn, 9999).is_err());
    assert!(deck_export_content(&conn, deck_id, "bogus").is_err());
    assert!(remove_deck_card(&conn, deck_id, "Lightning Bolt", "main").is_ok());
    assert!(remove_deck_card(&conn, deck_id, "Not In Deck", "main").is_err());
}

// ---------------------------------------------------------------------------
// P19-12: deck statistics / legality / curve
// ---------------------------------------------------------------------------

#[test]
fn p19_deck_stats_curve_and_legality() {
    let cards = fixture_cards();
    let lines = deck_lines_lookup(&cards, &[
        ("Lightning Bolt", "M10", 4, "main"),
        ("Shock", "M21", 4, "main"),
        ("Grizzly Bears", "M21", 4, "main"),
        ("Cultivate", "M21", 4, "main"),
        ("Island", "M21", 10, "main"),
        ("Return to Dust", "C21", 2, "side"),
    ]);
    let stats = compute_deck_stats(&lines, &cards).unwrap();
    assert_eq!(stats.main_count, 26);
    assert_eq!(stats.sideboard_count, 2);
    assert_eq!(stats.total_cards, 28);
    assert_eq!(stats.lands, 10);
    assert_eq!(stats.nonlands, 16);
    assert_eq!(stats.creatures, 4);
    assert_eq!(stats.spells, 12);
    assert_eq!(stats.average_cmc, 1.75);
    assert_eq!(stats.curve, vec![0, 8, 4, 4, 0, 0, 0, 0]);
    assert_eq!(stats.types.get("Land"), Some(&10));
    assert_eq!(stats.types.get("Instant"), Some(&8));
    assert_eq!(stats.types.get("Creature"), Some(&4));
    assert_eq!(stats.types.get("Sorcery"), Some(&4));
    assert_eq!(stats.colors.get("R"), Some(&8));
    assert_eq!(stats.colors.get("G"), Some(&8));
    assert_eq!(stats.unique_cards, 6, "sideboard card counts toward distinct names");

    // Curve 7+ bucket and empty deck behavior.
    let extra = deck_lines_lookup(&cards, &[("Sun Titan", "C21", 1, "main"), ("Teferi, Master of Time", "M21", 1, "main")]);
    let stats2 = compute_deck_stats(&extra, &cards).unwrap();
    assert_eq!(stats2.curve[6], 1);
    assert_eq!(stats2.curve[7], 0);
    let empty: Vec<DeckLine> = Vec::new();
    let stats0 = compute_deck_stats(&empty, &cards).unwrap();
    assert_eq!(stats0.total_cards, 0);
    assert_eq!(stats0.average_cmc, 0.0);
    let unknown = vec![DeckLine {
        name: "Missing Card".into(), set_code: "ZZZ".into(), collector_number: "1".into(),
        qty: 1, board: "main".into(), foil: false, etched: false, condition: "NM".into(),
    }];
    assert!(compute_deck_stats(&unknown, &cards).is_err());

    let formats = parse_formats_json(FIXTURE_FORMATS).unwrap();
    let standard = formats.iter().find(|f| f.name == "standard").unwrap();
    let modern = formats.iter().find(|f| f.name == "modern").unwrap();
    let commander = formats.iter().find(|f| f.name == "commander").unwrap();

    // Legal sample Standard deck: 20 spells + 40 basic lands, allowed sets only.
    let mut std_legal = deck_lines_lookup(&cards, &[
        ("Grizzly Bears", "M21", 4, "main"),
        ("Cultivate", "M21", 4, "main"),
        ("Divination", "M21", 4, "main"),
        ("Shock", "M21", 4, "main"),
        ("Opt", "ELD", 4, "main"),
        ("Island", "M21", 40, "main"),
    ]);
    let report = check_legality(standard, None, &std_legal, &cards);
    assert!(report.legal, "expected legal standard fixture deck: {:?}", report.issues);
    assert_eq!(report.main_count, 60);

    std_legal.push(line("Grizzly Bears", "M21", 1, "main"));
    let report = check_legality(standard, None, &std_legal, &cards);
    assert!(!report.legal);
    assert!(report.issues.iter().any(|i| i.code == "too_many_copies" && i.card.as_deref() == Some("Grizzly Bears")));
    std_legal.pop();

    std_legal.push(line("Lightning Bolt", "M10", 1, "main"));
    let report = check_legality(standard, None, &std_legal, &cards);
    assert!(report.issues.iter().any(|i| i.code == "not_in_format" && i.card.as_deref() == Some("Lightning Bolt")));
    std_legal.pop();

    std_legal.extend(deck_lines_lookup(&cards, &[("Return to Dust", "C21", 16, "side")]));
    let report = check_legality(standard, None, &std_legal, &cards);
    assert!(report.issues.iter().any(|i| i.code == "sideboard_size"));
    while std_legal.iter().any(|l| l.board == "side") {
        std_legal.pop();
    }

    // Modern fixture bans Lightning Bolt and allows M10.
    let modern_deck = deck_lines_lookup(&cards, &[
        ("Lightning Bolt", "M10", 4, "main"),
        ("Shock", "M21", 4, "main"),
        ("Island", "M21", 52, "main"),
    ]);
    let report = check_legality(modern, None, &modern_deck, &cards);
    assert!(!report.legal);
    assert!(report.issues.iter().any(|i| i.code == "banned" && i.card.as_deref() == Some("Lightning Bolt")));
    assert!(!report.issues.iter().any(|i| i.code == "not_in_format"));

    // Too few cards for the format.
    let small = deck_lines_lookup(&cards, &[("Shock", "M21", 4, "main")]);
    let report = check_legality(standard, None, &small, &cards);
    assert!(report.issues.iter().any(|i| i.code == "deck_size"));

    // Commander: 99 basics + 1 legendary commander, singleton/basic exemption/color identity.
    let mut cmd_deck = deck_lines_lookup(&cards, &[
        ("Ragavan, Nimble Pilferer", "MH2", 1, "commander"),
        ("Mountain", "M21", 99, "main"),
    ]);
    let report = check_legality(commander, Some("Ragavan, Nimble Pilferer"), &cmd_deck, &cards);
    assert!(report.legal, "basic land copies are exempt: {:?}", report.issues);
    assert_eq!(report.main_count, 99);
    assert_eq!(report.commander_count, 1);

    let mut dup_cmd = cmd_deck.clone();
    dup_cmd.push(line("Lightning Bolt", "M10", 2, "main"));
    // remove two mountains to keep size 100
    for l in dup_cmd.iter_mut().filter(|l| l.name == "Mountain") {
        l.qty -= 2;
    }
    let report = check_legality(commander, Some("Ragavan, Nimble Pilferer"), &dup_cmd, &cards);
    assert!(report.issues.iter().any(|i| i.code == "too_many_copies" && i.card.as_deref() == Some("Lightning Bolt")));

    let mut off_color = cmd_deck.clone();
    for l in off_color.iter_mut().filter(|l| l.name == "Mountain") {
        l.qty -= 1;
    }
    off_color.push(line("Opt", "ELD", 1, "main"));
    let report = check_legality(commander, Some("Ragavan, Nimble Pilferer"), &off_color, &cards);
    assert!(report.issues.iter().any(|i| i.code == "off_color_identity" && i.card.as_deref() == Some("Opt")));

    let no_cmdr: Vec<DeckLine> = cmd_deck.iter().filter(|l| l.board == "main").cloned().collect();
    let report = check_legality(commander, None, &no_cmdr, &cards);
    assert!(report.issues.iter().any(|i| i.code == "missing_commander"));
    assert!(report.issues.iter().any(|i| i.code == "deck_size"));

    cmd_deck.pop();
    let report = check_legality(commander, Some("Ragavan, Nimble Pilferer"), &cmd_deck, &cards);
    assert!(report.issues.iter().any(|i| i.code == "deck_size"));
}

// ---------------------------------------------------------------------------
// P19-05 / P19-06: price analysis dashboard and alerts
// ---------------------------------------------------------------------------

#[test]
fn p19_price_valuation_dashboard_and_alerts() {
    assert!(line_finish(false, false) == "normal");
    assert!(line_finish(true, false) == "foil");
    assert!(line_finish(true, true) == "etched");

    let prices = parse_price_csv(FIXTURE_PRICES).unwrap();
    assert_eq!(export_price_csv(&prices).lines().next().unwrap(), "card_name,set_code,vendor,finish,price_cents,currency");
    assert!(parse_price_csv("card_name,vendor,price_cents\nSol Ring,tcgplayer,-1\n").is_err());
    assert!(parse_price_csv("card_name,vendor,price_cents,finish\nSol Ring,tcgplayer,10,bogus\n").is_err());
    assert!(parse_price_csv("bad,header\n1,2\n").is_err());

    let lines = vec![
        PriceLine { name: "Sol Ring".into(), set_code: "C21".into(), quantity: 2, finish: "normal".into() },
        PriceLine { name: "Opt".into(), set_code: "ELD".into(), quantity: 1, finish: "normal".into() },
        PriceLine { name: "Sol Ring".into(), set_code: "C21".into(), quantity: 1, finish: "foil".into() },
        PriceLine { name: "Sol Ring".into(), set_code: "C21".into(), quantity: 1, finish: "etched".into() },
        PriceLine { name: "Ragavan, Nimble Pilferer".into(), set_code: "MH2".into(), quantity: 1, finish: "normal".into() },
    ];
    let val = price_valuation(&lines, &prices).unwrap();
    let tcg = val.by_vendor.iter().find(|v| v.vendor == "tcgplayer").unwrap();
    assert_eq!(tcg.currency, "USD");
    assert_eq!(tcg.total_cents, Some(7070));
    assert_eq!(tcg.missing.len(), 0);
    let ck = val.by_vendor.iter().find(|v| v.vendor == "cardkingdom").unwrap();
    assert_eq!(ck.total_cents, None, "missing foil/etched prices must not be zero-costed");
    assert!(ck.missing.iter().any(|m| m.name == "Sol Ring" && m.finish == "foil"));
    assert!(ck.missing.iter().any(|m| m.name == "Sol Ring" && m.finish == "etched"));
    assert_eq!(ck.priced_subtotal_cents, 530 + 21 + 5512);
    let cm = val.by_vendor.iter().find(|v| v.vendor == "cardmarket").unwrap();
    assert_eq!(cm.currency, "EUR");
    assert_eq!(cm.total_cents, None);
    assert!(cm.missing.iter().any(|m| m.name == "Ragavan, Nimble Pilferer"));
    assert!(cm.missing.iter().any(|m| m.finish == "etched"));

    let usd = val.cheapest_mix.iter().find(|m| m.currency == "USD").unwrap();
    assert_eq!(usd.total_cents, Some(7070));
    assert!(usd.lines.iter().all(|l| l.vendor == "tcgplayer"), "tcgplayer is cheapest for every USD line here");
    let eur = val.cheapest_mix.iter().find(|m| m.currency == "EUR").unwrap();
    assert_eq!(eur.total_cents, None);
    assert!(eur.missing.iter().any(|m| m.name == "Sol Ring" && m.finish == "etched"));

    let (_tmp, conn, dir) = temp_store();
    let summary = import_collection_text(&conn, &dir, FIXTURE_COLLECTION, "test:prices").unwrap();
    assert_eq!(summary["rows"], 6);
    let dash = dashboard_value(&conn).unwrap();
    assert_eq!(dash["object"], "price_analysis");
    let by_vendor = dash["collection"]["by_vendor"].as_array().unwrap();
    let tcg = by_vendor.iter().find(|v| v["vendor"].as_str() == Some("tcgplayer")).unwrap();
    // Fixture collection: Sol Ring normal 1 + foil 1, Bolt 4, Opt 2, Island 10, Brazen 1.
    // tcgplayer normal: 250 + 4*320 + 2*20 + 10*4 + 950 = 2560; foil Sol Ring 600 -> 3160.
    assert_eq!(tcg["total_cents"], 3160);
    assert_eq!(tcg["missing"].as_array().unwrap().len(), 0);
    let cm = by_vendor.iter().find(|v| v["vendor"].as_str() == Some("cardmarket")).unwrap();
    assert_eq!(cm["currency"], "EUR");
    assert!(cm["total_cents"].is_number(), "cardmarket fixture collection is fully priced in EUR");
    assert_eq!(cm["missing"].as_array().unwrap().len(), 0);

    // Alert crossing logic.
    assert_eq!(evaluate_alert_state("above", 100, None, false, 150).unwrap(), (true, true));
    assert_eq!(evaluate_alert_state("above", 100, Some(150), true, 160).unwrap(), (false, true));
    assert_eq!(evaluate_alert_state("above", 100, Some(160), true, 90).unwrap(), (false, false));
    assert_eq!(evaluate_alert_state("above", 100, Some(90), false, 101).unwrap(), (true, true));
    assert_eq!(evaluate_alert_state("below", 100, None, false, 90).unwrap(), (true, true));
    assert_eq!(evaluate_alert_state("below", 100, Some(90), true, 80).unwrap(), (false, true));
    assert!(evaluate_alert_state("sideways", 100, None, false, 50).is_err());

    let alert = create_alert(&conn, "Sol Ring", "C21", "tcgplayer", "above", 300).unwrap();
    let alert_id = alert["alert"]["id"].as_i64().unwrap();
    assert_eq!(alert["alert"]["triggered"], false);
    let ev = evaluate_alerts(&conn).unwrap();
    assert_eq!(ev["evaluated"], 1);
    assert_eq!(ev["fired"].as_array().unwrap().len(), 0);
    assert_eq!(ev["missing"].as_array().unwrap().len(), 0);
    let alerts = alerts_value(&conn).unwrap();
    assert_eq!(alerts["alerts"][0]["last_price_cents"], 250);

    set_price(&conn, "Sol Ring", "C21", "tcgplayer", 350, None, "normal").unwrap();
    let ev = evaluate_alerts(&conn).unwrap();
    assert_eq!(ev["fired"].as_array().unwrap().len(), 1);
    assert_eq!(ev["fired"][0]["id"], alert_id);
    assert_eq!(ev["fired"][0]["current_price_cents"], 350);

    let ev = evaluate_alerts(&conn).unwrap();
    assert_eq!(ev["fired"].as_array().unwrap().len(), 0, "must not refire while staying above");
    set_price(&conn, "Sol Ring", "C21", "tcgplayer", 400, None, "normal").unwrap();
    assert_eq!(evaluate_alerts(&conn).unwrap()["fired"].as_array().unwrap().len(), 0);
    set_price(&conn, "Sol Ring", "C21", "tcgplayer", 250, None, "normal").unwrap();
    let ev = evaluate_alerts(&conn).unwrap();
    assert_eq!(ev["fired"].as_array().unwrap().len(), 0);
    assert_eq!(alerts_value(&conn).unwrap()["alerts"][0]["triggered"], false, "re-armed below threshold");
    set_price(&conn, "Sol Ring", "C21", "tcgplayer", 320, None, "normal").unwrap();
    assert_eq!(evaluate_alerts(&conn).unwrap()["fired"].as_array().unwrap().len(), 1, "fires again after crossing back up");

    let below = create_alert(&conn, "Opt", "ELD", "tcgplayer", "below", 15).unwrap();
    assert_eq!(below["alert"]["direction"], "below");
    assert_eq!(evaluate_alerts(&conn).unwrap()["fired"].as_array().unwrap().len(), 0);
    set_price(&conn, "Opt", "ELD", "tcgplayer", 10, None, "normal").unwrap();
    let ev = evaluate_alerts(&conn).unwrap();
    assert_eq!(ev["fired"].as_array().unwrap().len(), 1);
    assert_eq!(ev["fired"][0]["direction"], "below");

    create_alert(&conn, "Sol Ring", "C21", "nonesuch", "above", 1).unwrap();
    let ev = evaluate_alerts(&conn).unwrap();
    assert_eq!(ev["missing"].as_array().unwrap().len(), 1);
    assert!(create_alert(&conn, "Sol Ring", "C21", "tcgplayer", "sideways", 1).is_err());
    assert!(create_alert(&conn, "Sol Ring", "C21", "tcgplayer", "above", -1).is_err());
}

// ---------------------------------------------------------------------------
// P19-13: sealed generator and builder
// ---------------------------------------------------------------------------

#[test]
fn p19_sealed_generator_and_builder() {
    let cards = fixture_cards();
    let pool = sealed_generate(&cards, "M21", "42", 6).unwrap();
    assert_eq!(pool.set_code, "M21");
    assert_eq!(pool.boosters.len(), 6);
    assert!(pool.boosters.iter().all(|b| b.len() == 15));
    assert_eq!(pool.total_cards, 90);
    assert_eq!(pool.cards.iter().map(|c| c.qty).sum::<i64>(), 90);
    assert!(pool.cards.iter().all(|c| c.set_code == "M21"));
    assert!(pool.boosters.iter().flatten().all(|c| c.set_code == "M21"));
    // Slot structure: 10 common + 3 uncommon + 1 rare/mythic + 1 land.
    for b in &pool.boosters {
        assert_eq!(b.len(), 15);
        // Slot order: 10 non-land commons, 3 uncommons, 1 rare/mythic, 1 land.
        assert!(b[0..10].iter().all(|c| c.rarity == "common"));
        assert!(b[10..13].iter().all(|c| c.rarity == "uncommon"));
        assert!(b[13].rarity == "rare" || b[13].rarity == "mythic");
        assert!(b[14].name == "Plains" || b[14].name == "Island" || b[14].name == "Swamp"
            || b[14].name == "Mountain" || b[14].name == "Forest");
    }
    let pool_same = sealed_generate(&cards, "M21", "42", 6).unwrap();
    assert_eq!(pool, pool_same, "same seed is deterministic");
    let pool_diff = sealed_generate(&cards, "M21", "43", 6).unwrap();
    assert_ne!(pool.boosters, pool_diff.boosters, "different seed differs");
    let pool_other_set = sealed_generate(&cards, "ELD", "42", 2).unwrap();
    assert_eq!(pool_other_set.total_cards, 30);
    assert!(pool_other_set.cards.iter().all(|c| c.set_code == "ELD"));

    // M10 has no land printings; the fixture fallback still fills 15 slots.
    let m10 = sealed_generate(&cards, "M10", "7", 1).unwrap();
    assert_eq!(m10.total_cards, 15);
    assert_eq!(m10.cards.iter().map(|c| c.qty).sum::<i64>(), 15);

    // Non-numeric seed strings are hashed deterministically.
    let s1 = sealed_generate(&cards, "M21", "alpha", 1).unwrap();
    let s2 = sealed_generate(&cards, "M21", "alpha", 1).unwrap();
    assert_eq!(s1, s2);
    assert_ne!(s1.seed, sealed_generate(&cards, "M21", "beta", 1).unwrap().seed);

    assert!(sealed_generate(&cards, "M21", "42", 0).is_err());
    assert!(sealed_generate(&cards, "M21", "42", 13).is_err());
    assert!(sealed_generate(&cards, "ZZZ", "42", 6).is_err());
    assert!(sealed_generate(&cards, " ", "42", 6).is_err());

    let plan = sealed_build_plan(&cards, "M21", "42", 6).unwrap();
    assert_eq!(plan.total_cards, 40);
    assert_eq!(plan.main.iter().map(|c| c.qty).sum::<i64>(), 40);
    assert!(plan.main.iter().all(|c| c.set_code == "M21"));
    let plan2 = sealed_build_plan(&cards, "M21", "42", 6).unwrap();
    assert_eq!(plan.main, plan2.main);
    let plan1 = sealed_build_plan(&cards, "M21", "42", 1).unwrap();
    assert_eq!(plan1.total_cards, 15);
    assert_eq!(plan1.main.iter().map(|c| c.qty).sum::<i64>(), 15);

    let (_tmp, conn, _dir) = temp_store();
    let v = create_sealed_deck(&conn, &plan, "Sealed test", "sealed", "42", "M21", 6).unwrap();
    let deck_id = v["deck_id"].as_i64().unwrap();
    let deck = deck_value(&conn, deck_id).unwrap();
    assert_eq!(deck["mode"], "sealed");
    assert_eq!(deck["format"], "sealed");
    assert_eq!(deck["stats"]["main_count"], 40);
}

// ---------------------------------------------------------------------------
// P19-09 / P19-14 / P19-08: providers, accounts, store, trades
// ---------------------------------------------------------------------------

#[test]
fn p19_providers_accounts_store_and_trades() {
    let cards = fixture_cards();
    let (_tmp, conn, dir) = temp_store();
    let providers = providers_value(&conn).unwrap();
    assert_eq!(providers["total"], 7);
    assert_eq!(providers["network"], "disabled");
    assert_eq!(providers["kinds"].as_array().unwrap().len(), 5);
    for kind in ["cards", "cache", "notifications", "shops", "dashboards"] {
        assert!(providers["providers"].as_array().unwrap().iter().any(|p| p["kind"] == kind && p["enabled"] == true));
    }

    let err = set_provider_enabled(&conn, "remote-scryfall", true).unwrap_err().to_string();
    assert!(err.starts_with("source_refused"), "{err}");
    assert!(set_provider_enabled(&conn, "nope", false).is_err());

    let cards_run = run_provider(&conn, &dir, "fixture-cards", None).unwrap();
    assert_eq!(cards_run["cards"], cards.len());
    let cache_run = run_provider(&conn, &dir, "fixture-cache", None).unwrap();
    assert_eq!(cache_run["sha256"], sha256_hex(FIXTURE_CARDS.as_bytes()));
    assert!(dir.join("cache/catalogue.json").exists());
    let notify = run_provider(&conn, &dir, "local-notifications", Some("test alert")).unwrap();
    assert!(notify["recorded_id"].as_i64().unwrap() >= 1);
    assert!(fs::read_to_string(dir.join("notifications.jsonl")).unwrap().contains("test alert"));
    assert!(run_provider(&conn, &dir, "local-notifications", None).is_err());
    let shop_run = run_provider(&conn, &dir, "fixture-shop", None).unwrap();
    assert_eq!(shop_run["action"], "shop_listings");
    let dash_run = run_provider(&conn, &dir, "fixture-dashboards", None).unwrap();
    assert_eq!(dash_run["action"], "dashboard");
    set_provider_enabled(&conn, "fixture-cache", false).unwrap();
    let err = run_provider(&conn, &dir, "fixture-cache", None).unwrap_err().to_string();
    assert!(err.starts_with("provider_disabled"), "{err}");

    // Accounts.
    let alice = create_account(&conn, "Alice", Some("Alice A")).unwrap();
    let alice_id = alice["account"]["id"].as_i64().unwrap();
    assert_eq!(alice["account"]["username"], "alice");
    assert_eq!(alice["account"]["display_name"], "Alice A");
    assert_eq!(alice["account"]["token"].as_str().unwrap().len(), 64);
    let bob = create_account(&conn, "bob", None).unwrap();
    let bob_id = bob["account"]["id"].as_i64().unwrap();
    assert_eq!(bob["account"]["display_name"], "bob");
    assert!(create_account(&conn, "alice", None).is_err());
    assert!(create_account(&conn, "x", None).is_err());
    assert!(create_account(&conn, "bad name", None).is_err());
    assert_eq!(accounts_value(&conn).unwrap()["total"], 2);

    // Trades.
    let offer = parse_trade_spec("Sol Ring:1, Opt:2").unwrap();
    let request = parse_trade_spec("Lightning Bolt:1").unwrap();
    let trade = create_trade(&conn, alice_id, bob_id, &offer, &request).unwrap();
    let trade_id = trade["id"].as_i64().unwrap();
    assert_eq!(trade["status"], "open");
    assert_eq!(trade["offer"][0]["name"], "Sol Ring");
    assert_eq!(trade["request"][0]["name"], "Lightning Bolt");
    assert!(create_trade(&conn, alice_id, alice_id, &offer, &request).is_err());
    assert!(create_trade(&conn, 9999, bob_id, &offer, &request).is_err());
    let unknown = vec![TradeLine { name: "Not A Card".into(), quantity: 1 }];
    assert!(create_trade(&conn, alice_id, bob_id, &unknown, &request).is_err());
    assert!(parse_trade_spec("").is_err());
    assert!(parse_trade_spec("Sol Ring").is_err());
    assert!(parse_trade_spec("Sol Ring:0").is_err());
    let accepted = set_trade_status(&conn, trade_id, "accepted").unwrap();
    assert_eq!(accepted["status"], "accepted");
    assert!(set_trade_status(&conn, trade_id, "rejected").is_err());
    assert_eq!(trades_value(&conn).unwrap()["total"], 1);

    // Store stock/listings/orders.
    let stock_id = insert_stock_item(&conn, "Sol Ring", "C21", "263", false, false, "NM", 2, Some(300)).unwrap();
    let unpriced_id = insert_stock_item(&conn, "Not In Catalogue", "ZZZ", "1", false, false, "NM", 1, None).unwrap();
    let listings = store_listings(&conn).unwrap();
    assert_eq!(listings["total"], 2);
    let sol = listings["listings"].as_array().unwrap().iter().find(|l| l["stock_id"] == stock_id).unwrap();
    assert_eq!(sol["price_cents"], 300);
    assert_eq!(sol["price_source"], "ask");
    let unpriced = listings["listings"].as_array().unwrap().iter().find(|l| l["stock_id"] == unpriced_id).unwrap();
    assert!(unpriced["price_cents"].is_null());
    assert_eq!(unpriced["price_source"], "unpriced");

    let order = create_store_order(&conn, alice_id, &[(stock_id, 1)]).unwrap();
    assert_eq!(order["total_cents"], 300);
    assert_eq!(order["currency"], "USD");
    assert_eq!(order["items"][0]["name"], "Sol Ring");
    assert_eq!(stock_value(&conn).unwrap()["items"][0]["quantity"], 1);
    assert!(create_store_order(&conn, alice_id, &[(stock_id, 5)]).is_err());
    let err = create_store_order(&conn, alice_id, &[(unpriced_id, 1)]).unwrap_err().to_string();
    assert!(err.starts_with("no_price"), "{err}");
    assert!(create_store_order(&conn, 9999, &[(stock_id, 1)]).is_err());
    let order2 = create_store_order(&conn, bob_id, &[(stock_id, 1)]).unwrap();
    assert_eq!(order2["total_cents"], 300);
    assert_eq!(stock_value(&conn).unwrap()["total_rows"], 1, "depleted stock row removed");
    let orders = orders_value(&conn, Some(alice_id)).unwrap();
    assert_eq!(orders["total"], 1);
    assert_eq!(orders_value(&conn, None).unwrap()["total"], 2);
}

// ---------------------------------------------------------------------------
// P19-15 / P19-16 / P19-07: embedded UI, single binary, snapshot/export
// ---------------------------------------------------------------------------

#[test]
fn p19_ui_assets_notice_and_single_binary_surface() {
    assert!(CrateAssets::iter().count() >= 3);
    let (mime, html_bytes) = port_ui::get("/").unwrap_or_else(|| {
        let asset = CrateAssets::get("index.html").unwrap();
        ("text/html".to_string(), asset.data.to_vec())
    });
    let html = String::from_utf8(CrateAssets::get("index.html").unwrap().data.to_vec()).unwrap();
    let _ = (mime, html_bytes);
    assert!(html.contains("P19 MTG Desktop Companion"));
    assert!(html.contains("<form"));
    assert!(html.contains("<label"));
    assert!(html.contains("aria-"));
    assert!(html.contains("Skip to main content"));
    assert!(html.contains("/app.js") && html.contains("/style.css"));
    assert!(html.contains("Keyboard workflow"));
    assert!(!html.contains("http://") && !html.contains("https://"));
    let js = String::from_utf8(CrateAssets::get("app.js").unwrap().data.to_vec()).unwrap();
    for token in ["/api/search", "/api/collection", "/api/decks", "/api/dashboard", "keydown", "Escape", "/api/trades", "/api/providers"] {
        assert!(js.contains(token), "app.js missing {token}");
    }
    assert!(!js.contains("http://") && !js.contains("https://"));
    let css = String::from_utf8(CrateAssets::get("style.css").unwrap().data.to_vec()).unwrap();
    assert!(css.contains("focus-visible"));
    assert!(css.contains("skip-link"));
    assert!(!css.contains("http://") && !css.contains("https://"));
    assert!(NOTICE_TEXT.contains("clean-room"));
    assert!(NOTICE_TEXT.contains("synthetic"));
    assert!(NOTICE_TEXT.contains("No scraping") || NOTICE_TEXT.contains("no scraping"));
    assert!(NOTICE_TEXT.contains("blocked"));
    assert!(NOTICE_TEXT.contains("GPL-3.0-only"));
}

#[test]
fn p19_ui_page_shell_navigation_and_stat_cards() {
    let raw = String::from_utf8(CrateAssets::get("index.html").unwrap().data.to_vec()).unwrap();
    assert!(raw.contains("data-page=\"%PAGE%\""));
    assert!(raw.contains("%PAGE_TITLE%"));
    assert!(raw.contains("<aside class=\"sidenav\""));
    assert!(raw.contains("id=\"sidenav-toggle\""));
    assert!(raw.contains("id=\"global-search-form\""));
    assert!(raw.contains("<h1 class=\"page-title\""));
    assert!(raw.contains("STOCKS") && raw.contains("DECKS") && raw.contains("WEBSHOP") && raw.contains("ADMINISTRATION"));
    assert!(!raw.contains("http://") && !raw.contains("https://"));

    // Every page key rendered by the server has a matching section in the template.
    let mut seen_pages = BTreeSet::new();
    for (path, page, title, nav) in UI_PAGES {
        let html = render_ui_page(path).unwrap_or_else(|| panic!("no page for {path}"));
        assert!(!html.contains("%PAGE%") && !html.contains("%PAGE_TITLE%"), "{path} left placeholders");
        assert!(html.contains(&format!("data-page=\"{page}\"")), "{path} body data-page {page}");
        assert!(html.contains(&format!("<span class=\"crumb-current\">{title}</span>")), "{path} breadcrumb title");
        assert!(html.contains(&format!("<h1 class=\"page-title\" id=\"page-title\">{title}</h1>")), "{path} h1 title");
        assert_eq!(html.matches("data-active=\"true\"").count(), 1, "{path} must mark one active nav link");
        assert!(
            html.contains(&format!("data-nav=\"{nav}\" data-active=\"true\" aria-current=\"page\"")),
            "{path} active nav {nav}"
        );
        assert_eq!(html.matches("<h1").count(), 1, "{path} must have exactly one h1");
        assert!(html.contains("<main id=\"main\""), "{path} main landmark");
        assert!(html.contains("Skip to main content"), "{path} skip link");
        assert!(!html.contains("http://") && !html.contains("https://"), "{path} has external URL");
        assert!(raw.contains(&format!("data-page=\"{page}\"")), "template missing section for page {page}");
        seen_pages.insert(page);
    }
    assert_eq!(seen_pages.len(), 8);
    assert_eq!(seen_pages, BTreeSet::from([
        "admin", "collection", "decks", "prices", "search", "stock", "trades", "wishlist"
    ]));
    assert!(ui_page_meta("/decks/").is_some(), "trailing slash normalised");
    assert!(ui_page_meta("/nope").is_none(), "unknown page path is not a shell page");

    // The decks page shows the deck builder and the sealed generator together.
    let decks_html = render_ui_page("/decks").unwrap();
    assert!(decks_html.matches("data-page=\"decks\"").count() >= 3);
    // Collection page carries the four KPI stat cards.
    let collection_html = render_ui_page("/collection").unwrap();
    for stat in ["id=\"stat-rows\"", "id=\"stat-copies\"", "id=\"stat-foil\"", "id=\"stat-value\""] {
        assert!(collection_html.contains(stat), "collection KPI missing {stat}");
    }
    let stock_html = render_ui_page("/stock").unwrap();
    for stat in ["id=\"stock-stat-cards\"", "id=\"stock-stat-foil\"", "id=\"stock-stat-value\""] {
        assert!(stock_html.contains(stat), "stock KPI missing {stat}");
    }
    // Shop renders the trades/store page with the Shop nav item active.
    let shop_html = render_ui_page("/shop").unwrap();
    assert!(shop_html.contains("<h1 class=\"page-title\" id=\"page-title\">Shop</h1>"));
    assert!(shop_html.contains("data-nav=\"shop\" data-active=\"true\""));

    // Sidebar page-visibility rule and data-table helpers are present in the assets.
    let css = String::from_utf8(CrateAssets::get("style.css").unwrap().data.to_vec()).unwrap();
    assert!(css.contains("body[data-page] [data-page]"));
    assert!(css.contains(".sidenav") && css.contains("@media (max-width: 991px)"));
    let js = String::from_utf8(CrateAssets::get("app.js").unwrap().data.to_vec()).unwrap();
    for token in ["dt-filter", "dt-length", "dt-prev", "dt-next", "no data available", "stat-rows", "stat-value", "global-search", "nav-open", "GOTO"] {
        assert!(js.to_lowercase().contains(&token.to_lowercase()), "app.js missing {token}");
    }
}

#[test]
fn p19_fixture_integrity_and_snapshot() {
    let cards = fixture_cards();
    assert_eq!(cards.len(), 33);
    let sets: BTreeSet<&str> = cards.iter().map(|c| c.set_code.as_str()).collect();
    assert_eq!(sets, BTreeSet::from(["C21", "ELD", "M10", "M21", "MH2"]));
    for c in &cards {
        assert!(!c.name.is_empty() && !c.set_code.is_empty() && !c.type_line.is_empty());
    }
    let formats = parse_formats_json(FIXTURE_FORMATS).unwrap();
    assert_eq!(formats.len(), 3);
    assert!(formats.iter().any(|f| f.name == "commander" && f.singleton && f.require_commander));
    let providers = parse_providers_json(FIXTURE_PROVIDERS).unwrap();
    assert_eq!(providers.len(), 7);
    assert_eq!(providers.iter().filter(|p| p.permission_mode == "disabled").count(), 2);
    assert!(parse_providers_json("{\"schema\":\"x\",\"attribution\":\"y\",\"providers\":[{\"id\":\"a\",\"kind\":\"bogus\",\"name\":\"n\",\"permission_mode\":\"fixture\"}]}").is_err());
    assert!(parse_cards_json("{\"schema\":\"x\",\"attribution\":\"y\",\"cards\":[]}").is_err());
    assert!(parse_formats_json("{\"schema\":\"x\",\"attribution\":\"y\",\"formats\":[]}").is_err());
    let prices = parse_price_csv(FIXTURE_PRICES).unwrap();
    assert!(prices.iter().any(|p| p.vendor == "tcgplayer" && p.currency == "USD"));
    assert!(prices.iter().any(|p| p.vendor == "cardmarket" && p.currency == "EUR"));
    assert!(prices.iter().any(|p| p.finish == "foil"));
    assert!(prices.iter().any(|p| p.finish == "etched"));

    let (_tmp, conn, dir) = temp_store();
    let baseline = stats_value(&conn).unwrap();
    assert_eq!(baseline["cards"], 33);
    assert_eq!(baseline["prices"], prices.len());
    assert_eq!(baseline["formats"], 3);
    assert_eq!(baseline["providers"], 7);
    assert_eq!(baseline["routes"], ROUTE_COUNT);
    assert_eq!(baseline["fixture_sha256"], sha256_hex(FIXTURE_CARDS.as_bytes()));

    // Global --export snapshot file.
    let snap_path = dir.join("snapshot.json");
    let meta = export_snapshot_file(&conn, &snap_path).unwrap();
    assert_eq!(meta["object"], "snapshot_export");
    let snap: Value = serde_json::from_str(&fs::read_to_string(&snap_path).unwrap()).unwrap();
    assert_eq!(snap["schema"], "port-p19-mtgdesktopcompanion.snapshot.v1");
    assert_eq!(snap["cards"].as_array().unwrap().len(), 33);
    assert_eq!(snap["providers"].as_array().unwrap().len(), 7);

    // SQLite + data directory permissions.
    assert_eq!(fs::metadata(dir.join("port.sqlite3")).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
    assert_eq!(fs::metadata(dir.join("provenance.jsonl")).unwrap().permissions().mode() & 0o777, 0o600);

    // Set/card helpers.
    let card = card_value(&conn, "sol ring", Some("C21")).unwrap();
    assert_eq!(card["card"]["name"], "Sol Ring");
    assert!(card["prices"].as_array().unwrap().len() >= 3);
    assert!(card_value(&conn, "No Such Card", None).is_err());
    let sets = sets_value(&conn).unwrap();
    assert_eq!(sets["total"], 5);
    let formats_v = formats_value(&conn).unwrap();
    assert_eq!(formats_v["total"], 3);

    // Store helper errors and format lookup.
    assert!(find_format(&conn, "bogus").is_err());
    assert_eq!(find_format(&conn, "standard").unwrap().name, "standard");
    assert_eq!(fixture_formats_db(&conn).len(), 3);
}
