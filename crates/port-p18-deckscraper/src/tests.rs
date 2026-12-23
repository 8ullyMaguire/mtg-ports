use super::*;
use crate::batch::{self, BatchConfig};
use crate::core;
use crate::core::{
    compute_hit, empty_collection_summary, PriceBook, ReverseHit, ReverseResult,
    COLLECTION_FORMATS,
};
use std::collections::BTreeMap;

fn fixture_corpus() -> Corpus {
    parse_corpus(FIXTURE_CORPUS).unwrap()
}

fn fixture_collection() -> CollectionSummary {
    parse_collection_csv(FIXTURE_COLLECTION, "auto").unwrap()
}

fn base_opts() -> ReverseOptions {
    ReverseOptions::default()
}

fn decks_opts() -> ReverseOptions {
    ReverseOptions {
        kind: "decks".to_string(),
        ..Default::default()
    }
}

fn find_deck<'a>(res: &'a ReverseResult, name: &str) -> &'a ReverseHit {
    res.decks
        .iter()
        .find(|h| h.name == name)
        .unwrap_or_else(|| panic!("deck `{name}` missing from {:?}", res.decks.iter().map(|h| &h.name).collect::<Vec<_>>()))
}

fn temp_store() -> (tempfile::TempDir, Connection, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_path_buf();
    let conn = open_db(&dir, &[MIGRATION]).unwrap();
    (tmp, conn, dir)
}

fn default_reverse_args() -> ReverseArgs {
    ReverseArgs {
        own: None,
        collection_id: None,
        collection_format: "auto".into(),
        min_owned_pct: 0.0,
        max_missing: None,
        budget_cents: None,
        price_cap_cents: None,
        commander: None,
        kind: "all".into(),
        cube_visibility: "public_owned".into(),
        include_average: false,
        min_inclusion: 0.5,
        format: None,
        out: None,
    }
}

// ---------------------------------------------------------------------------
// Row 1: collection CSV input shapes
// ---------------------------------------------------------------------------

#[test]
fn p18_collection_csv_shapes() {
    let mox = fixture_collection();
    assert_eq!(mox.format, "moxfield");
    assert_eq!(mox.lines, 7);
    assert_eq!(mox.unique_cards, 7);
    assert_eq!(mox.total_copies, 8);
    assert_eq!(mox.counts.get("sol ring"), Some(&1));
    assert_eq!(mox.counts.get("cultivate"), Some(&2));

    let deckbox = "\"Count\",\"Tradelist Count\",\"Name\",\"Edition\",\"Card Number\",\"Condition\",\"Foil\"\n1,0,\"Sol Ring\",\"C21\",\"263\",\"Near Mint\",\"false\"\n2,0,\"Cultivate\",\"M21\",\"176\",\"Near Mint\",\"false\"\n";
    let s = parse_collection_csv(deckbox, "auto").unwrap();
    assert_eq!(s.format, "deckbox");
    assert_eq!(s.unique_cards, 2);
    assert_eq!(s.total_copies, 3);
    assert_eq!(s.counts.get("cultivate"), Some(&2));

    let deckstats = "Quantity,Name,Set,Collector Number,Foil,Rarity\n1,Sol Ring,C21,263,false,Uncommon\n2,Arcane Signet,ELD,331,false,Common\n";
    let s = parse_collection_csv(deckstats, "auto").unwrap();
    assert_eq!(s.format, "deckstats");
    assert_eq!(s.total_copies, 3);
    assert_eq!(s.counts.get("sol ring"), Some(&1));

    let manabox = "Name,Set code,Set name,Collector number,Foil,Rarity,Quantity,ManaBox ID,Scryfall ID,Purchase price,Misprint,Altered,Condition,Language,Purchase price currency\nSol Ring,C21,Commander 2021,263,false,Uncommon,1,MB1,SF1,1.50,false,false,Near Mint,English,USD\nOpt,ELD,Throne of Eldraine,46,false,Common,4,MB2,SF2,0.10,false,false,Near Mint,English,USD\n";
    let s = parse_collection_csv(manabox, "auto").unwrap();
    assert_eq!(s.format, "manabox");
    assert_eq!(s.unique_cards, 2);
    assert_eq!(s.total_copies, 5);
    assert_eq!(s.counts.get("opt"), Some(&4));

    let goldfish = "Count,Name,Set Code,Collector Number,Foil\n1,Sol Ring,C21,263,false\n3,Shock,M21,168,false\n";
    let s = parse_collection_csv(goldfish, "auto").unwrap();
    assert_eq!(s.format, "mtggoldfish");
    assert_eq!(s.total_copies, 4);
    assert_eq!(s.counts.get("shock"), Some(&3));

    let tappedout = "Qty,Name,Edition,Collector Number,Foil\n2,Sol Ring,C21,263,false\n";
    let s = parse_collection_csv(tappedout, "auto").unwrap();
    assert_eq!(s.format, "tappedout");
    assert_eq!(s.total_copies, 2);

    let generic_under = "Quantity,card_name,set_code,collector_number\n3,Lightning Bolt,M10,146\n";
    let s = parse_collection_csv(generic_under, "auto").unwrap();
    assert_eq!(s.format, "generic");
    assert_eq!(s.counts.get("lightning bolt"), Some(&3));

    let generic_amount = "Amount,Card\n2,Shock\n4,Opt\n";
    let s = parse_collection_csv(generic_amount, "auto").unwrap();
    assert_eq!(s.format, "generic");
    assert_eq!(s.counts.get("shock"), Some(&2));
    assert_eq!(s.counts.get("opt"), Some(&4));

    let plain = "4 Opt\n2x Shock\nSol Ring 1\n";
    let s = parse_collection_csv(plain, "auto").unwrap();
    assert_eq!(s.format, "generic");
    assert_eq!(s.unique_cards, 3);
    assert_eq!(s.total_copies, 7);

    let dupes = "Count,Name\n2,Opt\n# comment line\n3,opt\n";
    let s = parse_collection_csv(dupes, "auto").unwrap();
    assert_eq!(s.lines, 2);
    assert_eq!(s.unique_cards, 1);
    assert_eq!(s.counts.get("opt"), Some(&5));

    let explicit = parse_collection_csv(FIXTURE_COLLECTION, "moxfield").unwrap();
    assert_eq!(explicit.format, "moxfield");
    assert!(parse_collection_csv(FIXTURE_COLLECTION, "bogus").is_err());
    assert!(parse_collection_csv("", "auto").is_err());
    assert!(parse_collection_csv("Count,Name\n0,Opt\n", "auto").is_err());
    for f in COLLECTION_FORMATS {
        assert!(!f.is_empty());
    }
}

// ---------------------------------------------------------------------------
// Row 2: candidate deck/cube corpus input
// ---------------------------------------------------------------------------

