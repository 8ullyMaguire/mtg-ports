use super::*;
use serde_json::Value;
use std::fs;

fn fixture() -> Vec<Card> {
    embedded_cards().expect("embedded fixture parses")
}

fn search(cards: &[Card], f: impl FnOnce(&mut SearchQuery)) -> Value {
    let mut q = SearchQuery::default();
    f(&mut q);
    search_cards(cards, q).expect("search succeeds")
}

fn ids(v: &Value) -> Vec<String> {
    v["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["_id"].as_str().unwrap().to_string())
        .collect()
}

fn facet_count(facets: &Value, key: &str, value: &str) -> u64 {
    facets[key]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["value"] == value)
        .map(|b| b["count"].as_u64().unwrap())
        .unwrap_or(0)
}

#[test]
fn fixture_parses_with_derived_fields_and_hashes() {
    let cards = fixture();
    assert_eq!(cards.len(), 12);
    assert_eq!(cards.iter().map(|c| c.printings.len()).sum::<usize>(), 20);
    assert_eq!(cards.iter().map(|c| c.rulings.len()).sum::<usize>(), 10);
    let bolt = find_card(&cards, "lightning-bolt").unwrap();
    assert_eq!(bolt.name, "Lightning Bolt");
    assert_eq!(bolt.types, vec!["Instant"]);
    assert_eq!(bolt.colors, vec!["R"]);
    assert_eq!(bolt.nameless_text, "~ deals 3 damage to any target.");
    assert_eq!(bolt.reminderless_text, "~ deals 3 damage to any target.");
    assert!(card_formats(bolt).iter().any(|f| f == "legacy"));
    assert!(!card_formats(bolt).iter().any(|f| f == "standard"));
    let sol = find_card(&cards, "sol-ring").unwrap();
    let banned = card_banned_restricted(sol);
    assert!(banned.contains(&"legacy:banned".to_string()));
    assert!(banned.contains(&"vintage:restricted".to_string()));
    let fire = find_card(&cards, "fire-ice").unwrap();
    assert_eq!(fire.types, vec!["Instant"]);
    assert_eq!(fire.nameless_text.matches('~').count(), 1);
    let hashes = fixture_hashes();
    assert_eq!(hashes.len(), 3);
    assert_eq!(hashes[0].1, port_core::sha256_hex(FIXTURE_CARDS.as_bytes()));
    assert_eq!(hashes[1].1, port_core::sha256_hex(FIXTURE_EXPECTED_SEARCH.as_bytes()));
    assert_eq!(hashes[2].1, port_core::sha256_hex(MIGRATION_SQL.as_bytes()));
}

#[test]
fn query_grammar_boolean_prefix_phrase_precedence_and_errors() {
    let cards = fixture();
    let bolt = find_card(&cards, "lightning-bolt").unwrap();
    let fire = find_card(&cards, "fire-ice").unwrap();
    let llanowar = find_card(&cards, "llanowar-elves").unwrap();

    let expr = parse_query("(fire OR ice) AND NOT sword", QueryOp::And).unwrap().unwrap();
    assert!(expr_matches(&expr, fire, MatchField::Name));
    assert!(!expr_matches(&expr, bolt, MatchField::Name));
    let not_expr = parse_query("(fire OR ice) AND NOT fire", QueryOp::And).unwrap().unwrap();
    assert!(!expr_matches(&not_expr, fire, MatchField::Name));

    let prefix = parse_query("ll*", QueryOp::And).unwrap().unwrap();
    assert!(expr_matches(&prefix, llanowar, MatchField::Name));
    assert!(!expr_matches(&prefix, bolt, MatchField::Name));
    let phrase = parse_query("\"lightning bolt\"", QueryOp::And).unwrap().unwrap();
    assert!(expr_matches(&phrase, bolt, MatchField::Name));
    assert!(!expr_matches(&phrase, fire, MatchField::Name));

    let default_and = parse_query("lightning bolt", QueryOp::And).unwrap().unwrap();
    assert!(expr_matches(&default_and, bolt, MatchField::Name));
    let default_and_miss = parse_query("lightning elf", QueryOp::And).unwrap().unwrap();
    assert!(!expr_matches(&default_and_miss, bolt, MatchField::Name));
    let default_or = parse_query("lightning elf", QueryOp::Or).unwrap().unwrap();
    assert!(expr_matches(&default_or, bolt, MatchField::Name));

    // AND binds tighter than OR: lightning OR (bolt AND xyz) on Lightning Bolt.
    let precedence = parse_query("lightning OR bolt AND xyz", QueryOp::And).unwrap().unwrap();
    assert!(expr_matches(&precedence, bolt, MatchField::Name));

    // Rules-text anonymous card-name marker ~.
    let oracle = parse_query("~ deals 3", QueryOp::And).unwrap().unwrap();
    assert!(expr_matches(&oracle, bolt, MatchField::Oracle));
    assert!(!expr_matches(&oracle, llanowar, MatchField::Oracle));

    for bad in [
        "\"unterminated",
        "(fire",
        "fire)",
        "AND fire",
        "",
        "\"\"",
        "a AND",
        "*",
    ] {
        let res = parse_query(bad, QueryOp::And);
        if bad.is_empty() {
            assert!(res.unwrap().is_none());
        } else {
            let err = res.unwrap_err();
            assert!(err.starts_with("bad_query"), "bad={bad} err={err}");
        }
    }
    assert_eq!(strip_reminders("Draw a card. (Then discard a card.)"), "Draw a card.");
    assert_eq!(strip_reminders("A (nested (reminder)) B"), "A B");
    assert_eq!(anonymize_name("Lightning Bolt", "Lightning Bolt deals 3."), "~ deals 3.");
}

