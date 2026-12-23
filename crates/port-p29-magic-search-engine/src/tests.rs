use super::*;
use std::path::PathBuf;
use tempfile::TempDir;

fn setup() -> (Connection, TempDir, PathBuf) {
    let dir = TempDir::new().unwrap();
    let path = dir.path().to_path_buf();
    let conn = port_core::open_db(&path, &[("0001_init", MIGRATION_SQL)]).unwrap();
    assert!(seed_if_empty(&conn, &path).unwrap());
    (conn, dir, path)
}

fn names(conn: &Connection, q: &str) -> Vec<String> {
    let outcome = search_query(conn, q, 0).unwrap();
    outcome.hits.into_iter().map(|h| h.card.name).collect()
}

#[test]
fn fixture_hashes_seed_and_provenance() {
    let hashes = fixture_hashes();
    assert_eq!(hashes.len(), 4);
    assert_eq!(hashes[0].1.len(), 64);
    let doc = parse_fixture_json(FIXTURE_CARDS).unwrap();
    assert_eq!(doc.cards.len(), 24);
    assert_eq!(doc.sets.len(), 20);
    let (conn, _dir, path) = setup();
    assert!(!seed_if_empty(&conn, &path).unwrap());
    let status = status_value(&conn, &path).unwrap();
    assert_eq!(status["cards"], 24);
    assert_eq!(status["printings"], 28);
    assert_eq!(status["sets"], 20);
    assert_eq!(status["fts_rows"], 24);
    let prov = provenance_value(&path);
    assert!(prov["count"].as_u64().unwrap() >= 2);
    assert!(prov["entries"][0]["sha256"].as_str().unwrap().len() == 64);
    let export = export_state(&conn).unwrap();
    assert_eq!(export["schema"], STATE_SCHEMA);
    assert_eq!(export["fixture"]["cards"].as_array().unwrap().len(), 24);
}

#[test]
fn grammar_name_and_boolean_expressions() {
    let (conn, _d, _p) = setup();
    assert_eq!(names(&conn, "lightning"), vec!["Lightning Bolt"]);
    assert_eq!(names(&conn, "\"lightning bolt\""), vec!["Lightning Bolt"]);
    assert_eq!(names(&conn, "!Lightning Bolt"), vec!["Lightning Bolt"]);
    assert_eq!(names(&conn, "!channel"), vec!["Channel"]);
    assert_eq!(names(&conn, "name=\"channel\""), vec!["Channel"]);
    assert!(names(&conn, "channel").contains(&"Channel".to_string()));
    let after = names(&conn, "name>\"Lightning Bolt\"");
    assert!(after.iter().any(|n| n == "Llanowar Elves"));
    assert!(!after.iter().any(|n| n == "Lightning Bolt"));
    assert_eq!(names(&conn, "t:goblin"), vec!["Goblin Guide"]);
    assert!(names(&conn, "t:goblin -mv=1").is_empty());
    assert_eq!(
        names(&conn, "t:goblin OR t:elf"),
        vec!["Goblin Guide", "Llanowar Elves"]
    );
    assert!(names(&conn, "c=u (t:goblin OR t:elf)").is_empty());
    assert!(names(&conn, "(t:goblin OR t:elf) c=r").contains(&"Goblin Guide".to_string()));
    assert_eq!(
        names(&conn, "t:goblin and mv=1"),
        vec!["Goblin Guide"]
    );
    // Negation, nested parentheses, comma separated queries.
    let goblins = names(&conn, "t:creature -mv>=2");
    assert_eq!(goblins, vec!["Birds of Paradise", "Delver of Secrets // Insectile Aberration", "Goblin Guide", "Llanowar Elves"]);
    let or_group = names(&conn, "(t:planeswalker OR t:sorcery) mv>=5");
    assert_eq!(or_group, vec!["Teferi, Hero of Dominaria"]);
}

#[test]
fn grammar_invalid_queries_rejected() {
    let bad = [
        "\"unterminated",
        "o:\"abc",
        "foo:bar",
        "t:goblin OR",
        "()",
        "(t:goblin",
        "t:goblin)",
        "-",
        "name=",
        "c:zz",
        "r:bogus",
        "mana={3",
        "sort:nope",
        "direction:up",
        "view:bogus",
        "/**/",
    ];
    for q in bad {
        assert!(parse_query(q).is_err(), "expected bad query: {q}");
    }
    assert!(parse_query("").unwrap().expr == Expr::None);
    assert!(parse_query("t:goblin").unwrap().expr != Expr::None);
}

