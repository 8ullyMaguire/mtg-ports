use super::*;
use crate::core::{self, build_deck, parse_catalog, parse_deck_input, parse_deck_json,
    parse_deck_text, parse_grp_map, parse_player_log, resolve_deck, search_cards,
    validate_parsed_log, validate_search_options, DeckSpec, SearchOptions};
use serde_json::json;
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;

fn fixture_parsed() -> core::ParsedLog {
    parse_player_log(FIXTURE_LOG)
}

fn fixture_map() -> BTreeMap<u32, String> {
    parse_grp_map(FIXTURE_MAP).unwrap()
}

fn fixture_catalog() -> Vec<core::CatalogCard> {
    parse_catalog(FIXTURE_CATALOG).unwrap()
}

fn seeded_store() -> (tempfile::TempDir, Connection, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_path_buf();
    let conn = open_db(&dir, &[MIGRATION]).unwrap();
    seed_if_empty(&conn, &dir).unwrap();
    (tmp, conn, dir)
}

fn deck_by_id<'a>(decks: &'a [core::ParsedDeck], id: &str) -> &'a core::ParsedDeck {
    decks
        .iter()
        .find(|d| d.id == id)
        .unwrap_or_else(|| panic!("deck {id} missing"))
}

#[test]
fn p20_fixture_log_import_and_parsing() {
    let parsed = fixture_parsed();
    assert_eq!(parsed.lines_scanned, 15);
    assert_eq!(parsed.inventory_records, 1);
    assert_eq!(parsed.deck_records, 2);
    assert_eq!(parsed.match_records, 3);
    assert_eq!(parsed.records, 6);
    assert_eq!(parsed.duplicate_matches, 1);
    assert_eq!(parsed.skipped_records, 2);
    assert_eq!(parsed.collection.len(), 10, "distinct grpIds");
    assert_eq!(parsed.collection.values().sum::<u32>(), 56, "collection copies");
    assert_eq!(parsed.collection.get(&9999), Some(&1));
    assert_eq!(parsed.wildcards.len(), 4);
    assert_eq!(parsed.wildcards.get("Common"), Some(&3));
    assert_eq!(parsed.wildcards.get("Uncommon"), Some(&1));
    assert_eq!(parsed.wildcards.get("Rare"), Some(&2));
    assert_eq!(parsed.wildcards.get("Mythic"), Some(&0));
    assert_eq!(parsed.wildcards.values().sum::<u32>(), 6);
    assert_eq!(parsed.boosters.get("ELD"), Some(&3));
    assert_eq!(parsed.boosters.get("M20"), Some(&1));
    assert_eq!(parsed.boosters.values().sum::<u32>(), 4);
    assert_eq!(parsed.vault_progress, 42.5);

    // Nested `request` -> `Payload` JSON-string shape.
    let inventory = json!({
        "InventoryInfo": {
            "Cards": {"1001": 5},
            "WildCard": {"Common": 2, "Mythic": 1},
            "Boosters": [{"SetCode": "m21", "Count": 2}],
            "VaultProgress": 7.25
        }
    })
    .to_string();
    let payload = json!({"Payload": inventory}).to_string();
    let line = json!({"request": payload}).to_string();
    let nested = parse_player_log(&line);
    assert_eq!(nested.collection.get(&1001), Some(&5));
    assert_eq!(nested.collection.len(), 1);
    assert_eq!(nested.wildcards.get("Common"), Some(&2));
    assert_eq!(nested.wildcards.get("Mythic"), Some(&1));
    assert_eq!(nested.boosters.get("M21"), Some(&2));
    assert_eq!(nested.vault_progress, 7.25);
    assert_eq!(nested.inventory_records, 1);

    // Direct inventory payload (already unwrapped) is also accepted.
    let direct = json!({"Cards": {"1002": 9}, "Vault": {"progress": 3.5}}).to_string();
    let direct_parsed = parse_player_log(&direct);
    assert_eq!(direct_parsed.collection.get(&1002), Some(&9));
    assert_eq!(direct_parsed.vault_progress, 3.5);

    assert!(validate_parsed_log(&parsed).is_ok());
    let empty = parse_player_log("");
    assert!(validate_parsed_log(&empty).unwrap_err().starts_with("bad_log"));
    let garbage = parse_player_log("nothing useful here\n{\"foo\": 1}\n");
    assert!(validate_parsed_log(&garbage).unwrap_err().starts_with("bad_log"));
}