#[test]
fn payload_normalization_accepts_fixture_es_hits_and_jsonl_and_rejects_bad() {
    let arr = parse_cards_payload(r#"[{"name":"Smoke","type_line":"Instant","mana_cost":"{R}","colors":["R"],"legalities":{"legacy":"legal"},"printings":[{"multiverseid":9001,"set_code":"TST","set_name":"Test Set","rarity":"COMMON","medPrice":1.25}]}]"#).unwrap();
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0].id, "smoke");
    assert_eq!(arr[0].printings[0].rarity, "common");
    assert_eq!(arr[0].printings[0].med_price, Some(1.25));
    assert_eq!(arr[0].colors, vec!["R"]);

    let es = parse_cards_payload(r#"{"hits":{"hits":[{"_source":{"name":"ES Card","type":"Creature — Elf","manaCost":"{1}{G}","colorIdentity":"G","legalities":{"modern":"legal"},"multiverseids":[{"multiverseId":9002,"setCode":"TST","setName":"Test Set","rarity":"uncommon","artist":"A"}]}}]}}"#).unwrap();
    assert_eq!(es.len(), 1);
    assert_eq!(es[0].types, vec!["Creature"]);
    assert_eq!(es[0].subtypes, vec!["Elf"]);
    assert_eq!(es[0].color_identity, vec!["G"]);
    assert_eq!(es[0].printings[0].set_code, "TST");

    let jsonl = parse_cards_payload("{\"name\":\"One\",\"type_line\":\"Land\",\"printings\":[{\"multiverseid\":1,\"set_code\":\"A\",\"set_name\":\"A\",\"rarity\":\"common\"}]}\n{\"name\":\"Two\",\"type_line\":\"Sorcery\",\"printings\":[{\"multiverseid\":2,\"set_code\":\"B\",\"set_name\":\"B\",\"rarity\":\"rare\"}]}\n").unwrap();
    assert_eq!(jsonl.len(), 2);
    assert_eq!(jsonl[1].id, "two");

    for bad in [
        "",
        "not json",
        "{\"cards\":[]}",
        "{\"cards\":[{\"type_line\":\"Instant\"}]}",
        "{\"cards\":[{\"name\":\"No Printings\",\"type_line\":\"Instant\"}]}",
        "{\"cards\":[{\"name\":\"Dup\",\"type_line\":\"Instant\",\"printings\":[{\"multiverseid\":1,\"set_code\":\"A\",\"set_name\":\"A\",\"rarity\":\"common\"},{\"multiverseid\":1,\"set_code\":\"B\",\"set_name\":\"B\",\"rarity\":\"common\"}]}]}",
    ] {
        let err = parse_cards_payload(bad).unwrap_err();
        assert!(err.starts_with("bad_import"), "payload={bad} err={err}");
    }
}