#[test]
fn grammar_type_oracle_flavor_artist_keyword_rulings() {
    let (conn, _d, _p) = setup();
    assert!(names(&conn, "t=creature").is_empty());
    assert_eq!(names(&conn, "t=\"creature bear\""), vec!["Grizzly Bears"]);
    assert!(names(&conn, "t>\"creature bear\"").is_empty());
    assert!(names(&conn, "t>creature").len() >= 8);
    assert_eq!(names(&conn, "t:\"legendary creature\""), vec!["Emrakul, the Aeons Torn"]);
    assert_eq!(names(&conn, "t:planeswalker"), vec!["Teferi, Hero of Dominaria"]);
    assert_eq!(names(&conn, "o:\"~ deals 3 damage\""), vec!["Lightning Bolt"]);
    assert_eq!(names(&conn, "o:\"lightning bolt deals 3 damage\""), vec!["Lightning Bolt"]);
    assert!(names(&conn, "o:\"this instant deals 3 damage\"").is_empty());
    assert!(names(&conn, "o:grizzlies").is_empty());
    assert_eq!(names(&conn, "fo:grizzlies"), vec!["Grizzly Bears"]);
    assert_eq!(names(&conn, "flavor:grizzlies"), vec!["Grizzly Bears"]);
    assert!(names(&conn, "a:\"Fixture Artist C\"").contains(&"Goblin Guide".to_string()));
    assert_eq!(names(&conn, "kw:flash"), vec!["Snapcaster Mage"]);
    assert_eq!(names(&conn, "keyword:flying").len(), 2);
    assert_eq!(names(&conn, "rulings:planeswalker"), vec!["Lightning Bolt"]);
    assert_eq!(names(&conn, "any:grizzlies"), vec!["Grizzly Bears"]);
    assert!(names(&conn, "o:\"~ enters the battlefield\"").contains(&"Snapcaster Mage".to_string()));
}

#[test]
fn grammar_is_predicates() {
    let (conn, _d, _p) = setup();
    let permanent = names(&conn, "is:permanent");
    assert!(permanent.contains(&"Grizzly Bears".to_string()));
    assert!(!permanent.contains(&"Lightning Bolt".to_string()));
    let spell = names(&conn, "is:spell");
    assert!(spell.contains(&"Lightning Bolt".to_string()));
    assert!(!spell.contains(&"Forest".to_string()));
    let basictype = names(&conn, "is:basictype");
    assert_eq!(basictype, vec!["Forest", "Island"]);
    let commander = names(&conn, "is:commander");
    assert!(commander.contains(&"Emrakul, the Aeons Torn".to_string()));
    assert!(!commander.contains(&"Teferi, Hero of Dominaria".to_string()));
    let brawler = names(&conn, "is:brawler");
    assert!(brawler.contains(&"Teferi, Hero of Dominaria".to_string()));
    assert!(brawler.contains(&"Emrakul, the Aeons Torn".to_string()));
    assert!(!brawler.contains(&"Snapcaster Mage".to_string()));
    let historic = names(&conn, "is:historic");
    assert!(historic.contains(&"Sol Ring".to_string()));
    assert!(historic.contains(&"Teferi, Hero of Dominaria".to_string()));
    let party = names(&conn, "is:party");
    assert!(party.contains(&"Snapcaster Mage".to_string()));
    assert!(party.contains(&"Delver of Secrets // Insectile Aberration".to_string()));
    assert!(!party.contains(&"Goblin Guide".to_string()));
    assert_eq!(names(&conn, "is:vanilla"), vec!["Grizzly Bears"]);
    assert_eq!(names(&conn, "is:modal"), vec!["Izzet Charm"]);
    assert_eq!(names(&conn, "is:hybrid"), vec!["Kitchen Finks"]);
    assert_eq!(names(&conn, "is:phyrexian"), vec!["Gitaxian Probe"]);
    assert_eq!(names(&conn, "is:transform"), vec!["Delver of Secrets // Insectile Aberration"]);
    assert_eq!(names(&conn, "is:land is:basic"), vec!["Forest", "Island", "Wastes"]);
}