#[test]
fn p20_decks_and_matches_dedupe() {
    let parsed = fixture_parsed();
    let burn = deck_by_id(&parsed.decks, "deck-burn");
    assert_eq!(burn.name, "Bolt Burn");
    assert_eq!(burn.main.values().sum::<u32>(), 36);
    assert_eq!(burn.sideboard.values().sum::<u32>(), 2);
    assert_eq!(burn.main.get(&1001), Some(&4));
    assert_eq!(burn.main.get(&1002), Some(&20));
    assert_eq!(burn.sideboard.get(&1006), Some(&2));
    let stompy = deck_by_id(&parsed.decks, "deck-stompy");
    assert_eq!(stompy.name, "Green Stompy");
    assert_eq!(stompy.main.values().sum::<u32>(), 28);
    assert!(stompy.sideboard.is_empty());

    let ids: Vec<&str> = parsed.matches.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, vec!["m-1", "m-2", "m-3"]);
    let teams: Vec<u32> = parsed.matches.iter().map(|m| m.winning_team).collect();
    assert_eq!(teams, vec![1, 2, 1]);
    assert_eq!(parsed.matches.iter().filter(|m| m.winning_team == 1).count(), 2);
    assert_eq!(parsed.matches.iter().filter(|m| m.winning_team == 2).count(), 1);
    assert!(parsed.matches.iter().all(|m| m.id != "m-4"));

    // Alternative card-list shapes: object rows, map rows, wrapper + config matchId.
    let inner = json!({
        "DeckSummaries": [{
            "DeckId": "d-shape",
            "Name": "Shape Deck",
            "CardsMain1": [{"cardId": 1001, "qty": 2}, {"grpId": 1009, "quantity": 1}],
            "CardsSideboard": {"1002": 3}
        }],
        "MatchGameRoomStateChangedEvent": {
            "matchGameRoom": {
                "stateType": "MatchGameRoomStateType_MatchCompleted",
                "gameRoomConfig": {
                    "matchId": "cfg-match",
                    "reservedPlayers": [{"eventId": "QuickDraft"}]
                },
                "finalMatchResult": {"winningTeamId": 2}
            }
        }
    })
    .to_string();
    let payload = json!({"Payload": inner}).to_string();
    let line = json!({"CurrentModule": "Mixed", "Payload": payload}).to_string();
    let shape = parse_player_log(&line);
    assert_eq!(shape.decks.len(), 1);
    let deck = &shape.decks[0];
    assert_eq!(deck.id, "d-shape");
    assert_eq!(deck.main.get(&1001), Some(&2));
    assert_eq!(deck.main.get(&1009), Some(&1));
    assert_eq!(deck.sideboard.get(&1002), Some(&3));
    assert_eq!(shape.matches.len(), 1);
    assert_eq!(shape.matches[0].id, "cfg-match");
    assert_eq!(shape.matches[0].winning_team, 2);
    assert_eq!(shape.matches[0].event_id.as_deref(), Some("QuickDraft"));
}

#[test]
fn p20_map_and_catalog_validation() {
    let map = fixture_map();
    assert_eq!(map.len(), 11);
    assert_eq!(map.get(&1001).map(|s| s.as_str()), Some("Lightning Bolt"));
    let catalog = fixture_catalog();
    assert_eq!(catalog.len(), 11);
    let bolt = catalog.iter().find(|c| c.grp_id == 1001).unwrap();
    assert_eq!(bolt.name, "Lightning Bolt");
    assert_eq!(bolt.rarity.as_deref(), Some("common"));
    assert_eq!(bolt.set_code.as_deref(), Some("M10"));
    assert_eq!(bolt.mana_value, Some(1.0));

    assert!(parse_grp_map("{\"x\": 1}").unwrap_err().starts_with("bad_map"));
    assert!(parse_grp_map("not json").unwrap_err().starts_with("bad_map"));
    assert!(parse_grp_map("{\"1001\": \"  \"}").unwrap_err().starts_with("bad_map"));
    assert!(parse_grp_map("{\"1001\": 4}").unwrap_err().starts_with("bad_map"));

    assert!(parse_catalog("{\"cards\": []}").unwrap_err().starts_with("bad_catalog"));
    let dup = r#"{"cards":[
        {"grp_id":1,"name":"A","rarity":"common"},
        {"grp_id":1,"name":"B","rarity":"common"}
    ]}"#;
    assert!(parse_catalog(dup).unwrap_err().contains("duplicate"));
    let bad_rarity = r#"{"cards":[{"grp_id":1,"name":"A","rarity":"special"}]}"#;
    assert!(parse_catalog(bad_rarity).unwrap_err().starts_with("bad_catalog"));
    let array_form = r#"[{"grp_id":1,"name":"A","rarity":"rare","set_code":"abc"}]"#;
    let parsed = parse_catalog(array_form).unwrap();
    assert_eq!(parsed[0].set_code.as_deref(), Some("ABC"));
}