#[test]
fn search_filters_sort_pagination_and_error_validation() {
    let cards = fixture();
    let bolt = search(&cards, |q| q.q = Some("bolt".to_string()));
    assert_eq!(bolt["total"], 1);
    assert_eq!(ids(&bolt), vec!["lightning-bolt"]);
    assert_eq!(bolt["hits"][0]["_source"]["manaCost"], "{R}");
    assert_eq!(bolt["hits"][0]["_source"]["multiverseids"][0]["setCode"], "LEA");
    assert_eq!(bolt["sort"], "relevance");
    assert_eq!(bolt["order"], "desc");

    // Colour AND vs OR vs only.
    let red = search(&cards, |q| q.colors = vec!["R".to_string()]);
    assert_eq!(red["total"], 2);
    assert!(ids(&red).contains(&"fire-ice".to_string()));
    let red_only = search(&cards, |q| {
        q.colors = vec!["R".to_string()];
        q.color_only = true;
    });
    assert_eq!(red_only["total"], 1);
    assert_eq!(ids(&red_only), vec!["lightning-bolt"]);
    let ru_and = search(&cards, |q| q.colors = vec!["R".to_string(), "U".to_string()]);
    assert_eq!(ru_and["total"], 1);
    assert_eq!(ids(&ru_and), vec!["fire-ice"]);
    let ru_or = search(&cards, |q| {
        q.colors = vec!["R".to_string(), "U".to_string()];
        q.color_op = "or".to_string();
    });
    assert_eq!(ru_or["total"], 4);

    // Identity facet uses colour identity (Steam Vents has U/R identity but colourless colours).
    let identity = search(&cards, |q| {
        q.color_identities = vec!["U".to_string(), "R".to_string()];
        q.identity_op = "or".to_string();
    });
    assert!(ids(&identity).contains(&"steam-vents".to_string()));

    // Set, format, rarity, type, cmc and paper price filters.
    let lea = search(&cards, |q| q.sets = vec!["LEA".to_string()]);
    assert_eq!(lea["total"], 6);
    let vintage = search(&cards, |q| q.formats = vec!["vintage".to_string()]);
    let vintage_ids = ids(&vintage);
    assert!(vintage_ids.contains(&"lightning-bolt".to_string()));
    assert!(!vintage_ids.contains(&"black-lotus".to_string()));
    assert!(!vintage_ids.contains(&"sol-ring".to_string()));
    let banned = search(&cards, |q| q.banned_restricted = vec!["legacy:banned".to_string()]);
    assert_eq!(banned["total"], 2);
    let rare = search(&cards, |q| q.rarities = vec!["rare".to_string()]);
    assert_eq!(rare["total"], 2);
    let creatures = search(&cards, |q| q.types = vec!["creature".to_string()]);
    assert_eq!(creatures["total"], 3);
    let cmc4 = search(&cards, |q| {
        q.cmc_min = Some(4.0);
        q.cmc_max = Some(4.0);
    });
    assert_eq!(cmc4["total"], 1);
    assert_eq!(ids(&cmc4), vec!["fire-ice"]);
    let cmc_min4 = search(&cards, |q| q.cmc_min = Some(4.0));
    assert!(ids(&cmc_min4).contains(&"fire-ice".to_string()));
    let cheap_paper = search(&cards, |q| q.paper_max = Some(0.25));
    assert_eq!(cheap_paper["total"], 4);
    assert!(ids(&cheap_paper).contains(&"llanowar-elves".to_string()));
    let cheap_mtgo = search(&cards, |q| q.mtgo_max = Some(0.01));
    assert!(cheap_mtgo["total"].as_u64().unwrap() >= 4);

    // Sorting and pagination.
    let rating = search(&cards, |q| {
        q.sort = "rating".to_string();
        q.order = "desc".to_string();
    });
    assert_eq!(ids(&rating)[0], "sol-ring");
    let cheapest = search(&cards, |q| {
        q.sort = "paper_price".to_string();
        q.order = "asc".to_string();
        q.limit = 200;
    });
    let prices: Vec<f64> = cheapest["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| {
            h["_source"]["multiverseids"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|p| p["medPrice"].as_f64())
                .fold(f64::MAX, f64::min)
        })
        .collect();
    assert!(prices.windows(2).all(|w| w[0] <= w[1]), "prices not sorted: {prices:?}");
    let paged = search(&cards, |q| {
        q.sort = "name".to_string();
        q.order = "asc".to_string();
        q.limit = 5;
        q.page = 2;
    });
    assert_eq!(paged["total"], 12);
    assert_eq!(paged["pages"], 3);
    assert_eq!(paged["hits"].as_array().unwrap().len(), 5);
    assert_eq!(ids(&paged)[0], "lightning-bolt");
    let beyond = search(&cards, |q| {
        q.page = 4;
        q.limit = 5;
    });
    assert_eq!(beyond["hits"].as_array().unwrap().len(), 0);

    // Errors.
    for mutator in [
        Box::new(|q: &mut SearchQuery| q.limit = 0) as Box<dyn Fn(&mut SearchQuery)>,
        Box::new(|q: &mut SearchQuery| q.limit = 201),
        Box::new(|q: &mut SearchQuery| q.page = 0),
        Box::new(|q: &mut SearchQuery| q.sort = "bogus".to_string()),
        Box::new(|q: &mut SearchQuery| q.order = "sideways".to_string()),
        Box::new(|q: &mut SearchQuery| q.color_op = "xor".to_string()),
        Box::new(|q: &mut SearchQuery| q.q = Some("\"bad".to_string())),
        Box::new(|q: &mut SearchQuery| {
            q.cmc_min = Some(3.0);
            q.cmc_max = Some(1.0);
        }),
    ] {
        let mut q = SearchQuery::default();
        mutator(&mut q);
        let err = search_cards(&cards, q).unwrap_err();
        assert!(err.starts_with("bad_query"), "err={err}");
    }
}