#[test]
fn grammar_colors_and_identity() {
    let (conn, _d, _p) = setup();
    let blue = names(&conn, "c=u");
    assert!(blue.contains(&"Counterspell".to_string()));
    assert!(blue.contains(&"Snapcaster Mage".to_string()));
    assert!(!blue.contains(&"Teferi, Hero of Dominaria".to_string()));
    assert_eq!(names(&conn, "c:wu"), vec!["Teferi, Hero of Dominaria"]);
    let colorless = names(&conn, "c=colorless");
    assert_eq!(
        colorless,
        vec!["Black Lotus", "Emrakul, the Aeons Torn", "Forest", "Island", "Sol Ring", "Wastes"]
    );
    let multi = names(&conn, "c:multicolor");
    assert_eq!(
        multi,
        vec!["Abrupt Decay", "Izzet Charm", "Kitchen Finks", "Teferi, Hero of Dominaria"]
    );
    let green_id = names(&conn, "ci:g");
    assert!(green_id.contains(&"Forest".to_string()));
    assert!(green_id.contains(&"Abrupt Decay".to_string()));
    assert!(!green_id.contains(&"Island".to_string()));
    assert_eq!(
        names(&conn, "ci=colorless"),
        vec!["Black Lotus", "Emrakul, the Aeons Torn", "Sol Ring", "Wastes"]
    );
    assert!(names(&conn, "c!=u").contains(&"Lightning Bolt".to_string()));
    assert!(names(&conn, "c<=wu").contains(&"Counterspell".to_string()));
}

#[test]
fn grammar_mana_and_stats() {
    let (conn, _d, _p) = setup();
    assert_eq!(names(&conn, "mana={u}{u}"), vec!["Counterspell"]);
    assert_eq!(names(&conn, "mana=3wu"), vec!["Teferi, Hero of Dominaria"]);
    assert_eq!(names(&conn, "mana={3}{w}{u}"), vec!["Teferi, Hero of Dominaria"]);
    assert_eq!(names(&conn, "mana={}").len(), 3);
    assert!(!names(&conn, "mana!={}").contains(&"Forest".to_string()));
    assert_eq!(names(&conn, "mana>={g/w}"), vec!["Kitchen Finks"]);
    assert_eq!(names(&conn, "mana={u/p}"), vec!["Gitaxian Probe"]);
    assert_eq!(names(&conn, "mana={0}"), vec!["Black Lotus"]);
    assert!(names(&conn, "mana<=1").contains(&"Lightning Bolt".to_string()));
    assert!(!names(&conn, "mana<=1").contains(&"Emrakul, the Aeons Torn".to_string()));
    let mv2 = names(&conn, "mv=2");
    assert!(mv2.contains(&"Grizzly Bears".to_string()));
    assert!(mv2.contains(&"Channel".to_string()));
    assert!(names(&conn, "mv:even").contains(&"Counterspell".to_string()));
    assert!(names(&conn, "mv:odd").contains(&"Lightning Bolt".to_string()));
    assert_eq!(names(&conn, "mv>=15"), vec!["Emrakul, the Aeons Torn"]);
    assert!(names(&conn, "pow>=3").contains(&"Kitchen Finks".to_string()));
    assert!(names(&conn, "tou=1").contains(&"Birds of Paradise".to_string()));
    assert!(names(&conn, "pow>tou").contains(&"Kitchen Finks".to_string()));
    assert!(!names(&conn, "pow>tou").contains(&"Grizzly Bears".to_string()));
    assert_eq!(names(&conn, "pt>=25"), vec!["Emrakul, the Aeons Torn"]);
    assert_eq!(names(&conn, "loyalty=4"), vec!["Teferi, Hero of Dominaria"]);
    assert_eq!(names(&conn, "produces=cc"), vec!["Channel", "Sol Ring", "Wastes"]);
    assert_eq!(names(&conn, "produces=g"), vec!["Forest", "Llanowar Elves"]);
    assert!(names(&conn, "produces>=g").contains(&"Birds of Paradise".to_string()));
    assert_eq!(names(&conn, "produces=c"), vec!["Channel", "Sol Ring", "Wastes"]);
    assert!(names(&conn, "cast:r").contains(&"Lightning Bolt".to_string()));
    assert!(!names(&conn, "cast:r").contains(&"Counterspell".to_string()));
    assert_eq!(
        names(&conn, "tou=mv"),
        vec!["Birds of Paradise", "Delver of Secrets // Insectile Aberration", "Emrakul, the Aeons Torn", "Grizzly Bears", "Llanowar Elves"]
    );
}