#[test]
fn p18_corpus_input_and_store() {
    let corpus = fixture_corpus();
    assert_eq!(corpus.decks.len(), 5);
    assert_eq!(corpus.cubes.len(), 3);
    assert_eq!(corpus.decks[0].cards.len(), 6);
    assert_eq!(corpus.cubes[0].visibility, "public");

    assert!(parse_corpus(r#"{"schema":"wrong","decks":[{"id":"d","name":"D","cards":[{"name":"Opt","qty":1}]}]}"#).is_err());
    assert!(parse_corpus(r#"{"schema":"port-p18-deckscraper.corpus.v1","decks":[{"id":"d","name":"D","cards":[{"name":"Opt","qty":0}]}]}"#).is_err());
    assert!(parse_corpus(r#"{"schema":"port-p18-deckscraper.corpus.v1","decks":[{"id":"d","name":"D","cards":[]}]}"#).is_err());
    assert!(parse_corpus(r#"{"schema":"port-p18-deckscraper.corpus.v1","decks":[{"id":"d","name":"D","cards":[{"name":"Opt","qty":1}]},{"id":"d","name":"E","cards":[{"name":"Opt","qty":1}]}]}"#).is_err());
    assert!(parse_corpus(r#"{"schema":"port-p18-deckscraper.corpus.v1","cubes":[{"id":"c","name":"C","visibility":"hidden","cards":[{"name":"Opt","qty":1}]}]}"#).is_err());

    let (_tmp, conn, dir) = temp_store();
    seed_if_empty(&conn, &dir).unwrap();
    let loaded = load_corpus(&conn).unwrap();
    assert_eq!(loaded.decks.len(), 5);
    assert_eq!(loaded.cubes.len(), 3);
    assert_eq!(loaded.prices.len(), 13);
    let prov = read_provenance(&dir);
    assert!(prov.iter().any(|r| r.get("source").and_then(|s| s.as_str()) == Some("embedded:fixtures/corpus.json")));
    assert_eq!(
        prov.iter()
            .find(|r| r.get("source").and_then(|s| s.as_str()) == Some("embedded:fixtures/corpus.json"))
            .unwrap()["sha256"],
        sha256_hex(FIXTURE_CORPUS.as_bytes())
    );

    // Export snapshot re-validates and imports as a user corpus with provenance.
    let snapshot = corpus_snapshot(&conn).unwrap();
    let snapshot_raw = serde_json::to_string(&snapshot).unwrap();
    parse_corpus(&snapshot_raw).unwrap();
    let out = dir.join("export.json");
    let exported = export_corpus_file(&conn, &out).unwrap();
    assert_eq!(exported["exported"]["decks"], 5);
    assert!(out.exists());

    let custom = json!({
        "schema": core::CORPUS_SCHEMA,
        "attribution": "user supplied test corpus",
        "prices": {"Opt": [{"set": "ELD", "price_cents": 10}]},
        "decks": [{
            "id": "u-deck",
            "name": "User Deck",
            "commander": "Krenko, Mob Boss",
            "source": "user",
            "cards": [{"name": "Opt", "qty": 2}, {"name": "Mountain", "qty": 5}]
        }],
        "cubes": []
    });
    let raw = serde_json::to_string(&custom).unwrap();
    let (summary, _c, decks, cubes, prices) =
        import_corpus_text(&conn, &dir, &raw, "file:custom.json").unwrap();
    assert_eq!(summary["object"], "corpus_import");
    assert_eq!((decks, cubes, prices), (1, 0, 1));
    assert_eq!(load_corpus(&conn).unwrap().decks.len(), 6);
    assert!(read_provenance(&dir)
        .iter()
        .any(|r| r.get("source").and_then(|s| s.as_str()) == Some("file:custom.json")));

    // Invalid corpus import fails and leaves stored corpus unchanged.
    assert!(import_corpus_text(&conn, &dir, r#"{"schema":"bad"}"#, "file:bad.json").is_err());
    assert_eq!(load_corpus(&conn).unwrap().decks.len(), 6);
    assert_eq!(decks_value(&conn).unwrap()["total"], 6);
    assert_eq!(cubes_value(&conn).unwrap()["total"], 3);
}

// ---------------------------------------------------------------------------
// Rows 3 & 4: ownership percentage, missing count, basic exclusion/report
// ---------------------------------------------------------------------------

#[test]
fn p18_ownership_percentage_and_basics() {
    let corpus = fixture_corpus();
    let collection = fixture_collection();
    let res = reverse_search(&corpus, &collection, &decks_opts()).unwrap();

    let one = find_deck(&res, "Atraxa Sample One");
    assert_eq!(one.required, 4);
    assert_eq!(one.owned_required, 4);
    assert_eq!(one.owned_pct, 100.0);
    assert_eq!(one.missing, 0);
    assert_eq!(one.basics_excluded, 4);
    assert_eq!(one.cards_total, 8);
    assert!(one.complete);
    assert_eq!(one.total_cents, Some(0));
    assert_eq!(one.total_usd.as_deref(), Some("0.00"));

    let two = find_deck(&res, "Atraxa Sample Two");
    assert_eq!(two.required, 4);
    assert_eq!(two.owned_required, 3);
    assert_eq!(two.owned_pct, 75.0);
    assert_eq!(two.missing, 1);
    assert_eq!(two.basics_excluded, 2);
    assert!(!two.complete);
    assert_eq!(two.total_cents, Some(75));
    assert_eq!(two.total_usd.as_deref(), Some("0.75"));
    let swords = two.lines.iter().find(|l| l.name == "Swords to Plowshares").unwrap();
    assert_eq!(swords.owned, 0);
    assert_eq!(swords.missing, 1);
    assert_eq!(swords.unit_cents, Some(75));

    let k1 = find_deck(&res, "Krenko Sample One");
    assert_eq!(k1.required, 5);
    assert_eq!(k1.owned_required, 3);
    assert_eq!(k1.owned_pct, 60.0);
    assert_eq!(k1.missing, 2);
    assert_eq!(k1.basics_excluded, 20);
    assert_eq!(k1.cards_total, 25);
    assert_eq!(k1.total_cents, Some(850));
    assert_eq!(k1.total_usd.as_deref(), Some("8.50"));
    assert!(k1.unpriced.is_empty());

    let unpriced = find_deck(&res, "Krenko Unpriced Sample");
    assert_eq!(unpriced.required, 10);
    assert_eq!(unpriced.owned_required, 3);
    assert_eq!(unpriced.owned_pct, 30.0);
    assert_eq!(unpriced.missing, 7);
    assert_eq!(unpriced.basics_excluded, 18);
    assert!(!unpriced.priced);
    assert_eq!(unpriced.total_cents, None);
    assert_eq!(unpriced.total_usd, None);
    assert_eq!(unpriced.unpriced, vec!["Mana Crypt".to_string()]);
    let crypt = unpriced.lines.iter().find(|l| l.name == "Mana Crypt").unwrap();
    assert!(crypt.unpriced);
    assert_eq!(crypt.cost_cents, None);

    // Direct 1/3 rounding check (one decimal, half-up).
    let mut owned = BTreeMap::new();
    owned.insert("opt".to_string(), 1);
    let cards = vec![CardEntry { name: "Opt".into(), qty: 3 }];
    let hit = compute_hit(
        "x",
        "x",
        None,
        None,
        &cards,
        &owned,
        &PriceBook::from_map(&BTreeMap::new()),
        None,
    );
    assert_eq!(hit.owned_pct, 33.3);
}

// ---------------------------------------------------------------------------
// Row 5: minimum ownership threshold
// ---------------------------------------------------------------------------

#[test]
fn p18_threshold_boundary_and_rounding() {
    let corpus = fixture_corpus();
    let collection = fixture_collection();
    let opts = ReverseOptions {
        min_owned_pct: 80.0,
        kind: "decks".into(),
        ..Default::default()
    };
    let res = reverse_search(&corpus, &collection, &opts).unwrap();
    assert_eq!(res.decks.len(), 2);
    assert_eq!(res.decks[0].name, "Atraxa Sample One");
    assert_eq!(res.decks[1].name, "Krenko Sample Two");
    assert_eq!(res.decks[1].owned_pct, 80.0);

    let strict = ReverseOptions {
        min_owned_pct: 80.1,
        kind: "decks".into(),
        ..Default::default()
    };
    let res = reverse_search(&corpus, &collection, &strict).unwrap();
    assert_eq!(res.decks.len(), 1);
    assert_eq!(res.decks[0].name, "Atraxa Sample One");

    let boundary = ReverseOptions {
        min_owned_pct: 75.0,
        kind: "decks".into(),
        ..Default::default()
    };
    let res = reverse_search(&corpus, &collection, &boundary).unwrap();
    assert!(res.decks.iter().any(|h| h.name == "Atraxa Sample Two"));
    assert_eq!(res.decks.len(), 3);
}

// ---------------------------------------------------------------------------
// Row 6: maximum missing / budget filters
// ---------------------------------------------------------------------------

#[test]
fn p18_max_missing_and_budget_filters() {
    let corpus = fixture_corpus();
    let collection = fixture_collection();

    let max_missing = ReverseOptions {
        max_missing: Some(1),
        kind: "decks".into(),
        ..Default::default()
    };
    let res = reverse_search(&corpus, &collection, &max_missing).unwrap();
    let names: Vec<&str> = res.decks.iter().map(|h| h.name.as_str()).collect();
    assert_eq!(res.decks.len(), 3, "{names:?}");
    assert!(names.contains(&"Atraxa Sample One"));
    assert!(names.contains(&"Atraxa Sample Two"));
    assert!(names.contains(&"Krenko Sample Two"));
    assert!(!names.contains(&"Krenko Sample One"));

    let budget = ReverseOptions {
        budget_cents: Some(800),
        kind: "decks".into(),
        ..Default::default()
    };
    let res = reverse_search(&corpus, &collection, &budget).unwrap();
    let names: Vec<&str> = res.decks.iter().map(|h| h.name.as_str()).collect();
    assert_eq!(res.decks.len(), 3, "{names:?}");
    assert!(names.contains(&"Krenko Sample Two"));
    assert!(!names.contains(&"Krenko Sample One"));
    assert!(!names.contains(&"Krenko Unpriced Sample"));

    let tight = ReverseOptions {
        budget_cents: Some(799),
        kind: "decks".into(),
        ..Default::default()
    };
    let res = reverse_search(&corpus, &collection, &tight).unwrap();
    assert_eq!(res.decks.len(), 2);
    assert!(!res.decks.iter().any(|h| h.name == "Krenko Sample Two"));

    let cap = ReverseOptions {
        price_cap_cents: Some(100),
        kind: "decks".into(),
        ..Default::default()
    };
    let res = reverse_search(&corpus, &collection, &cap).unwrap();
    let k2 = find_deck(&res, "Krenko Sample Two");
    assert!(!k2.priced);
    assert_eq!(k2.total_cents, None);
    assert_eq!(k2.unpriced, vec!["Goblin Guide".to_string()]);

    // Invalid filter values are rejected.
    assert!(reverse_search(&corpus, &collection, &ReverseOptions { min_owned_pct: 100.1, ..Default::default() }).is_err());
    assert!(reverse_search(&corpus, &collection, &ReverseOptions { kind: "bogus".into(), ..Default::default() }).is_err());
    assert!(reverse_search(&corpus, &collection, &ReverseOptions { cube_visibility: "hidden".into(), ..Default::default() }).is_err());
    assert!(reverse_search(&corpus, &collection, &ReverseOptions { min_inclusion: 2.0, ..Default::default() }).is_err());
}

// ---------------------------------------------------------------------------
// Row 7: optional commander filter
// ---------------------------------------------------------------------------

#[test]
fn p18_commander_filter_and_sort() {
    let corpus = fixture_corpus();
    let collection = fixture_collection();
    let opts = ReverseOptions {
        commander: Some("krenko, mob boss".into()),
        kind: "decks".into(),
        ..Default::default()
    };
    let res = reverse_search(&corpus, &collection, &opts).unwrap();
    let names: Vec<&str> = res.decks.iter().map(|h| h.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "Krenko Sample Two",
            "Krenko Sample One",
            "Krenko Unpriced Sample"
        ]
    );
    assert!(res.decks.iter().all(|h| h.commander.as_deref() == Some("Krenko, Mob Boss")));

    let partial = ReverseOptions {
        commander: Some("Krenko".into()),
        kind: "decks".into(),
        ..Default::default()
    };
    assert!(reverse_search(&corpus, &collection, &partial).unwrap().decks.is_empty());

    // Tie-break: owned_pct DESC, missing ASC, cost ASC, hash ASC.
    let raw = r#"{
      "schema":"port-p18-deckscraper.corpus.v1",
      "prices":{"Opt":[{"set":"ELD","price_cents":10}],"Shock":[{"set":"M21","price_cents":25}]},
      "decks":[
        {"id":"deck-b","name":"Deck B","commander":"Cmd","cards":[{"name":"Shock","qty":2}]},
        {"id":"deck-a","name":"Deck A","commander":"Cmd","cards":[{"name":"Opt","qty":2}]}
      ],
      "cubes":[]
    }"#;
    let tie = parse_corpus(raw).unwrap();
    let coll = parse_collection_csv("Count,Name\n1,Opt\n1,Shock\n", "auto").unwrap();
    let res = reverse_search(&tie, &coll, &decks_opts()).unwrap();
    assert_eq!(res.decks[0].name, "Deck A");
    assert_eq!(res.decks[1].name, "Deck B");
    assert_eq!(res.decks[0].owned_pct, res.decks[1].owned_pct);
    assert_eq!(res.decks[0].missing, res.decks[1].missing);
}

// ---------------------------------------------------------------------------
// Row 8: `_average` ownership outputs
// ---------------------------------------------------------------------------

#[test]
fn p18_average_outputs() {
    let corpus = fixture_corpus();
    let collection = fixture_collection();
    let opts = ReverseOptions {
        include_average: true,
        kind: "decks".into(),
        ..Default::default()
    };
    let res = reverse_search(&corpus, &collection, &opts).unwrap();
    assert_eq!(res.averages.len(), 2);
    let atraxa = &res.averages[0];
    assert_eq!(atraxa.commander, "Atraxa, Praetors' Voice");
    assert_eq!(atraxa.deck_count, 2);
    assert_eq!(atraxa.required, 5);
    assert_eq!(atraxa.owned_required, 4);
    assert_eq!(atraxa.owned_pct, 80.0);
    assert_eq!(atraxa.missing, 1);
    assert_eq!(atraxa.basics_excluded, 4);
    assert_eq!(atraxa.total_cents, Some(75));
    assert_eq!(atraxa.cards.len(), 7);
    let forest = atraxa.cards.iter().find(|c| c.name == "Forest").unwrap();
    assert_eq!(forest.qty, 2);
    assert_eq!(forest.decks_present, 2);
    assert_eq!(forest.inclusion_pct, 100.0);

    let krenko = &res.averages[1];
    assert_eq!(krenko.commander, "Krenko, Mob Boss");
    assert_eq!(krenko.deck_count, 3);
    assert_eq!(krenko.required, 6);
    assert_eq!(krenko.owned_required, 4);
    assert_eq!(krenko.owned_pct, 66.7);
    assert_eq!(krenko.missing, 2);
    assert_eq!(krenko.basics_excluded, 19);
    assert_eq!(krenko.total_cents, Some(175));
    assert_eq!(krenko.total_usd.as_deref(), Some("1.75"));
    let names: Vec<&str> = krenko.cards.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, vec!["Goblin Guide", "Lightning Bolt", "Mountain", "Shock", "Sol Ring"]);
    let goblin = krenko.cards.iter().find(|c| c.name == "Goblin Guide").unwrap();
    assert_eq!(goblin.qty, 1);
    assert_eq!(goblin.decks_present, 2);

    // Include threshold and filters apply to `_average`.
    let strict = ReverseOptions {
        include_average: true,
        min_inclusion: 0.6,
        kind: "decks".into(),
        ..Default::default()
    };
    let res = reverse_search(&corpus, &collection, &strict).unwrap();
    let atraxa = res.averages.iter().find(|a| a.commander == "Atraxa, Praetors' Voice").unwrap();
    assert!(!atraxa.cards.iter().any(|c| c.name == "Swords to Plowshares"));
    assert_eq!(atraxa.owned_pct, 100.0);

    let filtered = ReverseOptions {
        include_average: true,
        min_owned_pct: 80.0,
        kind: "decks".into(),
        ..Default::default()
    };
    let res = reverse_search(&corpus, &collection, &filtered).unwrap();
    assert_eq!(res.averages.len(), 1);
    assert_eq!(res.averages[0].commander, "Atraxa, Praetors' Voice");

    let no_avg = reverse_search(&corpus, &collection, &decks_opts()).unwrap();
    assert!(no_avg.averages.is_empty());
    let payload = reverse_search(&corpus, &collection, &opts).unwrap().to_json();
    assert_eq!(payload["_average"].as_array().unwrap().len(), 2);
    assert_eq!(payload["matched"]["average"], 2);
}

// ---------------------------------------------------------------------------
// Row 9: `_cube` output shape
// ---------------------------------------------------------------------------

#[test]
fn p18_cube_outputs() {
    let corpus = fixture_corpus();
    let collection = fixture_collection();

    let res = reverse_search(
        &corpus,
        &collection,
        &ReverseOptions {
            cube_visibility: "public_owned".into(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(res.cubes.len(), 2);
    assert_eq!(res.cubes[0].name, "Public Sample Cube");
    assert_eq!(res.cubes[0].visibility.as_deref(), Some("public"));
    assert_eq!(res.cubes[0].required, 4);
    assert_eq!(res.cubes[0].owned_required, 3);
    assert_eq!(res.cubes[0].owned_pct, 75.0);
    assert_eq!(res.cubes[0].missing, 1);
    assert_eq!(res.cubes[0].basics_excluded, 1);
    assert_eq!(res.cubes[0].total_cents, Some(10));
    assert_eq!(res.cubes[0].total_usd.as_deref(), Some("0.10"));
    assert_eq!(res.cubes[1].name, "Owned Sample Cube");
    assert_eq!(res.cubes[1].visibility.as_deref(), Some("owned"));
    assert_eq!(res.cubes[1].owned_pct, 75.0);
    assert_eq!(res.cubes[1].total_cents, Some(15));
    assert!(!res.cubes.iter().any(|c| c.name == "Private Sample Cube"));

    let kind_cubes = reverse_search(
        &corpus,
        &collection,
        &ReverseOptions {
            kind: "cubes".into(),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(kind_cubes.decks.is_empty());
    assert_eq!(kind_cubes.cubes.len(), 2);

    let public = reverse_search(
        &corpus,
        &collection,
        &ReverseOptions {
            kind: "cubes".into(),
            cube_visibility: "public".into(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(public.cubes.len(), 1);
    assert_eq!(public.cubes[0].name, "Public Sample Cube");

    let owned = reverse_search(
        &corpus,
        &collection,
        &ReverseOptions {
            kind: "cubes".into(),
            cube_visibility: "owned".into(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(owned.cubes.len(), 1);
    assert_eq!(owned.cubes[0].name, "Owned Sample Cube");

    let all = reverse_search(
        &corpus,
        &collection,
        &ReverseOptions {
            kind: "cubes".into(),
            cube_visibility: "all".into(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(all.cubes.len(), 3);
    let private = all.cubes.iter().find(|c| c.name == "Private Sample Cube").unwrap();
    assert_eq!(private.owned_pct, 50.0);
    assert_eq!(private.required, 2);
    assert_eq!(private.missing, 1);
    assert_eq!(private.basics_excluded, 0);

    let payload = res.to_json();
    assert_eq!(payload["_cube"].as_array().unwrap().len(), 2);
    assert_eq!(payload["matched"]["cubes"], 2);
}

// ---------------------------------------------------------------------------
// Rows 10 & 15: commander-grouped output, UI grouping, text/CSV reports
// ---------------------------------------------------------------------------

#[test]
fn p18_grouping_and_reports() {
    let corpus = fixture_corpus();
    let collection = fixture_collection();
    let opts = ReverseOptions {
        include_average: true,
        kind: "all".into(),
        ..Default::default()
    };
    let res = reverse_search(&corpus, &collection, &opts).unwrap();

    assert_eq!(
        res.groups.get("Atraxa, Praetors' Voice").unwrap(),
        &vec!["Atraxa Sample One".to_string(), "Atraxa Sample Two".to_string()]
    );
    assert_eq!(
        res.groups.get("Krenko, Mob Boss").unwrap(),
        &vec![
            "Krenko Sample Two".to_string(),
            "Krenko Sample One".to_string(),
            "Krenko Unpriced Sample".to_string()
        ]
    );

    let text = res.to_text();
    assert!(text.contains("Collection: moxfield (7 cards, 8 copies)"), "{text}");
    assert!(text.contains("Decks: 5"), "{text}");
    assert!(text.contains("[Atraxa, Praetors' Voice]"), "{text}");
    assert!(text.contains("  100.0% owned | 4/4 | missing 0 | basics excluded 4 | $0.00 | Atraxa Sample One"), "{text}");
    assert!(text.contains("  [Atraxa, Praetors' Voice] 80.0% owned | 4/5 | missing 1 | basics excluded 4 | $0.75 | decks 2"), "{text}");
    assert!(text.contains("  [Krenko, Mob Boss] 66.7% owned | 4/6 | missing 2 | basics excluded 19 | $1.75 | decks 3"), "{text}");
    assert!(text.contains("_Average: 2"), "{text}");
    assert!(text.contains("_Cube: 2"), "{text}");
    assert!(text.contains("75.0% owned | 3/4 | missing 1 | basics excluded 1 | $0.10 | Public Sample Cube [public]"), "{text}");

    let csv_text = res.to_csv().unwrap();
    let mut rdr = csv::Reader::from_reader(csv_text.as_bytes());
    let headers = rdr.headers().unwrap().clone();
    assert_eq!(
        headers.iter().collect::<Vec<_>>(),
        vec![
            "kind",
            "group",
            "name",
            "owned_pct",
            "required",
            "owned_required",
            "missing",
            "basics_excluded",
            "complete",
            "priced",
            "total_cents",
            "total_usd",
            "commander",
            "visibility"
        ]
    );
    let rows: Vec<csv::StringRecord> = rdr.records().map(|r| r.unwrap()).collect();
    assert_eq!(rows.len(), 5 + 2 + 2);
    let deck_row = rows
        .iter()
        .find(|r| r.get(0) == Some("deck") && r.get(2) == Some("Atraxa Sample One"))
        .unwrap();
    assert_eq!(deck_row.get(1), Some("Atraxa, Praetors' Voice"));
    assert_eq!(deck_row.get(3), Some("100.0"));
    assert_eq!(deck_row.get(4), Some("4"));
    assert_eq!(deck_row.get(6), Some("0"));
    assert_eq!(deck_row.get(7), Some("4"));
    assert_eq!(deck_row.get(8), Some("true"));
    assert_eq!(deck_row.get(11), Some("0.00"));
    let avg_row = rows.iter().find(|r| r.get(0) == Some("average")).unwrap();
    assert_eq!(avg_row.get(1), Some("Atraxa, Praetors' Voice"));
    assert_eq!(avg_row.get(3), Some("80.0"));
    let cube_row = rows
        .iter()
        .find(|r| r.get(0) == Some("cube") && r.get(2) == Some("Public Sample Cube"))
        .unwrap();
    assert_eq!(cube_row.get(13), Some("public"));
    assert_eq!(cube_row.get(3), Some("75.0"));

    // UI embedded assets expose commander-grouped tables and no network links.
    assert_eq!(CrateAssets::iter().count(), 3);
    let html_asset = CrateAssets::get("index.html").unwrap();
    let js_asset = CrateAssets::get("app.js").unwrap();
    let css_asset = CrateAssets::get("style.css").unwrap();
    let html = std::str::from_utf8(&html_asset.data).unwrap();
    let js = std::str::from_utf8(&js_asset.data).unwrap();
    let css = std::str::from_utf8(&css_asset.data).unwrap();
    assert!(html.contains("<form") && html.contains("<label") && html.contains("commander"));
    assert!(html.contains("/app.js") && html.contains("/style.css"));
    assert!(html.contains("Never scrapes EDHREC or CubeCobra"));
    assert!(js.contains("/api/reverse") && js.contains("Commander-grouped") || js.contains("groups"));
    assert!(js.contains("_average") && js.contains("_cube"));
    assert!(css.contains("focus-visible"));
    for asset in [html, js, css] {
        assert!(!asset.contains("http://") && !asset.contains("https://"));
    }
}

// ---------------------------------------------------------------------------
// Rows 11, 12, 13: local cache, disabled EDHREC/CubeCobra refusal, no scraping
// ---------------------------------------------------------------------------

#[test]
fn p18_sources_cache_and_scraping_refusal() {
    assert_eq!(core::source_permission("fixture"), Some("manual_export"));
    assert_eq!(core::source_permission("user_import"), Some("manual_export"));
    assert_eq!(core::source_permission("edhrec"), Some("disabled"));
    assert_eq!(core::source_permission("cubecobra"), Some("disabled"));
    assert_eq!(core::source_permission("unknown"), None);
    assert!(check_source_permission("fixture").is_ok());
    let err = check_source_permission("edhrec").unwrap_err();
    assert!(err.contains("source_refused") && err.contains("disabled"), "{err}");
    let err = check_source_permission("cubecobra").unwrap_err();
    assert!(err.contains("source_refused") && err.contains("disabled"), "{err}");
    let err = check_source_permission("nope").unwrap_err();
    assert!(err.contains("source_refused"), "{err}");

    let sources = sources_value();
    assert_eq!(sources["scraping"], "refused");
    assert_eq!(sources["disabled_sources"], json!(["edhrec", "cubecobra"]));
    assert!(sources["sources"]
        .as_array()
        .unwrap()
        .iter()
        .all(|s| s["scrapes_network"] == false));

    let (_tmp, conn, dir) = temp_store();
    seed_if_empty(&conn, &dir).unwrap();
    let refreshed = cache_refresh(&conn, &dir, "fixture").unwrap();
    assert_eq!(refreshed["source"], "fixture");
    assert_eq!(refreshed["bytes"], FIXTURE_CORPUS.len());
    assert_eq!(refreshed["sha256"], sha256_hex(FIXTURE_CORPUS.as_bytes()));
    let cache_file = dir.join("cache").join("fixture.json");
    assert!(cache_file.exists());
    assert_eq!(fs::read_to_string(&cache_file).unwrap(), FIXTURE_CORPUS);
    let status = cache_status(&conn).unwrap();
    assert_eq!(status["entries"].as_array().unwrap().len(), 1);
    assert_eq!(status["entries"][0]["source"], "fixture");
    assert_eq!(status["disabled_sources"], json!(["edhrec", "cubecobra"]));
    assert!(read_provenance(&dir)
        .iter()
        .any(|r| r.get("source").and_then(|s| s.as_str()) == Some("cache:fixture")));

    let err = cache_refresh(&conn, &dir, "edhrec").unwrap_err().to_string();
    assert!(err.contains("source_refused"), "{err}");
    assert!(!dir.join("cache").join("edhrec.json").exists());
    let err = cache_refresh(&conn, &dir, "cubecobra").unwrap_err().to_string();
    assert!(err.contains("source_refused"), "{err}");
    assert!(!dir.join("cache").join("cubecobra.json").exists());
    let err = cache_refresh(&conn, &dir, "bogus").unwrap_err().to_string();
    assert!(err.contains("source_refused"), "{err}");
    assert_eq!(cache_status(&conn).unwrap()["entries"].as_array().unwrap().len(), 1);

    let cleared = cache_clear(&conn, &dir).unwrap();
    assert_eq!(cleared["cleared_entries"], 1);
    assert!(!cache_file.exists());
    assert_eq!(cache_status(&conn).unwrap()["entries"].as_array().unwrap().len(), 0);

    assert!(NOTICE_TEXT.contains("EDHREC") && NOTICE_TEXT.contains("CubeCobra"));
    assert!(NOTICE_TEXT.contains("never fetches the network"));
    assert!(NOTICE_TEXT.contains("synthetic sample corpus"));
}

// ---------------------------------------------------------------------------
// Row 14: public/owned cube candidate corpus + collection import storage
// ---------------------------------------------------------------------------

#[test]
fn p18_collection_import_store_and_cube_visibility() {
    let (_tmp, conn, dir) = temp_store();
    seed_if_empty(&conn, &dir).unwrap();
    let raw = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/collection-sample.csv")).unwrap();
    let (id, summary, sha) = insert_collection(&conn, &dir, &raw, "auto", "file:collection-sample.csv").unwrap();
    assert_eq!(id, 1);
    assert_eq!(summary.format, "moxfield");
    assert_eq!(summary.unique_cards, 7);
    assert_eq!(sha, sha256_hex(raw.as_bytes()));

    let list = collections_value(&conn).unwrap();
    assert_eq!(list["total"], 1);
    assert_eq!(list["collections"][0]["format"], "moxfield");
    assert_eq!(list["collections"][0]["sha256"], sha);
    let records = read_provenance(&dir);
    assert!(records
        .iter()
        .any(|r| r.get("source").and_then(|s| s.as_str()) == Some("file:collection-sample.csv")));

    let mut args = default_reverse_args();
    args.collection_id = Some(id);
    let resolved = resolve_collection(&conn, &dir, &args).unwrap();
    assert_eq!(resolved.counts, summary.counts);

    // Missing collection id error shape.
    args.collection_id = Some(999);
    assert!(resolve_collection(&conn, &dir, &args).is_err());
    args.collection_id = None;
    assert!(resolve_collection(&conn, &dir, &args).is_err());

    // Invalid collection does not add a row or provenance record.
    let before_records = read_provenance(&dir).len();
    assert!(insert_collection(&conn, &dir, "not,a,collection\n1,2,3\n", "auto", "file:bad.csv").is_err());
    assert_eq!(collections_value(&conn).unwrap()["total"], 1);
    assert_eq!(read_provenance(&dir).len(), before_records);
}

// ---------------------------------------------------------------------------
// Rows 16, 17, 18: CLI flags/exit semantics, single binary, HTTP/API shapes
// ---------------------------------------------------------------------------

#[test]
fn p18_cli_flag_parsing_and_payload_shapes() {
    let parsed = Cli::try_parse_from([
        "port-p18-deckscraper",
        "--headless",
        "--data-dir",
        "/tmp/p18-data",
        "reverse",
        "--own",
        "collection.csv",
        "--collection-format",
        "moxfield",
        "--min-owned-pct",
        "80",
        "--max-missing",
        "2",
        "--budget-cents",
        "500",
        "--price-cap-cents",
        "100",
        "--commander",
        "Krenko, Mob Boss",
        "--kind",
        "decks",
        "--cube-visibility",
        "owned",
        "--include-average",
        "--min-inclusion",
        "0.6",
        "--format",
        "csv",
        "--out",
        "report.csv",
    ])
    .unwrap();
    assert!(parsed.headless);
    assert_eq!(parsed.data_dir.as_deref(), Some(Path::new("/tmp/p18-data")));
    match parsed.command.unwrap() {
        Command::Reverse(args) => {
            assert_eq!(args.own.as_deref(), Some(Path::new("collection.csv")));
            assert_eq!(args.collection_format, "moxfield");
            assert_eq!(args.min_owned_pct, 80.0);
            assert_eq!(args.max_missing, Some(2));
            assert_eq!(args.budget_cents, Some(500));
            assert_eq!(args.price_cap_cents, Some(100));
            assert_eq!(args.commander.as_deref(), Some("Krenko, Mob Boss"));
            assert_eq!(args.kind, "decks");
            assert_eq!(args.cube_visibility, "owned");
            assert!(args.include_average);
            assert_eq!(args.min_inclusion, 0.6);
            assert_eq!(args.format.as_deref(), Some("csv"));
            assert_eq!(args.out.as_deref(), Some(Path::new("report.csv")));
        }
        _ => panic!("expected reverse command"),
    }

    let report = Cli::try_parse_from([
        "port-p18-deckscraper",
        "--headless",
        "report",
        "--own",
        "collection.csv",
    ])
    .unwrap();
    match report.command.unwrap() {
        Command::Report(args) => assert!(args.format.is_none()),
        _ => panic!("expected report command"),
    }

    let import = Cli::try_parse_from([
        "port-p18-deckscraper",
        "--headless",
        "--import",
        "corpus.json",
        "reverse",
        "--own",
        "collection.csv",
    ])
    .unwrap();
    assert_eq!(import.import.as_deref(), Some(Path::new("corpus.json")));
    assert!(matches!(import.command, Some(Command::Reverse(_))));

    let cache = Cli::try_parse_from([
        "port-p18-deckscraper",
        "cache",
        "--refresh",
        "fixture",
    ])
    .unwrap();
    match cache.command.unwrap() {
        Command::Cache { refresh, clear } => {
            assert_eq!(refresh.as_deref(), Some("fixture"));
            assert!(!clear);
        }
        _ => panic!("expected cache command"),
    }

    // Clap validation errors (exit code 2 at process level) surface as Err.
    assert!(Cli::try_parse_from([
        "port-p18-deckscraper",
        "reverse",
        "--own",
        "c.csv",
        "--min-owned-pct",
        "nope"
    ])
    .is_err());
    assert!(Cli::try_parse_from(["port-p18-deckscraper", "--bogus-flag"]).is_err());

    let corpus = fixture_corpus();
    let collection = fixture_collection();
    let res = reverse_search(&corpus, &collection, &decks_opts()).unwrap();
    let payload = res.to_json();
    assert_eq!(payload["object"], "reverse_search");
    assert_eq!(payload["collection"]["format"], "moxfield");
    assert_eq!(payload["collection"]["unique_cards"], 7);
    assert_eq!(payload["total_candidates"]["decks"], 5);
    assert_eq!(payload["total_candidates"]["cubes"], 3);
    assert_eq!(payload["matched"]["decks"], 5);
    assert_eq!(payload["matched"]["average"], 0);
    assert!(payload["_average"].as_array().unwrap().is_empty());
    assert_eq!(payload["groups"]["Krenko, Mob Boss"].as_array().unwrap().len(), 3);
    assert!(payload["attribution"].as_str().unwrap().contains("never scrapes"));
    assert_eq!(payload["decks"][0]["name"], "Atraxa Sample One");
    assert_eq!(payload["decks"][0]["lines"][0]["name"], "Arcane Signet");
    assert_eq!(payload["filters"]["kind"], "decks");

    let err = error_json(400, "bad_query", "broken collection");
    assert_eq!(err["object"], "error");
    assert_eq!(err["code"], "bad_query");
    assert_eq!(err["status"], 400);
    assert_eq!(err["details"], "broken collection");

    // Empty collection summary is still a well-defined type.
    let empty = empty_collection_summary();
    assert_eq!(empty.unique_cards, 0);
    assert_eq!(empty.total_copies, 0);
    assert_eq!(empty.format, "auto");

    // Open options serialize with nulls preserved for filters.
    let serialized = serde_json::to_value(base_opts()).unwrap();
    assert_eq!(serialized["min_owned_pct"], 0.0);
    assert_eq!(serialized["max_missing"], Value::Null);
    assert_eq!(serialized["cube_visibility"], "public_owned");
    assert_eq!(serialized["kind"], "all");
}

// ---------------------------------------------------------------------------
// Row 19: original input/output batch workflow + application.properties
// ---------------------------------------------------------------------------

#[test]
fn p18_original_inventory_error_wording() {
    let err = parse_collection_csv("not,a,collection\n1,2,3\n", "auto")
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("Your inventory header values couldn't be parsed."),
        "{err}"
    );
    assert!(err.contains("it has a quantity and card name column"), "{err}");
    assert!(
        err.contains("Accepted quantity column names (case insensitive): [count, amount, quantity, qty]"),
        "{err}"
    );
    assert!(
        err.contains("accepted card name column names (case insensitive): [name, card_name, card]"),
        "{err}"
    );
}

#[test]
fn p18_batch_properties_parse_and_validation() {
    let defaults = BatchConfig::default();
    assert_eq!(defaults.normal_deck_threshold, 80.0);
    assert_eq!(defaults.months_to_look_back, 1);
    assert_eq!(defaults.max_lands, 60);
    assert_eq!(defaults.average_deck_threshold, 80.0);
    assert_eq!(defaults.cube_threshold, 80.0);
    assert_eq!(defaults.popular_cube_follower_count, 10);
    assert_eq!(defaults.min_cube_card_count, 120);
    assert!(defaults.disable_normal_decks);
    assert!(!defaults.disable_average_decks);
    assert!(!defaults.disable_cubes);

    let parsed = batch::parse_properties(
        "# comment\n\
         config.normalDeckThreshold=95\n\
         config.monthsToLookBack=3\n\
         config.skipNormalDeckLookup=true\n\
         config.maxLands=40\n\
         config.averageDeckThreshold=75.5\n\
         config.searchUnownedCommanders=true\n\
         config.skipCubeLookup=true\n\
         config.cubeThreshold=70\n\
         config.popularCubeFollowerCount=5\n\
         config.ownAllLands=true\n\
         config.minCubeCardCount=12\n\
         config.disableNormalDecks=false\n\
         config.disableAverageDecks=true\n\
         config.disableCubes=true\n\
         unrelated.key=ignored\n",
    )
    .unwrap();
    assert_eq!(parsed.normal_deck_threshold, 95.0);
    assert_eq!(parsed.months_to_look_back, 3);
    assert!(parsed.skip_normal_deck_lookup);
    assert_eq!(parsed.max_lands, 40);
    assert_eq!(parsed.average_deck_threshold, 75.5);
    assert!(parsed.search_unowned_commanders);
    assert!(parsed.skip_cube_lookup);
    assert_eq!(parsed.cube_threshold, 70.0);
    assert_eq!(parsed.popular_cube_follower_count, 5);
    assert!(parsed.own_all_lands);
    assert_eq!(parsed.min_cube_card_count, 12);
    assert!(!parsed.disable_normal_decks);
    assert!(parsed.disable_average_decks);
    assert!(parsed.disable_cubes);

    assert!(batch::parse_properties("config.disableCubes=maybe").is_err());
    assert!(batch::parse_properties("config.normalDeckThreshold=abc").is_err());
    assert!(batch::parse_properties("config.normalDeckThreshold=101").is_err());
    assert!(batch::parse_properties("config.maxLands=-1").is_err());
}

#[test]
fn p18_batch_plan_folder_layout_and_thresholds() {
    let corpus = fixture_corpus();
    let collection = fixture_collection();
    let opts = ReverseOptions {
        min_owned_pct: 0.0,
        kind: "all".into(),
        include_average: true,
        cube_visibility: "public_owned".into(),
        ..Default::default()
    };
    let result = reverse_search(&corpus, &collection, &opts).unwrap();

    let cfg = BatchConfig {
        disable_normal_decks: false,
        normal_deck_threshold: 80.0,
        average_deck_threshold: 80.0,
        cube_threshold: 75.0,
        min_cube_card_count: 1,
        ..BatchConfig::default()
    };
    let planned = batch::plan_batch(&result, &cfg);
    let decks: Vec<_> = planned.iter().filter(|p| p.kind == "deck").collect();
    let averages: Vec<_> = planned.iter().filter(|p| p.kind == "average").collect();
    let cubes: Vec<_> = planned.iter().filter(|p| p.kind == "cube").collect();

    // Inclusive threshold: exactly 80.0 (Krenko Sample Two) is included.
    assert_eq!(decks.len(), 2, "{:?}", decks.iter().map(|p| &p.relative_path).collect::<Vec<_>>());
    assert!(decks.iter().any(|p| p.relative_path.starts_with("Atraxa, Praetors' Voice/100.0_")
        && p.relative_path.ends_with(".txt")));
    assert!(decks.iter().any(|p| p.relative_path.starts_with("Krenko, Mob Boss/80.0_")
        && p.relative_path.ends_with(".txt")));
    let atraxa = decks
        .iter()
        .find(|p| p.group == "Atraxa, Praetors' Voice")
        .unwrap();
    assert!(atraxa.content.contains("Deck: Atraxa Sample One"));
    assert!(atraxa.content.contains("Commander: Atraxa, Praetors' Voice"));
    assert!(atraxa.content.contains("Owned: 100.0% (4/4 required non-basic cards)"));
    assert!(atraxa.content.contains("Missing cards:\n  (none)"));

    assert_eq!(averages.len(), 1);
    assert!(averages[0].relative_path.starts_with("_average/80.0_Atraxa, Praetors' Voice_"));
    assert!(averages[0].content.contains("Average deck: Atraxa, Praetors' Voice"));
    assert!(averages[0].content.contains("Decks: 2"));

    // Cube threshold inclusive at 75.0; public+owned only (private excluded).
    assert_eq!(cubes.len(), 2);
    assert!(cubes.iter().any(|p| p.relative_path == "_cube/75.0_Public Sample Cube_cube-public-1.txt"));
    assert!(cubes.iter().any(|p| p.relative_path == "_cube/75.0_Owned Sample Cube_cube-owned-1.txt"));
    assert!(cubes.iter().all(|p| !p.relative_path.contains("Private")));

    // maxLands filter removes decks whose basic land count exceeds the limit.
    let limited = batch::plan_batch(
        &result,
        &BatchConfig {
            max_lands: 3,
            ..cfg.clone()
        },
    );
    assert_eq!(limited.iter().filter(|p| p.kind == "deck").count(), 0);

    // minCubeCardCount boundary: Public cube has 5 cards, Owned has 4.
    let min5 = batch::plan_batch(
        &result,
        &BatchConfig {
            min_cube_card_count: 5,
            ..cfg.clone()
        },
    );
    let min5_cubes: Vec<_> = min5.iter().filter(|p| p.kind == "cube").collect();
    assert_eq!(min5_cubes.len(), 1);
    assert_eq!(min5_cubes[0].group, "Public Sample Cube");

    // Thresholds exclude on the high side; toggles disable output kinds.
    let high = batch::plan_batch(
        &result,
        &BatchConfig {
            normal_deck_threshold: 80.1,
            average_deck_threshold: 80.1,
            cube_threshold: 75.1,
            ..cfg.clone()
        },
    );
    assert_eq!(high.iter().filter(|p| p.kind == "deck").count(), 1);
    assert_eq!(high.iter().filter(|p| p.kind == "average").count(), 0);
    assert_eq!(high.iter().filter(|p| p.kind == "cube").count(), 0);

    let disabled = batch::plan_batch(
        &result,
        &BatchConfig {
            disable_normal_decks: true,
            disable_average_decks: true,
            disable_cubes: true,
            ..cfg
        },
    );
    assert!(disabled.is_empty());

    // Sanitize filesystem separators in names.
    assert_eq!(batch::sanitize_component("A/B: C"), "A_B_ C");
    assert_eq!(batch::sanitize_component("  ..  "), "unnamed");
}

#[test]
fn p18_batch_cli_writes_folder_tree_and_provenance() {
    let (_tmp, conn, dir) = temp_store();
    seed_if_empty(&conn, &dir).unwrap();
    let work = tempfile::tempdir().unwrap();
    let input = work.path().join("input");
    let output = work.path().join("output");
    fs::create_dir_all(&input).unwrap();
    let fixture_csv = fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/fixtures/collection-sample.csv"
    ))
    .unwrap();
    fs::write(input.join("collection.csv"), &fixture_csv).unwrap();
    let config_path = work.path().join("application.properties");
    fs::write(
        &config_path,
        "config.disableNormalDecks=false\n\
         config.normalDeckThreshold=80\n\
         config.averageDeckThreshold=80\n\
         config.cubeThreshold=75\n\
         config.minCubeCardCount=1\n\
         config.maxLands=60\n",
    )
    .unwrap();

    let summary = run_batch(&conn, &dir, &input, &output, Some(&config_path)).unwrap();
    assert_eq!(summary["object"], "batch");
    assert_eq!(summary["counts"]["decks"], 2);
    assert_eq!(summary["counts"]["average"], 1);
    assert_eq!(summary["counts"]["cubes"], 2);
    assert_eq!(summary["collection"]["format"], "moxfield");
    assert_eq!(summary["collection"]["unique_cards"], 7);
    assert_eq!(summary["inputs"][0]["format"], "moxfield");
    assert_eq!(summary["inputs"][0]["sha256"], sha256_hex(fixture_csv.as_bytes()));

    let written = summary["written"].as_array().unwrap();
    assert_eq!(written.len(), 5);
    for item in written {
        let path = PathBuf::from(item["path"].as_str().unwrap());
        assert!(path.is_file(), "{} missing", path.display());
        let body = fs::read_to_string(&path).unwrap();
        assert!(!body.is_empty());
    }
    assert!(output
        .join("Atraxa, Praetors' Voice")
        .read_dir()
        .unwrap()
        .next()
        .is_some());
    assert!(output.join("_average").read_dir().unwrap().next().is_some());
    assert!(output.join("_cube").read_dir().unwrap().next().is_some());
    assert!(!output.join("_cube").join("_popular").exists());
    let records = read_provenance(&dir);
    assert!(records
        .iter()
        .any(|r| r.get("source").and_then(|s| s.as_str()).map(|s| s.starts_with("batch:")).unwrap_or(false)));

    // Empty input directory produces the observed original message wording.
    let empty = work.path().join("empty-input");
    fs::create_dir_all(&empty).unwrap();
    let err = run_batch(&conn, &dir, &empty, &output, None).unwrap_err().to_string();
    assert!(err.contains("No files present in input directory:"), "{err}");

    // CLI parses the batch verb flags.
    let parsed = Cli::try_parse_from([
        "port-p18-deckscraper",
        "--headless",
        "batch",
        "--input-dir",
        "in",
        "--output-dir",
        "out",
        "--config",
        "application.properties",
    ])
    .unwrap();
    match parsed.command.unwrap() {
        Command::Batch {
            input_dir,
            output_dir,
            config,
        } => {
            assert_eq!(input_dir, Path::new("in"));
            assert_eq!(output_dir, Path::new("out"));
            assert_eq!(config.as_deref(), Some(Path::new("application.properties")));
        }
        _ => panic!("expected batch command"),
    }
}