#[test]
fn facets_aggregate_all_matching_cards() {
    let cards = fixture();
    let facets = compute_facets(&cards);
    assert_eq!(facet_count(&facets, "colors", "R"), 2);
    assert_eq!(facet_count(&facets, "colors", "U"), 3);
    assert_eq!(facet_count(&facets, "colors", "G"), 2);
    assert_eq!(facet_count(&facets, "colors", "B"), 1);
    assert_eq!(facet_count(&facets, "colors", "Colourless"), 5);
    assert_eq!(facet_count(&facets, "rarities", "rare"), 2);
    assert_eq!(facet_count(&facets, "rarities", "uncommon"), 4);
    assert_eq!(facet_count(&facets, "sets", "Limited Edition Alpha"), 6);
    assert_eq!(facet_count(&facets, "set_codes", "LEA"), 6);
    assert_eq!(facet_count(&facets, "types", "instant"), 5);
    assert_eq!(facet_count(&facets, "subtypes", "elf"), 1);
    assert_eq!(facet_count(&facets, "banned_restricted", "legacy:banned"), 2);
    assert_eq!(facet_count(&facets, "cmc", "4"), 1);
    assert_eq!(facet_count(&facets, "formats", "legacy"), 10);
    assert_eq!(facet_count(&facets, "colour_count", "0"), 5);
}

#[test]
fn power_and_toughness_filters_and_facets() {
    let cards = fixture();
    let power_two = search(&cards, |q| q.powers = vec!["2".to_string()]);
    assert_eq!(power_two["total"], 1);
    assert_eq!(ids(&power_two), vec!["grizzly-bears"]);
    let toughness_two = search(&cards, |q| q.toughnesses = vec!["2".to_string()]);
    assert_eq!(toughness_two["total"], 2);
    let t2 = ids(&toughness_two);
    assert!(t2.contains(&"grizzly-bears".to_string()));
    assert!(t2.contains(&"ornithopter".to_string()));
    let both = search(&cards, |q| {
        q.powers = vec!["0".to_string()];
        q.toughnesses = vec!["2".to_string()];
    });
    assert_eq!(ids(&both), vec!["ornithopter"]);
    let or_power = search(&cards, |q| {
        q.powers = vec!["1".to_string(), "2".to_string()];
        q.power_op = "or".to_string();
    });
    assert_eq!(or_power["total"], 2);
    let and_power = search(&cards, |q| {
        q.powers = vec!["1".to_string(), "2".to_string()];
        q.power_op = "and".to_string();
    });
    assert_eq!(and_power["total"], 0);
    let toughness_one = search(&cards, |q| q.toughnesses = vec!["1".to_string()]);
    assert_eq!(ids(&toughness_one), vec!["llanowar-elves"]);
    // Facets expose the same buckets the filter panel renders.
    let facets = compute_facets(&cards);
    assert_eq!(facet_count(&facets, "powers", "2"), 1);
    assert_eq!(facet_count(&facets, "powers", "1"), 1);
    assert_eq!(facet_count(&facets, "powers", "0"), 1);
    assert_eq!(facet_count(&facets, "toughnesses", "2"), 2);
    assert_eq!(facet_count(&facets, "toughnesses", "1"), 1);
    assert_eq!(facet_count(&facets, "powers", "*"), 0);
    // Invalid operators are rejected like every other facet.
    let mut q = SearchQuery::default();
    q.power_op = "xor".to_string();
    assert!(search_cards(&cards, q).unwrap_err().starts_with("bad_query"));
    let mut q = SearchQuery::default();
    q.toughness_op = "xor".to_string();
    assert!(search_cards(&cards, q).unwrap_err().starts_with("bad_query"));
}