#[test]
fn grammar_sets_rarity_legality_prints_and_watermark() {
    let (conn, _d, _p) = setup();
    assert_eq!(names(&conn, "s:m10"), vec!["Lightning Bolt"]);
    assert_eq!(names(&conn, "s:m10,m11"), vec!["Lightning Bolt"]);
    let dom = names(&conn, "s:dom");
    assert!(dom.contains(&"Llanowar Elves".to_string()));
    assert!(dom.contains(&"Teferi, Hero of Dominaria".to_string()));
    assert_eq!(names(&conn, "r:mythic"), vec!["Emrakul, the Aeons Torn", "Teferi, Hero of Dominaria"]);
    assert!(names(&conn, "r>=rare").contains(&"Black Lotus".to_string()));
    assert!(names(&conn, "r>=mythic").len() == 2);
    assert_eq!(names(&conn, "cn=146"), vec!["Lightning Bolt"]);
    assert_eq!(names(&conn, "s:m10 cn=146"), vec!["Lightning Bolt"]);
    let old = names(&conn, "year<1995");
    assert_eq!(old, vec!["Black Lotus", "Channel", "Sol Ring"]);
    assert_eq!(names(&conn, "b:Innistrad"), vec!["Delver of Secrets // Insectile Aberration", "Snapcaster Mage"]);
    assert_eq!(names(&conn, "w:izzet"), vec!["Izzet Charm"]);
    assert_eq!(names(&conn, "w:*"), vec!["Izzet Charm"]);
    assert_eq!(names(&conn, "prints=3"), vec!["Lightning Bolt"]);
    assert!(names(&conn, "sets=2").contains(&"Sol Ring".to_string()));
    assert_eq!(names(&conn, "f:standard"), vec!["Forest", "Island"]);
    assert!(names(&conn, "f:modern").contains(&"Lightning Bolt".to_string()));
    assert!(!names(&conn, "f:modern").contains(&"Black Lotus".to_string()));
    let banned_commander = names(&conn, "banned:commander");
    assert_eq!(
        banned_commander,
        vec!["Black Lotus", "Channel", "Emrakul, the Aeons Torn"]
    );
    let restricted_vintage = names(&conn, "restricted:vintage");
    assert_eq!(restricted_vintage, vec!["Black Lotus", "Channel", "Gitaxian Probe"]);
    assert!(names(&conn, "legal:vintage").contains(&"Black Lotus".to_string()) == false);
    assert_eq!(names(&conn, "banned:pioneer"), vec!["Gitaxian Probe"]);
    assert_eq!(names(&conn, "layout:transform"), vec!["Delver of Secrets // Insectile Aberration"]);
    assert_eq!(names(&conn, "r:common s:dom"), vec!["Forest", "Island", "Llanowar Elves"]);
}

#[test]
fn sort_pagination_metadata_and_random() {
    let (conn, _d, _p) = setup();
    let by_mv_desc = names(&conn, "t:creature sort:-mv");
    assert_eq!(by_mv_desc.first().unwrap(), "Emrakul, the Aeons Torn");
    assert_eq!(by_mv_desc.last().unwrap(), "Llanowar Elves");
    let by_name = names(&conn, "t:creature sort:name");
    let mut sorted = by_name.clone();
    sorted.sort_by_key(|n| fold_text(n));
    assert_eq!(by_name, sorted);
    let rev = names(&conn, "t:creature sort:name direction:desc");
    let mut expect = by_name.clone();
    expect.reverse();
    assert_eq!(rev, expect);
    let sort_check = names(&conn, "r>=rare sort:rarity");
    assert_eq!(sort_check.first().unwrap(), "Abrupt Decay");
    assert_eq!(sort_check.last().unwrap(), "Teferi, Hero of Dominaria");
    // Random sort is deterministic for a fixed seed.
    let q = parse_query("t:creature sort:random").unwrap();
    let a: Vec<String> = execute_search(&conn, &q, 42).unwrap().hits.into_iter().map(|h| h.card.name).collect();
    let b: Vec<String> = execute_search(&conn, &q, 42).unwrap().hits.into_iter().map(|h| h.card.name).collect();
    assert_eq!(a, b);
    assert_eq!(a.len(), 8);
    // metadata parse
    let parsed = parse_query("t:goblin sort:-mv direction:asc view:checklist unique:prints").unwrap();
    assert_eq!(parsed.meta.sort.as_deref(), Some("-mv"));
    assert_eq!(parsed.meta.direction.as_deref(), Some("asc"));
    assert_eq!(parsed.meta.view.as_deref(), Some("checklist"));
    // random hit deterministic and valid
    let h1 = random_hit(&conn, 123).unwrap().unwrap();
    let h2 = random_hit(&conn, 123).unwrap().unwrap();
    assert_eq!(h1.card.oracle_id, h2.card.oracle_id);
    assert_eq!(h1.printing, h2.printing);
    let h3 = random_hit(&conn, 124).unwrap().unwrap();
    assert!(!h3.card.name.is_empty());
}