#[test]
fn p20_search_filters_sort_and_limits() {
    let catalog = fixture_catalog();
    let map = fixture_map();
    let collection = fixture_parsed().collection;

    let opts = SearchOptions {
        q: Some("bolt".into()),
        ..Default::default()
    };
    let result = search_cards(&catalog, &collection, &map, &opts);
    assert_eq!(result.total, 1);
    assert_eq!(result.cards[0].grp_id, 1001);
    assert_eq!(result.cards[0].name.as_deref(), Some("Lightning Bolt"));
    assert_eq!(result.cards[0].owned, 2);

    let multi = SearchOptions {
        q: Some("lightning bolt".into()),
        ..Default::default()
    };
    assert_eq!(search_cards(&catalog, &collection, &map, &multi).total, 1);
    let none = SearchOptions {
        q: Some("bolt xyz".into()),
        ..Default::default()
    };
    assert_eq!(search_cards(&catalog, &collection, &map, &none).total, 0);

    let owned = SearchOptions {
        owned: true,
        ..Default::default()
    };
    let result = search_cards(&catalog, &collection, &map, &owned);
    assert_eq!(result.total, 10, "owned cards including unmapped 9999");
    assert!(result.cards.iter().all(|c| c.owned > 0));
    assert_eq!(result.cards.last().unwrap().grp_id, 9999);
    assert!(result.cards.last().unwrap().name.is_none());

    let mythic = SearchOptions {
        owned: true,
        rarity: Some("mythic".into()),
        ..Default::default()
    };
    let result = search_cards(&catalog, &collection, &map, &mythic);
    assert_eq!(result.total, 2);
    let names: Vec<&str> = result
        .cards
        .iter()
        .map(|c| c.name.as_deref().unwrap())
        .collect();
    assert_eq!(names, vec!["Seasoned Pyromancer", "Wrenn and Six"]);

    let common = SearchOptions {
        rarity: Some("common".into()),
        ..Default::default()
    };
    assert_eq!(search_cards(&catalog, &collection, &map, &common).total, 7);
    let m10 = SearchOptions {
        set_code: Some("m10".into()),
        ..Default::default()
    };
    assert_eq!(search_cards(&catalog, &collection, &map, &m10).total, 8);

    let limited = SearchOptions {
        limit: Some(2),
        ..Default::default()
    };
    let result = search_cards(&catalog, &collection, &map, &limited);
    assert_eq!(result.total, 12);
    assert_eq!(result.cards.len(), 2);
    assert_eq!(result.cards[0].name.as_deref(), Some("Craw Wurm"));
    assert_eq!(result.cards[1].name.as_deref(), Some("Forest"));

    assert!(validate_search_options(&SearchOptions {
        rarity: Some("bogus".into()),
        ..Default::default()
    })
    .unwrap_err()
    .starts_with("bad_query"));
    assert!(validate_search_options(&SearchOptions {
        limit: Some(0),
        ..Default::default()
    })
    .is_err());
    assert!(validate_search_options(&SearchOptions {
        limit: Some(501),
        ..Default::default()
    })
    .is_err());
}