#[test]
fn sqlite_sidecar_files_are_private() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("data");
    fs::create_dir_all(&dir).unwrap();
    let _conn = open_store(&dir).unwrap();
    for name in ["port.sqlite3-wal", "port.sqlite3-shm"] {
        let path = dir.join(name);
        assert!(path.exists(), "expected WAL sidecar {name}");
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "{name} mode {mode:o}");
    }
}

#[test]
fn card_lookup_and_detail_json() {
    let cards = fixture();
    let card = find_card(&cards, "Lightning Bolt").unwrap();
    assert_eq!(card.id, "lightning-bolt");
    assert_eq!(find_card(&cards, "LIGHTNING-BOLT").unwrap().id, "lightning-bolt");
    assert_eq!(find_card(&cards, "no-such-card"), None);
    let detail = card_detail_json(card);
    assert_eq!(detail["object"], "card_detail");
    assert_eq!(detail["name"], "Lightning Bolt");
    assert_eq!(detail["legalities"]["modern"], "legal");
    assert_eq!(detail["printings"].as_array().unwrap().len(), 2);
    assert_eq!(detail["multiverseids"].as_array().unwrap().len(), 2);
    assert_eq!(detail["multiverseids"][0]["setCode"], "LEA");
    assert_eq!(detail["rulings"].as_array().unwrap().len(), 2);
    assert_eq!(detail["image"]["available"], false);
    assert_eq!(detail["image"]["reason"], "artwork_not_supplied");
}

#[test]
fn deals_quotes_savings_filters_and_validation() {
    let cards = fixture();
    assert_eq!(savings_pct(2.25, Some(5.0)), 55.0);
    assert_eq!(savings_pct(0.1, Some(0.4)), 75.0);
    assert_eq!(savings_pct(5.0, Some(5.0)), 0.0);
    assert_eq!(savings_pct(5.0, Some(0.0)), 0.0);

    let all = compute_deals(&cards, None).unwrap();
    assert_eq!(all["total"], 20);
    assert_eq!(all["count"], 20);
    assert_eq!(all["deals"][0]["name"], "Grizzly Bears");
    assert_eq!(all["deals"][0]["price"], 0.1);
    assert_eq!(all["deals"][0]["savings_pct"], 75.0);

    let cheap = compute_deals(&cards, Some(DealQuery { max_price: Some(0.25), ..Default::default() })).unwrap();
    assert_eq!(cheap["count"], 6);
    assert!(cheap["deals"].as_array().unwrap().iter().any(|d| d["set_code"] == "M19" && d["price"] == 0.25));

    let savings = compute_deals(&cards, Some(DealQuery { min_savings: Some(75.0), ..Default::default() })).unwrap();
    assert_eq!(savings["count"], 1);
    assert_eq!(savings["deals"][0]["name"], "Grizzly Bears");

    let mtgo = compute_deals(&cards, Some(DealQuery { mode: "mtgo".to_string(), max_price: Some(0.02), limit: 200, ..Default::default() })).unwrap();
    assert!(mtgo["count"].as_u64().unwrap() >= 3);
    let foil = compute_deals(&cards, Some(DealQuery { foil: true, set_code: Some("M10".to_string()), ..Default::default() })).unwrap();
    assert!(foil["deals"].as_array().unwrap().iter().any(|d| d["name"] == "Lightning Bolt" && d["price"] == 9.99));
    let limited = compute_deals(&cards, Some(DealQuery { limit: 3, ..Default::default() })).unwrap();
    assert_eq!(limited["count"], 3);
    assert_eq!(limited["total"], 20);

    let err = compute_deals(&cards, Some(DealQuery { mode: "bogus".to_string(), ..Default::default() })).unwrap_err();
    assert!(err.starts_with("bad_query"));
    let err = compute_deals(&cards, Some(DealQuery { limit: 0, ..Default::default() })).unwrap_err();
    assert!(err.starts_with("bad_query"));
    let err = compute_deals(&cards, Some(DealQuery { max_price: Some(-1.0), ..Default::default() })).unwrap_err();
    assert!(err.starts_with("bad_query"));
}