#[test]
fn card_detail_printings_legalities_rulings_prices() {
    let (conn, _d, _p) = setup();
    let (card, selected) = lookup_printing(&conn, "M10", "146").unwrap().unwrap();
    assert_eq!(card.name, "Lightning Bolt");
    assert_eq!(selected.set, "m10");
    assert_eq!(card.printings.len(), 3);
    assert_eq!(card.rulings.len(), 2);
    assert_eq!(card.legalities.get("modern").map(|s| s.as_str()), Some("legal"));
    assert_eq!(card.legalities.get("standard").map(|s| s.as_str()), Some("not_legal"));
    let sets = sets_map(&conn).unwrap();
    let detail = card_detail_value(&card, &selected, &sets);
    assert_eq!(detail["prices"]["usd"], "0.50");
    assert_eq!(detail["image_path"], Value::Null);
    assert_eq!(detail["printings"].as_array().unwrap().len(), 3);
    assert!(detail["printings"].as_array().unwrap().iter().any(|p| p["set"] == "2xm" && p["prices"]["usd"] == "3.25"));
    assert_eq!(detail["rulings"].as_array().unwrap().len(), 2);
    assert_eq!(detail["legalities"]["pauper"], "legal");
    let api = upstream_card_json(&card, &selected);
    assert_eq!(api["name"], "Lightning Bolt");
    assert_eq!(api["mana_cost"], "{R}");
    assert_eq!(api["typeline"], "Instant");
    assert_eq!(api["image_path"], Value::Null);
    assert_eq!(api["card_path"], "/card/m10/146");
    assert_eq!(api["text"], "Lightning Bolt deals 3 damage to any target.");
    assert!(lookup_printing(&conn, "m10", "999").unwrap().is_none());
    // Price display for another card and printings with null prices
    let (lotus, lotus_p) = lookup_printing(&conn, "lea", "232").unwrap().unwrap();
    assert_eq!(lotus_p.price_usd.as_deref(), Some("19999.00"));
    assert_eq!(lotus_p.price_usd_foil, None);
    assert_eq!(lotus.legalities.get("vintage").map(|s| s.as_str()), Some("restricted"));
}

#[test]
fn sets_formats_autocomplete_and_fts() {
    let (conn, _d, _p) = setup();
    let sets = sets_value(&conn).unwrap();
    assert_eq!(sets["count"], 20);
    let dom = set_detail_value(&conn, "DOM").unwrap().unwrap();
    assert!(dom["card_count"].as_u64().unwrap() >= 4);
    assert!(set_detail_value(&conn, "nope").unwrap().is_none());
    let formats = formats_value(&conn).unwrap();
    assert_eq!(formats["count"], 7);
    let modern = format_detail_value(&conn, "modern").unwrap().unwrap();
    assert!(modern["legal_count"].as_u64().unwrap() > 0);
    assert!(modern["banned"].as_array().unwrap().iter().any(|c| c["name"] == "Gitaxian Probe"));
    let commander = format_detail_value(&conn, "Commander").unwrap().unwrap();
    assert!(commander["banned"].as_array().unwrap().iter().any(|c| c["name"] == "Black Lotus"));
    let vintage = format_detail_value(&conn, "vintage").unwrap().unwrap();
    assert_eq!(vintage["restricted"].as_array().unwrap().len(), 3);
    assert!(format_detail_value(&conn, "unknown").unwrap().is_none());
    let ac = autocomplete(&conn, "light", 10).unwrap();
    assert_eq!(ac[0]["name"], "Lightning Bolt");
    let ac2 = autocomplete(&conn, "gob", 1).unwrap();
    assert_eq!(ac2.len(), 1);
    assert_eq!(ac2[0]["name"], "Goblin Guide");
    assert!(autocomplete(&conn, "", 10).unwrap().is_empty());
    let fts = fts_search(&conn, "lightning", 10).unwrap();
    assert_eq!(fts[0]["name"], "Lightning Bolt");
    let fts2 = fts_search(&conn, "draw a card", 10).unwrap();
    assert!(!fts2.is_empty());
    assert!(fts_search(&conn, "!!!", 10).is_err());
    assert_eq!(fts_match_query("Lightning Bolt").unwrap(), "\"lightning\"* \"bolt\"*");
    assert_eq!(fold_text("Ætherøß"), "aetheross");
}