#[test]
fn p20_deck_import_text_json_and_errors() {
    let map = fixture_map();
    let catalog = fixture_catalog();

    let text = "# comment\nDeck\n4 Lightning Bolt (M10) 123 *F*\n2x Ponder\n4 Grizzly Bears\n\nSideboard\n1 Supreme Verdict\n";
    let raw = parse_deck_input(text, "Text Deck").unwrap();
    let spec = resolve_deck(raw, &map, &catalog, "Text Deck").unwrap();
    assert_eq!(spec.id.as_deref(), Some("deck-text-deck"));
    assert_eq!(spec.name, "Text Deck");
    assert_eq!(spec.main.get(&1001), Some(&4));
    assert_eq!(spec.main.get(&1008), Some(&2));
    assert_eq!(spec.main.get(&1009), Some(&4));
    assert_eq!(spec.sideboard.get(&1006), Some(&1));
    assert_eq!(spec.main.values().sum::<u32>(), 10);
    assert_eq!(spec.sideboard.values().sum::<u32>(), 1);

    let json_text = r#"{
        "id": "deck-json",
        "name": "JSON Deck",
        "main": {"Lightning Bolt": 4, "1002": 2},
        "sideboard": [{"name": "Supreme Verdict", "qty": 1}]
    }"#;
    let raw = parse_deck_input(json_text, "Fallback").unwrap();
    let spec = resolve_deck(raw, &map, &catalog, "Fallback").unwrap();
    assert_eq!(spec.id.as_deref(), Some("deck-json"));
    assert_eq!(spec.name, "JSON Deck");
    assert_eq!(spec.main.get(&1001), Some(&4));
    assert_eq!(spec.main.get(&1002), Some(&2));
    assert_eq!(spec.sideboard.get(&1006), Some(&1));

    let pair_json = r#"{"name":"Pair Deck","main":[[1001,3],[1002,10]],"sideboard":[[1006,2]]}"#;
    let raw = parse_deck_input(pair_json, "Fallback").unwrap();
    let spec = resolve_deck(raw, &map, &catalog, "Fallback").unwrap();
    assert_eq!(spec.main.get(&1001), Some(&3));
    assert_eq!(spec.main.get(&1002), Some(&10));
    assert_eq!(spec.sideboard.get(&1006), Some(&2));

    assert!(parse_deck_text("4 Nonexistent Card\n", "Bad").is_ok());
    let raw = parse_deck_text("4 Nonexistent Card\n", "Bad").unwrap();
    assert!(resolve_deck(raw, &map, &catalog, "Bad")
        .unwrap_err()
        .starts_with("bad_deck"));
    assert!(parse_deck_text("", "Empty").unwrap_err().starts_with("bad_deck"));
    assert!(parse_deck_text("Commander\n1 Lightning Bolt", "C").unwrap_err().starts_with("bad_deck"));
    assert!(parse_deck_text("0 Lightning Bolt\n", "Zero").unwrap_err().starts_with("bad_deck"));
    assert!(parse_deck_text("4\n", "NoName").unwrap_err().starts_with("bad_deck"));
    assert!(parse_deck_json(r#"{"name":"X","main":[{"name":"Lightning Bolt","qty":0}]}"#)
        .unwrap_err()
        .starts_with("bad_deck"));
    assert!(parse_deck_json("not json").unwrap_err().starts_with("bad_deck"));
    assert!(parse_deck_json(r#"{"name":"Empty"}"#).unwrap_err().starts_with("bad_deck"));
}

#[test]
fn p20_deckbuild_bolt_burn_and_stompy_exact() {
    let (_tmp, conn, _dir) = seeded_store();
    let map = load_grp_map(&conn).unwrap();
    let catalog = load_catalog(&conn).unwrap();
    let collection = load_collection(&conn).unwrap();
    let wildcards = load_wildcards(&conn).unwrap();

    let burn = load_deck_by_id(&conn, "deck-burn").unwrap().unwrap();
    let burn_spec = DeckSpec {
        id: Some(burn.id.clone()),
        name: burn.name.clone(),
        main: burn.main.clone(),
        sideboard: burn.sideboard.clone(),
    };
    let result = build_deck(&burn_spec, &collection, &map, &catalog, &wildcards);
    assert_eq!(result.object, "deckbuild");
    assert_eq!(result.deck_id.as_deref(), Some("deck-burn"));
    assert_eq!(result.deck_name, "Bolt Burn");
    assert_eq!(result.desired_main, 36);
    assert_eq!(result.desired_sideboard, 2);
    assert_eq!(result.desired_total, 38);
    assert_eq!(result.owned_main, 31);
    assert_eq!(result.owned_sideboard, 2);
    assert_eq!(result.owned_total, 33);
    assert_eq!(result.coverage_pct, 86.8);
    assert_eq!(result.basics_needed, 2);
    assert_eq!(result.collection_copies, 56);
    assert_eq!(result.wildcards_total, 6);
    assert!(!result.craftable);
    assert!(result.unresolved_grp_ids.is_empty());
    assert_eq!(result.missing.len(), 3);
    let bolt_missing = result
        .missing
        .iter()
        .find(|m| m.grp_id == 1001)
        .unwrap();
    assert_eq!(bolt_missing.qty, 2);
    assert_eq!(bolt_missing.zone, "main");
    assert_eq!(bolt_missing.rarity.as_deref(), Some("common"));
    assert!(!bolt_missing.basic);
    assert_eq!(bolt_missing.name.as_deref(), Some("Lightning Bolt"));
    let mountain_missing = result.missing.iter().find(|m| m.grp_id == 1002).unwrap();
    assert_eq!(mountain_missing.qty, 2);
    assert!(mountain_missing.basic);
    let wrenn_missing = result.missing.iter().find(|m| m.grp_id == 1005).unwrap();
    assert_eq!(wrenn_missing.qty, 1);
    assert_eq!(wrenn_missing.rarity.as_deref(), Some("mythic"));
    assert_eq!(result.missing.iter().map(|m| m.qty).sum::<u32>(), 5);

    assert_eq!(result.wildcard_plan.len(), 4);
    let plan = |tier: &str| {
        result
            .wildcard_plan
            .iter()
            .find(|w| w.rarity == tier)
            .unwrap()
    };
    assert_eq!(plan("common").needed, 2);
    assert_eq!(plan("common").available, 3);
    assert_eq!(plan("common").shortfall, 0);
    assert!(plan("common").craftable);
    assert_eq!(plan("uncommon").needed, 0);
    assert_eq!(plan("rare").needed, 0);
    assert_eq!(plan("mythic").needed, 1);
    assert_eq!(plan("mythic").available, 0);
    assert_eq!(plan("mythic").shortfall, 1);
    assert!(!plan("mythic").craftable);

    assert_eq!(result.suggestions.len(), 1);
    assert_eq!(result.suggestions[0].name, "Seasoned Pyromancer");
    assert_eq!(result.suggestions[0].grp_id, 1007);
    assert_eq!(result.suggestions[0].qty_owned, 1);
    assert_eq!(result.suggestions[0].rarity.as_deref(), Some("mythic"));
    assert_eq!(result.suggestions[0].set_code.as_deref(), Some("MH1"));

    let stompy = load_deck_by_id(&conn, "deck-stompy").unwrap().unwrap();
    let stompy_spec = DeckSpec {
        id: Some(stompy.id.clone()),
        name: stompy.name.clone(),
        main: stompy.main.clone(),
        sideboard: stompy.sideboard.clone(),
    };
    let result = build_deck(&stompy_spec, &collection, &map, &catalog, &wildcards);
    assert_eq!(result.desired_total, 28);
    assert_eq!(result.owned_total, 24);
    assert_eq!(result.coverage_pct, 85.7);
    assert_eq!(result.basics_needed, 2);
    assert!(result.craftable);
    let common = result
        .wildcard_plan
        .iter()
        .find(|w| w.rarity == "common")
        .unwrap();
    assert_eq!(common.needed, 2);
    assert_eq!(common.available, 3);
    assert_eq!(common.shortfall, 0);
    assert!(result.unresolved_grp_ids.is_empty());
    let names: Vec<&str> = result
        .suggestions
        .iter()
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(
        names,
        vec![
            "Lightning Bolt",
            "Ponder",
            "Raging Goblin",
            "Supreme Verdict",
            "Seasoned Pyromancer",
            "Wrenn and Six"
        ]
    );
}

#[test]
fn p20_deckbuild_allocation_and_unknown_grp() {
    let map = fixture_map();
    let catalog = fixture_catalog();
    let mut collection = BTreeMap::new();
    collection.insert(1001u32, 2u32);
    let wildcards: BTreeMap<String, u32> = [("Common".to_string(), 1)].into_iter().collect();
    let mut main = BTreeMap::new();
    main.insert(1001u32, 3u32);
    let mut side = BTreeMap::new();
    side.insert(1001u32, 2u32);
    let spec = DeckSpec {
        id: Some("deck-alloc".into()),
        name: "Allocation".into(),
        main,
        sideboard: side,
    };
    let result = build_deck(&spec, &collection, &map, &catalog, &wildcards);
    assert_eq!(result.desired_total, 5);
    assert_eq!(result.owned_main, 2);
    assert_eq!(result.owned_sideboard, 0);
    assert_eq!(result.owned_total, 2);
    assert_eq!(result.coverage_pct, 40.0);
    let main_missing = result
        .missing
        .iter()
        .find(|m| m.zone == "main")
        .unwrap();
    let side_missing = result
        .missing
        .iter()
        .find(|m| m.zone == "sideboard")
        .unwrap();
    assert_eq!(main_missing.qty, 1);
    assert_eq!(side_missing.qty, 2);
    let common = result
        .wildcard_plan
        .iter()
        .find(|w| w.rarity == "common")
        .unwrap();
    assert_eq!(common.needed, 3);
    assert_eq!(common.available, 1);
    assert_eq!(common.shortfall, 2);
    assert!(!result.craftable);

    let mut main = BTreeMap::new();
    main.insert(9999u32, 1u32);
    let spec = DeckSpec {
        id: Some("deck-unknown".into()),
        name: "Unknown".into(),
        main,
        sideboard: BTreeMap::new(),
    };
    let result = build_deck(&spec, &collection, &map, &catalog, &wildcards);
    assert_eq!(result.unresolved_grp_ids, vec![9999]);
    let missing = &result.missing[0];
    assert_eq!(missing.grp_id, 9999);
    assert!(missing.name.is_none());
    assert!(missing.rarity.is_none());
    let unknown = result
        .wildcard_plan
        .iter()
        .find(|w| w.rarity == "unknown")
        .unwrap();
    assert_eq!(unknown.needed, 1);
    assert_eq!(unknown.available, 0);
    assert_eq!(unknown.shortfall, 1);
    assert!(!unknown.craftable);
    assert!(!result.craftable);
}

#[test]
fn p20_storage_roundtrip_import_export_provenance() {
    let (_tmp, conn, dir) = seeded_store();

    let collection = collection_value(&conn).unwrap();
    assert_eq!(collection["copies"], 56);
    assert_eq!(collection["distinct"], 10);
    assert_eq!(collection["cards"].as_array().unwrap().len(), 10);
    assert_eq!(collection["unresolved_grp_ids"], json!([9999]));
    assert_eq!(collection["wildcard_total"], 6);
    assert_eq!(collection["wildcards"]["Common"], 3);
    assert_eq!(collection["wildcards"]["Mythic"], 0);
    assert_eq!(collection["boosters"].as_array().unwrap().len(), 2);
    assert_eq!(collection["booster_total"], 4);
    assert_eq!(collection["vault_progress"], 42.5);
    let bolt = collection["cards"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["grp_id"] == 1001)
        .unwrap();
    assert_eq!(bolt["name"], "Lightning Bolt");
    assert_eq!(bolt["qty"], 2);
    let unmapped = collection["cards"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["grp_id"] == 9999)
        .unwrap();
    assert!(unmapped["name"].is_null());

    let decks = decks_value(&conn).unwrap();
    assert_eq!(decks["count"], 2);
    let burn = decks["decks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == "deck-burn")
        .unwrap();
    assert_eq!(burn["main_count"], 36);
    assert_eq!(burn["sideboard_count"], 2);
    assert_eq!(burn["main"][0]["name"], "Lightning Bolt");
    assert_eq!(burn["main"][0]["qty"], 4);

    let matches = matches_value(&conn).unwrap();
    assert_eq!(matches["count"], 3);
    assert_eq!((matches["wins"].as_u64(), matches["losses"].as_u64(), matches["draws"].as_u64()), (Some(2), Some(1), Some(0)));
    assert_eq!(matches["matches"][0]["result"], "win");
    assert_eq!(matches["matches"][1]["result"], "loss");

    assert_eq!(catalog_value(&conn).unwrap()["count"], 11);
    let stats = stats_value(&conn).unwrap();
    assert_eq!(stats["collection_copies"], 56);
    assert_eq!(stats["decks"], 2);
    assert_eq!(stats["matches"], 3);
    assert_eq!(stats["imports"], 1);

    let prov = provenance_value(&dir).unwrap();
    assert_eq!(prov["records"].as_array().unwrap().len(), 3);
    assert_eq!(prov["imports"], 0);
    assert_eq!(prov["embedded_fixtures"].as_array().unwrap().len(), 3);
    let prov_path = dir.join("provenance.jsonl");
    assert_eq!(fs::metadata(&prov_path).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(fs::metadata(port_core::db_path(&dir)).unwrap().permissions().mode() & 0o777, 0o600);

    let export_path = dir.join("snapshot.json");
    let exported = export_snapshot_file(&conn, &export_path).unwrap();
    assert_eq!(exported["object"], "export");
    assert_eq!(exported["exported"]["collection_copies"], 56);
    assert_eq!(exported["exported"]["decks"], 2);
    assert_eq!(exported["exported"]["matches"], 3);
    let snapshot_text = fs::read_to_string(&export_path).unwrap();
    let snapshot: Value = serde_json::from_str(&snapshot_text).unwrap();
    assert_eq!(snapshot["schema"], "port-p20-mtgap.snapshot.v1");
    assert_eq!(snapshot["collection"]["copies"], 56);
    assert_eq!(snapshot["decks"].as_array().unwrap().len(), 2);
    assert_eq!(snapshot["matches"].as_array().unwrap().len(), 3);
    assert_eq!(snapshot["catalog"].as_array().unwrap().len(), 11);
    assert_eq!(snapshot["grp_map"]["1001"], "Lightning Bolt");
    assert_eq!(fs::metadata(&export_path).unwrap().permissions().mode() & 0o777, 0o600);
}

#[test]
fn p20_storage_custom_imports_and_roundtrip() {
    let (_tmp, conn, dir) = seeded_store();

    let custom_inner = json!({
        "InventoryInfo": {
            "Cards": {"1001": 4, "1012": 1},
            "WildCard": {"Common": 1, "Mythic": 2},
            "Boosters": [{"SetCode": "M21", "Count": 2}],
            "VaultProgress": 10.0
        },
        "DeckSummaries": [{
            "DeckId": "deck-custom",
            "Name": "Custom Deck",
            "CardsMain1": [[1001, 4]],
            "CardsSideboard": [[1006, 1]]
        }],
        "MatchGameRoomStateChangedEvent": {
            "matchGameRoom": {
                "matchId": "m-1",
                "stateType": "MatchCompleted",
                "finalMatchResult": {"winningTeamId": 1}
            }
        }
    })
    .to_string();
    let second_inner = json!({
        "MatchGameRoomStateChangedEvent": {
            "matchGameRoom": {
                "matchId": "m-9",
                "stateType": "MatchCompleted",
                "finalMatchResult": {"winningTeamId": 1}
            }
        }
    })
    .to_string();
    let custom_log = format!(
        "{}\n{}\n",
        json!({"Payload": custom_inner}).to_string(),
        json!({"Payload": second_inner}).to_string()
    );
    let summary = import_log_text(&conn, &dir, &custom_log, "test:custom").unwrap();
    assert_eq!(summary["collection_replaced"], true);
    assert_eq!(summary["collection_copies"], 5);
    assert_eq!(summary["collection_distinct"], 2);
    assert_eq!(summary["wildcard_total"], 3);
    assert_eq!(summary["booster_total"], 2);
    assert_eq!(summary["vault_progress"], 10.0);
    assert_eq!(summary["decks_imported"], 1);
    assert_eq!(summary["matches_added"], 1);
    assert_eq!(summary["matches_duplicate"], 1);
    assert_eq!(summary["records"], 4);

    let collection = collection_value(&conn).unwrap();
    assert_eq!(collection["copies"], 5);
    assert_eq!(collection["distinct"], 2);
    assert_eq!(collection["unresolved_grp_ids"], json!([1012]));
    assert_eq!(collection["wildcards"], json!({"Common": 1, "Mythic": 2}));
    assert_eq!(collection["boosters"], json!([{"set_code": "M21", "count": 2}]));
    assert_eq!(collection["vault_progress"], 10.0);

    let matches = matches_value(&conn).unwrap();
    assert_eq!(matches["count"], 4);
    assert_eq!((matches["wins"].as_u64(), matches["losses"].as_u64(), matches["draws"].as_u64()), (Some(3), Some(1), Some(0)));
    let decks = decks_value(&conn).unwrap();
    assert_eq!(decks["count"], 3);
    let custom = decks["decks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == "deck-custom")
        .unwrap();
    assert_eq!(custom["main_count"], 4);
    assert_eq!(custom["sideboard_count"], 1);
    assert_eq!(custom["source"], "test:custom");
    assert_eq!(provenance_value(&dir).unwrap()["records"].as_array().unwrap().len(), 4);
    assert_eq!(provenance_value(&dir).unwrap()["imports"], 1);

    let deck_summary = import_deck_text(
        &conn,
        &dir,
        "4 Lightning Bolt (M10) 123 *F*\n\nSideboard\n1 Supreme Verdict\n",
        "Test Deck",
        "test:deck",
    )
    .unwrap();
    assert_eq!(deck_summary["id"], "deck-test-deck");
    assert_eq!(deck_summary["main_count"], 4);
    assert_eq!(deck_summary["sideboard_count"], 1);
    let detail = load_deck_by_id(&conn, "deck-test-deck").unwrap().unwrap();
    let detail_value = deck_detail_value(&conn, &detail).unwrap();
    assert_eq!(detail_value["main"][0]["name"], "Lightning Bolt");
    assert_eq!(detail_value["main"][0]["grp_id"], 1001);
    assert_eq!(detail_value["sideboard"][0]["name"], "Supreme Verdict");

    let map_summary =
        import_map_text(&conn, &dir, r#"{"2001":"Opt"}"#, "test:map").unwrap();
    assert_eq!(map_summary["entries"], 1);
    let opt_summary =
        import_deck_text(&conn, &dir, "2 Opt\n", "Opt Deck", "test:opt-deck").unwrap();
    assert_eq!(opt_summary["id"], "deck-opt-deck");
    let opt = load_deck_by_id(&conn, "deck-opt-deck").unwrap().unwrap();
    let opt_value = deck_detail_value(&conn, &opt).unwrap();
    assert_eq!(opt_value["main"][0]["grp_id"], 2001);
    assert_eq!(opt_value["main"][0]["name"], "Opt");
    let opt_search = search_value(
        &conn,
        &SearchOptions {
            q: Some("opt".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(opt_search["total"], 1);
    assert_eq!(opt_search["cards"][0]["name"], "Opt");
    assert_eq!(opt_search["cards"][0]["owned"], 0);

    assert!(import_log_text(&conn, &dir, "junk\n", "test:bad-log")
        .unwrap_err()
        .to_string()
        .starts_with("bad_log"));
    assert!(import_deck_text(&conn, &dir, "4 Nonexistent Card\n", "Bad", "test:bad")
        .unwrap_err()
        .to_string()
        .starts_with("bad_deck"));
    assert!(import_map_text(&conn, &dir, "{\"x\":1}", "test:bad-map")
        .unwrap_err()
        .to_string()
        .starts_with("bad_map"));

    // Seeding is idempotent once any import exists.
    let before = collection_value(&conn).unwrap();
    seed_if_empty(&conn, &dir).unwrap();
    assert_eq!(collection_value(&conn).unwrap(), before);

    let export_path = dir.join("snapshot.json");
    let exported = export_snapshot_file(&conn, &export_path).unwrap();
    assert_eq!(exported["bytes"], fs::read_to_string(&export_path).unwrap().len());
    let snapshot: Value =
        serde_json::from_str(&fs::read_to_string(&export_path).unwrap()).unwrap();
    assert_eq!(snapshot["schema"], "port-p20-mtgap.snapshot.v1");
    assert_eq!(snapshot["collection"]["copies"], 5);
    assert_eq!(snapshot["decks"].as_array().unwrap().len(), 5);
    assert_eq!(snapshot["matches"].as_array().unwrap().len(), 4);
    assert_eq!(snapshot["grp_map"]["2001"], "Opt");
    assert_eq!(fs::metadata(&export_path).unwrap().permissions().mode() & 0o777, 0o600);

    let bad_options = search_value(
        &conn,
        &SearchOptions {
            rarity: Some("bogus".into()),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert!(bad_options.to_string().starts_with("bad_query"));
    let api = map_anyhow_error(anyhow!("not_found: nope"));
    assert_eq!(api.0, StatusCode::NOT_FOUND);
    assert_eq!(api.1 .0["code"], "not_found");
    let api = map_anyhow_error(anyhow!("bad_query: nope"));
    assert_eq!(api.0, StatusCode::BAD_REQUEST);
    assert_eq!(api.1 .0["code"], "bad_query");
}

#[test]
fn p20_cli_flags_payload_shapes_and_embedded_assets() {
    use clap::CommandFactory;
    let cli = Cli::try_parse_from([
        "port-p20-mtgap",
        "--headless",
        "--data-dir",
        "/tmp/p20-test",
        "search",
        "--q",
        "bolt",
        "--owned",
        "--limit",
        "5",
    ])
    .unwrap();
    assert!(cli.headless);
    assert_eq!(cli.data_dir.as_deref(), Some(Path::new("/tmp/p20-test")));
    match cli.command {
        Some(Command::Search(args)) => {
            assert_eq!(args.q.as_deref(), Some("bolt"));
            assert!(args.owned);
            assert_eq!(args.limit, Some(5));
        }
        _ => panic!("expected search command"),
    }
    let cli = Cli::try_parse_from(["port-p20-mtgap", "deckbuild", "--deck-id", "deck-burn"])
        .unwrap();
    match cli.command {
        Some(Command::Deckbuild { deck_id, deck, .. }) => {
            assert_eq!(deck_id.as_deref(), Some("deck-burn"));
            assert!(deck.is_none());
        }
        _ => panic!("expected deckbuild command"),
    }
    let cli = Cli::try_parse_from([
        "port-p20-mtgap",
        "--import",
        "player.log",
        "--export",
        "snapshot.json",
        "import-log",
        "player.log",
        "--grp-map",
        "grp-map.json",
    ])
    .unwrap();
    assert_eq!(cli.import.as_deref(), Some(Path::new("player.log")));
    assert_eq!(cli.export.as_deref(), Some(Path::new("snapshot.json")));
    assert!(matches!(
        cli.command,
        Some(Command::ImportLog { grp_map: Some(_), .. })
    ));
    assert!(matches!(
        Cli::try_parse_from(["port-p20-mtgap", "boosters"]).unwrap().command,
        Some(Command::Boosters)
    ));
    assert!(Cli::try_parse_from(["port-p20-mtgap", "search", "--limit", "nope"]).is_err());
    assert!(Cli::try_parse_from(["port-p20-mtgap", "deckbuild"]).is_ok());
    Cli::command().debug_assert();

    let html = String::from_utf8(CrateAssets::get("index.html").unwrap().data.to_vec()).unwrap();
    assert!(html.contains("P20 mtgap local port"));
    assert!(html.contains("<form"));
    assert!(html.contains("<label"));
    assert!(html.contains("Player.log"));
    assert!(html.contains("/app.js"));
    assert!(html.contains("/style.css"));
    assert!(!html.contains("http://") && !html.contains("https://"));
    assert!(html.contains("aria-label"));
    // Shell parity with the observed original: tabbed nav views, settings panels,
    // live status regions and deckbuild plan container.
    assert!(html.contains("Welcome back, Planeswalker"));
    assert!(html.contains("data-view=\"home\""));
    assert!(html.contains("data-view=\"decks\""));
    assert!(html.contains("data-view=\"history\""));
    assert!(html.contains("data-view=\"collection\""));
    assert!(html.contains("data-view=\"settings\""));
    assert!(html.contains(">MY DECKS<"));
    assert!(html.contains(">HISTORY<"));
    assert!(html.contains(">COLLECTION<"));
    assert!(html.contains("data-settings-panel=\"logs\""));
    assert!(html.contains("id=\"history-stats\""));
    assert!(html.contains("id=\"deckbuild-view\""));
    assert!(html.contains("id=\"toast\""));
    assert!(html.contains("aria-live=\"polite\""));

    let js = String::from_utf8(CrateAssets::get("app.js").unwrap().data.to_vec()).unwrap();
    assert!(js.contains("/api/import-log"));
    assert!(js.contains("/api/cards"));
    assert!(js.contains("/api/deckbuild"));
    assert!(js.contains("/api/decks"));
    assert!(js.contains("/api/collection"));
    assert!(js.contains("/api/matches"));
    assert!(js.contains("function renderDeckbuild"));
    assert!(js.contains("function switchView"));
    assert!(js.contains("function showToast"));
    assert!(!js.contains("http://") && !js.contains("https://"));

    let css = String::from_utf8(CrateAssets::get("style.css").unwrap().data.to_vec()).unwrap();
    assert!(css.contains("focus-visible"));
    // Observed dark-theme palette tokens and responsive overflow guards.
    assert!(css.contains("--panel: #202021"));
    assert!(css.contains("--accent: #aabedf"));
    assert!(css.contains("--heading: #b7c89e"));
    assert!(css.contains("overflow-x: auto"));
    assert!(css.contains("@media (max-width: 760px)"));
    assert!(!css.contains("http://") && !css.contains("https://"));
    assert!(port_ui::asset_count() > 0);
}