#[test]
fn alert_evaluation_matches_boundaries_and_new_detection() {
    let cards = fixture();
    let spec = AlertSpec {
        name: "Bolt deal".to_string(),
        query: SearchQuery { q: Some("bolt".to_string()), ..Default::default() },
        max_price: Some(2.25),
    };
    let matches = alert_matches(&cards, &spec).unwrap();
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].card_id, "lightning-bolt");
    assert_eq!(matches[0].cheapest_price, 2.25);
    assert_eq!(matches[0].set_code, "M10");

    let strict = AlertSpec { max_price: Some(2.2), ..spec.clone() };
    assert!(alert_matches(&cards, &strict).unwrap().is_empty());

    let red = AlertSpec {
        name: "Red".to_string(),
        query: SearchQuery { colors: vec!["R".to_string()], ..Default::default() },
        max_price: None,
    };
    let red_matches = alert_matches(&cards, &red).unwrap();
    assert_eq!(red_matches.len(), 2);
    assert_eq!(red_matches[0].card_id, "fire-ice");
    assert_eq!(red_matches[1].card_id, "lightning-bolt");

    let mut seen = HashSet::new();
    let first = diff_new_matches(&matches, &seen);
    assert_eq!(first.len(), 1);
    seen.insert("lightning-bolt".to_string());
    let second = diff_new_matches(&matches, &seen);
    assert_eq!(second.len(), 0);

    let bad = AlertSpec { name: " ".to_string(), ..Default::default() };
    assert!(validate_alert_spec(&bad).unwrap_err().starts_with("bad_request"));
    let bad = AlertSpec { name: "X".to_string(), max_price: Some(-1.0), ..Default::default() };
    assert!(validate_alert_spec(&bad).unwrap_err().starts_with("bad_query"));
    let bad = AlertSpec {
        name: "X".to_string(),
        query: SearchQuery { q: Some("\"oops".to_string()), ..Default::default() },
        max_price: None,
    };
    assert!(validate_alert_spec(&bad).unwrap_err().starts_with("bad_query"));
}