#[test]
fn import_export_roundtrip_and_validation() {
    let (conn, _d, _path) = setup();
    let export = export_state(&conn).unwrap();
    let text = serde_json::to_string(&export).unwrap();
    let dir2 = TempDir::new().unwrap();
    let conn2 = port_core::open_db(dir2.path(), &[("0001_init", MIGRATION_SQL)]).unwrap();
    seed_if_empty(&conn2, dir2.path()).unwrap();
    let before = provenance_value(dir2.path())["count"].as_u64().unwrap();
    let summary = import_any(&conn2, dir2.path(), &text, "test:roundtrip", Some("rt")).unwrap();
    assert!(summary.imported);
    assert_eq!(summary.card_count, 24);
    assert_eq!(summary.set_count, 20);
    assert_eq!(summary.version, "rt");
    assert!(provenance_value(dir2.path())["count"].as_u64().unwrap() > before);
    assert_eq!(names(&conn2, "lightning"), vec!["Lightning Bolt"]);
    assert_eq!(status_value(&conn2, dir2.path()).unwrap()["cards"], 24);
    // Importing a subset fixture replaces the catalogue.
    let subset = json!({
        "schema": FIXTURE_SCHEMA,
        "sets": [{"code":"tst","name":"Test Set","released_at":"2025-01-01","set_type":"expansion","block":null}],
        "cards": [{
            "oracle_id":"p29-test-card","name":"Test Card","mana_cost":"{1}","mana_value":1.0,
            "colors":[],"color_identity":[],"type_line":"Artifact","types":["artifact"],
            "supertypes":[],"subtypes":[],"oracle_text":"Test.","flavor_text":"","layout":"normal",
            "power":null,"toughness":null,"loyalty":null,"keywords":[],
            "legalities":{"standard":"legal"},"rulings":[],
            "printings":[{"set":"tst","collector_number":"1","rarity":"common","artist":"Tester"}]
        }]
    });
    let s2 = import_any(&conn2, dir2.path(), &subset.to_string(), "test:subset", None).unwrap();
    assert_eq!(s2.card_count, 1);
    assert_eq!(names(&conn2, "t:artifact"), vec!["Test Card"]);
    // Validation errors
    let err = import_any(&conn2, dir2.path(), "not json", "test", None).unwrap_err().to_string();
    assert!(err.contains("bad_query"), "{err}");
    let wrong = import_any(&conn2, dir2.path(), r#"{"schema":"wrong"}"#, "test", None).unwrap_err().to_string();
    assert!(wrong.contains("bad_request"), "{wrong}");
    let empty = import_any(&conn2, dir2.path(), r#"{"schema":"port-p29-magic-search-engine.fixture.v1","cards":[]}"#, "test", None).unwrap_err().to_string();
    assert!(empty.contains("bad_query"), "{empty}");
    let missing_print = json!({"schema":FIXTURE_SCHEMA,"sets":[{"code":"x","name":"X","released_at":"2020-01-01","set_type":"core","block":null}],"cards":[{"oracle_id":"o","name":"N","mana_cost":"","mana_value":0.0,"type_line":"Land","printings":[]}]});
    let mp = parse_fixture_json(&missing_print.to_string()).unwrap_err().to_string();
    assert!(mp.contains("bad_query"), "{mp}");
    // Export again keeps the imported subset.
    let exp2 = export_state(&conn2).unwrap();
    assert_eq!(exp2["fixture"]["cards"].as_array().unwrap().len(), 1);
}

#[test]
fn expected_fixture_bytes_match_upstream_shapes() {
    let (conn, _d, _p) = setup();
    let (card, selected) = lookup_printing(&conn, "m10", "146").unwrap().unwrap();
    let card_json = serde_json::to_string(&upstream_card_json(&card, &selected)).unwrap();
    assert_eq!(card_json, FIXTURE_EXPECTED_CARD);
    let q = parse_query("lightning bolt").unwrap();
    let outcome = execute_search(&conn, &q, 0).unwrap();
    let cards: Vec<Value> = outcome
        .hits
        .iter()
        .map(|h| upstream_card_json(&h.card, &h.printing))
        .collect();
    let search_json = serde_json::to_string(&json!({
        "cards": cards,
        "total": cards.len(),
        "warnings": Value::Null
    }))
    .unwrap();
    assert_eq!(search_json, FIXTURE_EXPECTED_SEARCH);
}

#[test]
fn query_descriptions_artist_slugs_and_decklist_parser() {
    let q = parse_query("lightning bolt").unwrap();
    assert_eq!(
        describe_query(&q.expr),
        "the name includes \"lightning\" and the name includes \"bolt\""
    );
    let q = parse_query("t:creature -mv>=2").unwrap();
    assert_eq!(
        describe_query(&q.expr),
        "the card types include \"creature\" and it is not the case that the mana value is at least 2"
    );
    let q = parse_query("f:modern r>=rare").unwrap();
    assert_eq!(
        describe_query(&q.expr),
        "the card is legal or restricted in Modern and the rarity is at least rare"
    );
    let q = parse_query("t:goblin OR t:elf").unwrap();
    assert_eq!(
        describe_query(&q.expr),
        "the card types include \"goblin\" or the card types include \"elf\""
    );
    let q = parse_query("c=wu").unwrap();
    assert_eq!(describe_query(&q.expr), "the colors are exactly WU");
    assert_eq!(describe_query(&parse_query("mv<=2").unwrap().expr), "the mana value is at most 2");
    assert!(describe_query(&parse_query("").unwrap().expr).is_empty());
    assert_eq!(artist_slug("3°C"), "3_c");
    assert_eq!(artist_slug("Fixture Artist A"), "fixture_artist_a");
    assert_eq!(artist_slug("A. M. Sartor"), "a_m_sartor");
    let lines = parse_decklist("4 Lightning Bolt\n2x Forest (DOM) 277\nSideboard\n1 Lightning Bolt [M10]\n// comment\n");
    assert_eq!(
        lines,
        vec![
            DeckLine { quantity: 4, name: "Lightning Bolt".into(), set: None, number: None, sideboard: false },
            DeckLine { quantity: 2, name: "Forest".into(), set: Some("dom".into()), number: Some("277".into()), sideboard: false },
            DeckLine { quantity: 1, name: "Lightning Bolt".into(), set: Some("m10".into()), number: None, sideboard: true },
        ]
    );
}

#[test]
fn query_text_edge_cases_and_provenance_hash() {
    let (conn, _dir, _path) = setup();
    assert_eq!(names(&conn, "name:\"Lightning Bolt\""), vec!["Lightning Bolt"]);
    assert_eq!(names(&conn, "!Delver of Secrets // Insectile Aberration"), vec!["Delver of Secrets // Insectile Aberration"]);
    assert_eq!(names(&conn, "!Insectile Aberration // Delver of Secrets"), vec!["Delver of Secrets // Insectile Aberration"]);
    assert!(names(&conn, "!Alive // Well").is_empty());
    assert_eq!(names(&conn, "\"delver of secrets\""), vec!["Delver of Secrets // Insectile Aberration"]);
    assert_eq!(names(&conn, "o:\"~ deals 3 damage\""), vec!["Lightning Bolt"]);
    assert_eq!(names(&conn, "t:instant, t:sorcery").len(), 10);
    // Query with Unicode dash and empty whitespace
    let q = parse_query("  t:goblin  ").unwrap();
    assert_eq!(q.text, "t:goblin");
    assert!(parse_query("   ").unwrap().expr == Expr::None);
    // Provenance sha matches fixture hash
    let prov = provenance_value(&_path);
    let first = &prov["entries"][0];
    assert_eq!(first["sha256"], fixture_hashes()[0].1);
    assert_eq!(first["bytes"], FIXTURE_CARDS.len());
    // Search result hit carries matched printings only.
    let outcome = search_query(&conn, "s:m10", 0).unwrap();
    assert_eq!(outcome.hits.len(), 1);
    assert_eq!(outcome.hits[0].printings.len(), 1);
    assert_eq!(outcome.hits[0].printings[0].set, "m10");
    let all = search_query(&conn, "lightning", 0).unwrap();
    assert_eq!(all.hits[0].printings.len(), 3);
    assert_eq!(all.hits[0].printing.set, "2xm");
}