#[test]
fn sqlite_store_seed_search_facets_deals_alerts_import_export_and_fts() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("data");
    fs::create_dir_all(&dir).unwrap();
    let conn = open_store(&dir).unwrap();
    let counts = status_counts(&conn).unwrap();
    assert_eq!(counts.cards, 12);
    assert_eq!(counts.printings, 20);
    assert_eq!(counts.imports, 1);
    assert_eq!(counts.alerts, 0);
    assert!(dir.join("provenance.jsonl").exists());
    let prov = provenance_entries(&dir).unwrap();
    assert_eq!(prov.len(), 1);
    assert_eq!(prov[0]["source"], "embedded:fixtures/cards.json");
    assert_eq!(prov[0]["sha256"], port_core::sha256_hex(FIXTURE_CARDS.as_bytes()));

    // Real SQLite FTS5 table is populated and drives name query scoring.
    let fts_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM cards_fts WHERE cards_fts MATCH 'lightning'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(fts_count, 1);
    let fts_fire: i64 = conn
        .query_row("SELECT COUNT(*) FROM cards_fts WHERE cards_fts MATCH 'name : (fire OR ice)'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(fts_fire, 1);

    let mut query = SearchQuery { q: Some("bolt".to_string()), ..Default::default() };
    query.limit = 12;
    let result = search_db(&conn, query.clone()).unwrap();
    assert_eq!(result["total"], 1);
    assert_eq!(ids(&result), vec!["lightning-bolt"]);
    assert!(result["hits"][0]["_score"].as_f64().unwrap() > 0.0);

    let mut facet_q = SearchQuery::default();
    facet_q.colors = vec!["R".to_string()];
    let facets = facets_db(&conn, facet_q).unwrap();
    assert_eq!(facets["total"], 2);
    assert_eq!(facet_count(&facets["facets"], "colors", "R"), 2);

    let detail = card_detail_db(&conn, "Counter spell").unwrap_err();
    assert!(detail.to_string().starts_with("not_found"));
    let detail = card_detail_db(&conn, "Counterspell").unwrap();
    assert_eq!(detail["printings"].as_array().unwrap().len(), 2);

    let deals = deals_db(&conn, Some(DealQuery { max_price: Some(0.25), ..Default::default() })).unwrap();
    assert_eq!(deals["count"], 6);

    // Batch import with provenance and export round-trip.
    let custom = r#"{"cards":[{"name":"Smoke Card","mana_cost":"{1}{R}","type_line":"Sorcery","oracle_text":"Smoke Card deals 1 damage.","colors":["R"],"legalities":{"legacy":"legal"},"rulings":[{"date":"2026-01-01","text":"Smoke ruling."}],"printings":[{"multiverseid":9901,"set_code":"SMK","set_name":"Smoke Set","rarity":"common","med_price":1.5,"hi_price":3.0}]}]}"#;
    let imported = import_payload(&conn, &dir, custom, "smoke:custom").unwrap();
    assert_eq!(imported["imported"], 1);
    assert_eq!(imported["cards_total"], 13);
    assert_eq!(imported["sha256"], port_core::sha256_hex(custom.as_bytes()));
    assert!(provenance_entries(&dir).unwrap().iter().any(|e| e["source"] == "smoke:custom"));
    let smoke = search_db(&conn, SearchQuery { q: Some("smoke".to_string()), ..Default::default() }).unwrap();
    assert_eq!(smoke["total"], 1);
    assert_eq!(smoke["hits"][0]["_source"]["namelessText"], "~ deals 1 damage.");
    assert!(card_detail_db(&conn, "smoke-card").unwrap()["rulings"].as_array().unwrap().len() == 1);

    let exported = export_payload(&conn).unwrap();
    assert_eq!(exported["schema"], "port-p30-mtg-hunter.export.v1");
    assert_eq!(exported["cards"].as_array().unwrap().len(), 13);
    let exported_text = serde_json::to_string(&exported).unwrap();
    let reparsed = parse_cards_payload(&exported_text).unwrap();
    assert_eq!(reparsed.len(), 13);

    let dir2 = tmp.path().join("data2");
    fs::create_dir_all(&dir2).unwrap();
    let conn2 = open_store(&dir2).unwrap();
    let imported2 = import_payload(&conn2, &dir2, &exported_text, "smoke:roundtrip").unwrap();
    assert_eq!(imported2["imported"], 13);
    let smoke2 = search_db(&conn2, SearchQuery { q: Some("smoke".to_string()), ..Default::default() }).unwrap();
    assert_eq!(smoke2["total"], 1);
    let err = import_payload(&conn2, &dir2, "{\"cards\":[{\"name\":\"Bad\"}]}", "smoke:bad").unwrap_err();
    assert!(err.to_string().starts_with("bad_import"));

    // Alerts persistence, new-match tracking, and delete.
    let spec = AlertSpec {
        name: "Bolt deal".to_string(),
        query: SearchQuery { q: Some("bolt".to_string()), ..Default::default() },
        max_price: Some(2.25),
    };
    let created = create_alert(&conn, spec.clone()).unwrap();
    assert_eq!(created["name"], "Bolt deal");
    let id = created["id"].as_i64().unwrap();
    assert!(create_alert(&conn, spec).unwrap_err().to_string().starts_with("bad_request"));
    let listed = list_alerts(&conn).unwrap();
    assert_eq!(listed["count"], 1);
    let first_check = check_alert(&conn, id).unwrap();
    assert_eq!(first_check["total_matches"], 1);
    assert_eq!(first_check["new_count"], 1);
    assert_eq!(first_check["matches"][0]["card_id"], "lightning-bolt");
    let second_check = check_alert(&conn, id).unwrap();
    assert_eq!(second_check["total_matches"], 1);
    assert_eq!(second_check["new_count"], 0);
    assert_eq!(get_alert(&conn, id).unwrap()["match_count"], 1);
    let all = check_all_alerts(&conn).unwrap();
    assert_eq!(all["checked"], 1);
    assert_eq!(all["total_new"], 0);
    let deleted = delete_alert(&conn, id).unwrap();
    assert_eq!(deleted["deleted"], true);
    assert!(delete_alert(&conn, id).unwrap_err().to_string().starts_with("not_found"));
    assert_eq!(list_alerts(&conn).unwrap()["count"], 0);

    // Invalid query error prefix from DB search path.
    let err = search_db(&conn, SearchQuery { limit: 0, ..Default::default() }).unwrap_err();
    assert!(err.to_string().starts_with("bad_query"));
}
