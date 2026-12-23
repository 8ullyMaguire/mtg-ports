use super::*;
use crate::core::*;
use crate::store::*;
use serde_json::json;
use std::collections::BTreeMap;

fn temp_store() -> (tempfile::TempDir, Store) {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    (tmp, store)
}

fn fixture_catalog() -> Catalog {
    Catalog::parse(FIXTURE_CARDS).unwrap()
}

fn fixture_deck_text() -> String {
    FIXTURE_SAMPLE_DECK.to_string()
}

fn create_test_room(
    store: &Store,
    code: &str,
    kind: &str,
    password: Option<&str>,
    max_seats: Option<usize>,
    starting_life: Option<i64>,
    self_play: bool,
) -> Value {
    store
        .create_room(
            code,
            Some("Test Room"),
            kind,
            password,
            max_seats,
            starting_life,
            self_play,
            "host",
            Some("Host"),
        )
        .unwrap()
}

fn action(store: &Store, code: &str, body: Value) -> Value {
    store.room_action(code, &body).unwrap()
}

// ---------------------------------------------------------------------------
// P24a: mtgas
// ---------------------------------------------------------------------------

#[test]
fn p24a_tabletop_ui_and_routes() {
    let html = include_str!("../assets/index.html");
    let js = include_str!("../assets/app.js");
    let css = include_str!("../assets/style.css");
    assert!(html.contains("P24 MTG Analysis Suite local port"));
    assert!(html.contains("name=\"viewport\""));
    assert!(html.contains("<form") && html.contains("<label"));
    assert!(html.contains("id=\"tabletop\"") && html.contains("id=\"life\""));
    assert!(html.contains("id=\"lobby\"") && html.contains("id=\"deckbuilder\""));
    assert!(html.contains("id=\"room-code\"") && html.contains("id=\"share-link\""));
    assert!(html.contains("id=\"zone-hand\"") && html.contains("id=\"zone-battlefield\""));
    assert!(html.contains("Shared life counter (senseis-top)"));
    assert!(html.contains("Main lobby (mtgnode)"));
    assert!(html.contains("Deck builder (mtgnode)"));
    assert!(html.contains("/app.js") && html.contains("/style.css"));
    assert!(js.contains("draggable=\"true\""));
    assert!(js.contains("DRAG_DROP") || js.contains("MOVE_CARD"));
    assert!(js.contains("/api/rooms"));
    assert!(js.contains("WebSocket"));
    assert!(js.contains("INCREMENT_LIFE") && js.contains("SET_LIFE_REQUEST"));
    assert!(js.contains("spectate"));
    assert!(js.contains("lastRoom"));
    assert!(css.contains(":focus-visible"));
    assert!(css.contains("@media (max-width: 720px)"));
    for text in [html, js, css] {
        assert!(!text.contains("http://"), "assets must not reference http://");
        assert!(!text.contains("https://"), "assets must not reference https://");
        assert!(!text.contains("cdn."), "assets must not use a CDN");
    }
    // Upstream-compatible route aliases are declared in the router source.
    let src = include_str!("main.rs");
    for route in [
        "\"/index.php\"",
        "\"/play.php\"",
        "\"/deckbuilder.php\"",
        "\"/lobby\"",
        "\"/deck-builder\"",
        "\"/playground/{id}\"",
        "\"/ws_server.php\"",
        "\"/cards/search\"",
        "\"/sets\"",
        "\"/user/{username}/decks\"",
        "\"/deck/parse\"",
        "\"/ajax/login/authenticate\"",
    ] {
        assert!(src.contains(route), "missing route alias {route}");
    }
}

#[test]
fn p24a_shared_room_state() {
    let (_tmp, store) = temp_store();
    let created = create_test_room(&store, "TAB1", "mtgas", None, Some(2), None, false);
    assert_eq!(created["code"], "TAB1");
    assert_eq!(created["seats"].as_array().unwrap().len(), 1);
    let joined = store
        .join_room("TAB1", "alice", Some("Alice"), Some(20), None, false, None)
        .unwrap();
    assert_eq!(joined["seat"], 2);
    // Both seats observe the same shared state after an action.
    action(
        &store,
        "TAB1",
        json!({"type": "SET_LIFE_REQUEST", "seat": 1, "value": 32}),
    );
    let room = store.get_room("TAB1").unwrap();
    assert_eq!(room.seats.len(), 2);
    assert_eq!(room.seat(1).unwrap().life, 32);
    assert_eq!(room.seat(2).unwrap().life, 20);
    assert_eq!(room.seats[0].user_id, "host");
    assert_eq!(room.seats[1].user_id, "alice");
    let state = room.to_json();
    assert_eq!(state["kind"], "mtgas");
    assert_eq!(state["seats"][0]["life"], 32);
    assert_eq!(state["seats"][1]["name"], "Alice");
    // A third player is refused because max_seats is 2.
    let err = store
        .join_room("TAB1", "carol", None, None, None, false, None)
        .unwrap_err();
    assert_eq!(err, RoomError::RoomFull);
}

#[test]
fn p24a_draw_play_tap_attack_zones() {
    let (_tmp, store) = temp_store();
    create_test_room(&store, "TAB2", "mtgas", None, Some(2), None, false);
    store
        .join_room("TAB2", "kevin", Some("Kevin"), Some(20), None, false, None)
        .unwrap();
    let deck = store.deck_parsed(1).unwrap();
    let expected_order = shuffle_names(&deck_expanded_names(&deck.cards), 42);
    let loaded = action(
        &store,
        "TAB2",
        json!({"type": "LOAD_DECK", "seat": 1, "deck_id": 1, "seed": 42}),
    );
    assert_eq!(loaded["detail"]["count"], expected_order.len());
    let first = expected_order[0].clone();
    let second = expected_order[1].clone();

    let drawn = action(&store, "TAB2", json!({"type": "DRAW", "seat": 1, "n": 2}));
    assert_eq!(drawn["detail"]["drawn"], json!([first, second]));
    let room = store.get_room("TAB2").unwrap();
    let seat1 = room.seat(1).unwrap();
    assert_eq!(seat1.hand.len(), 2);
    assert_eq!(seat1.hand[0].name, first);
    assert_eq!(seat1.library.len(), expected_order.len() - 2);

    // Playing a card moves it from hand to the battlefield.
    let played = action(
        &store,
        "TAB2",
        json!({"type": "PLAY_CARD", "seat": 1, "card": first}),
    );
    assert_eq!(played["detail"]["to"], "battlefield");
    let room = store.get_room("TAB2").unwrap();
    let seat1 = room.seat(1).unwrap();
    assert_eq!(seat1.hand.len(), 1);
    assert_eq!(seat1.battlefield.len(), 1);
    let card_id = seat1.battlefield[0].id;

    // Tap toggles, untap clears.
    let tapped = action(
        &store,
        "TAB2",
        json!({"type": "TAP", "seat": 1, "card_id": card_id}),
    );
    assert_eq!(tapped["detail"]["tapped"], true);
    assert!(store.get_room("TAB2").unwrap().seat(1).unwrap().battlefield[0].tapped);
    let untapped = action(
        &store,
        "TAB2",
        json!({"type": "UNTAP", "seat": 1, "card_id": card_id}),
    );
    assert_eq!(untapped["detail"]["tapped"], false);

    // Attack another seat; self-attack and unknown target are refused.
    let attack = action(
        &store,
        "TAB2",
        json!({"type": "ATTACK", "seat": 1, "card_id": card_id, "target": 2}),
    );
    assert_eq!(attack["detail"]["target"], 2);
    let room = store.get_room("TAB2").unwrap();
    let attacker = &room.seat(1).unwrap().battlefield[0];
    assert!(attacker.attacking);
    assert_eq!(attacker.attacking_target, Some(2));
    let self_attack = store
        .room_action(
            "TAB2",
            &json!({"type": "ATTACK", "seat": 1, "card_id": card_id, "target": 1}),
        )
        .unwrap_err();
    assert!(matches!(self_attack, RoomError::BadRequest(_)));
    let bad_target = store
        .room_action(
            "TAB2",
            &json!({"type": "ATTACK", "seat": 1, "card_id": card_id, "target": 9}),
        )
        .unwrap_err();
    assert!(matches!(bad_target, RoomError::UserNotFound(_)));

    // Move the card to graveyard, then exile, then battlefield with coordinates.
    action(
        &store,
        "TAB2",
        json!({"type": "MOVE_CARD", "seat": 1, "card_id": card_id, "zone": "graveyard"}),
    );
    let room = store.get_room("TAB2").unwrap();
    assert_eq!(room.seat(1).unwrap().graveyard.len(), 1);
    assert_eq!(room.seat(1).unwrap().battlefield.len(), 0);
    action(
        &store,
        "TAB2",
        json!({"type": "MOVE_CARD", "seat": 1, "card_id": card_id, "zone": "battlefield", "x": 12.5, "y": 33.0}),
    );
    let room = store.get_room("TAB2").unwrap();
    let moved = &room.seat(1).unwrap().battlefield[0];
    assert_eq!(moved.x, Some(12.5));
    assert_eq!(moved.y, Some(33.0));
    assert!(!moved.tapped && !moved.attacking);

    // Drawing from an empty library is refused, and remaining cards can be drawn.
    let room = store.get_room("TAB2").unwrap();
    let remaining = room.seat(1).unwrap().library.len();
    assert!(store
        .room_action(
            "TAB2",
            &json!({"type": "DRAW", "seat": 1, "n": remaining + 1}),
        )
        .unwrap_err()
        .to_string()
        .contains("empty_library"));
}

#[test]
fn p24a_deck_import_and_shuffle() {
    let catalog = fixture_catalog();
    let parsed = parse_decklist(&fixture_deck_text(), Some(&catalog)).unwrap();
    assert_eq!(parsed.total_cards, 14);
    assert_eq!(parsed.main_count, 11);
    assert_eq!(parsed.sideboard_count, 3);
    assert_eq!(parsed.commander_count, 0);
    assert_eq!(parsed.cards.len(), 8);
    assert!(parsed.unresolved.is_empty());
    let swords = parsed
        .cards
        .iter()
        .find(|c| c.name == "Swords to Plowshares")
        .unwrap();
    assert_eq!(swords.set_code.as_deref(), Some("C21"));
    assert_eq!(swords.collector_number.as_deref(), Some("76"));
    assert_eq!(swords.card_id.as_deref(), Some("c-swords"));
    let sideboard = parsed
        .cards
        .iter()
        .find(|c| c.name == "Duress")
        .unwrap();
    assert_eq!(sideboard.section.as_deref(), Some("sideboard"));
    assert_eq!(sideboard.qty, 2);

    // Round-trip through fixture deck JSON and unknown cards.
    let fixture = parse_deck_fixture(FIXTURE_DECKS).unwrap();
    assert_eq!(fixture.decks.len(), 1);
    assert_eq!(fixture.decks[0].cards.len(), 12);
    let with_unknown = parse_decklist("2 Arcane Signet\n1 Unknown Sample Card\n", Some(&catalog)).unwrap();
    assert_eq!(with_unknown.total_cards, 3);
    assert_eq!(with_unknown.unresolved, vec!["Unknown Sample Card".to_string()]);
    assert!(parse_decklist("Power Overwhelming", Some(&catalog)).is_err());
    assert!(parse_decklist("0 Opt\n", Some(&catalog)).is_err());
    assert!(parse_decklist("", Some(&catalog)).is_err());

    // Deterministic shuffle: same seed stable, different seeds differ, same multiset.
    let names = deck_expanded_names(&parsed.cards);
    let one = shuffle_names(&names, 42);
    let again = shuffle_names(&names, 42);
    let other = shuffle_names(&names, 43);
    assert_eq!(one, again);
    assert_ne!(one, other);
    assert_eq!(one.len(), names.len());
    let mut a = one.clone();
    let mut b = names.clone();
    a.sort();
    b.sort();
    assert_eq!(a, b);

    // Storage import, provenance hash, persisted shuffle and deck load order.
    let (_tmp, store) = temp_store();
    let (id, stored_parsed, sha) = store
        .parse_and_insert_deck(None, Some("Smoke Deck"), &fixture_deck_text(), "file:sample-deck.txt")
        .unwrap();
    assert_eq!(id, 2);
    assert_eq!(stored_parsed.total_cards, 14);
    assert_eq!(
        sha,
        port_core::sha256_hex(FIXTURE_SAMPLE_DECK.as_bytes())
    );
    assert!(store
        .read_provenance()
        .iter()
        .any(|r| r["source"] == "file:sample-deck.txt" && r["sha256"] == sha));
    let shuffled = store.shuffle_deck(id, 42).unwrap();
    assert_eq!(shuffled["seed"], 42);
    assert_eq!(shuffled["count"], 14);
    assert_eq!(shuffled["order"], json!(shuffle_names(&names, 42)));
    let detail = store.deck_detail(id).unwrap();
    assert_eq!(detail["shuffle_seed"], 42);
    assert_eq!(detail["shuffled_order"], json!(shuffle_names(&names, 42)));

    create_test_room(&store, "TAB3", "mtgas", None, Some(2), None, false);
    let loaded = action(
        &store,
        "TAB3",
        json!({"type": "LOAD_DECK", "seat": 1, "deck_id": id, "seed": 42}),
    );
    assert_eq!(
        loaded["detail"]["order"],
        json!(shuffle_names(&names, 42))
    );
}

#[test]
fn p24a_life_counter() {
    let (_tmp, store) = temp_store();
    create_test_room(&store, "LIFE1", "mtgas", None, Some(2), Some(20), false);
    let inc = action(&store, "LIFE1", json!({"type": "INCREMENT_LIFE", "seat": 1}));
    assert_eq!(inc["detail"]["life"], 21);
    assert_eq!(inc["detail"]["delta"], 1);
    let dec = action(&store, "LIFE1", json!({"type": "DECREMENT_LIFE", "seat": 1}));
    assert_eq!(dec["detail"]["life"], 20);
    let set = action(
        &store,
        "LIFE1",
        json!({"type": "SET_LIFE_REQUEST", "seat": 1, "value": 40}),
    );
    assert_eq!(set["detail"]["life"], 40);
    let delta = action(
        &store,
        "LIFE1",
        json!({"type": "INCREMENT_LIFE", "seat": 1, "delta": 3}),
    );
    assert_eq!(delta["detail"]["life"], 43);
    let dec5 = action(
        &store,
        "LIFE1",
        json!({"type": "DECREMENT_LIFE", "seat": 1, "delta": 5}),
    );
    assert_eq!(dec5["detail"]["life"], 38);
    // Bound validation.
    assert_eq!(
        store
            .room_action("LIFE1", &json!({"type": "SET_LIFE_REQUEST", "seat": 1, "value": 10000}))
            .unwrap_err(),
        RoomError::InvalidLife
    );
    assert_eq!(
        ActionRequest::from_value(&json!({"type": "SET_LIFE_REQUEST", "seat": 1, "life": "abc"}))
            .unwrap_err(),
        RoomError::InvalidLife
    );
    // Life can go below zero, and string integer life is accepted like JS parseInt.
    let negative = action(
        &store,
        "LIFE1",
        json!({"type": "SET_LIFE_REQUEST", "seat": 1, "life": "-5"}),
    );
    assert_eq!(negative["detail"]["life"], -5);
    // Seat 2 does not exist yet.
    let err = store
        .room_action("LIFE1", &json!({"type": "INCREMENT_LIFE", "seat": 2}))
        .unwrap_err();
    assert!(matches!(err, RoomError::UserNotFound(_)));
}

#[test]
fn p24a_chat_presence_and_reconnect() {
    let (_tmp, store) = temp_store();
    create_test_room(&store, "CHAT1", "mtgas", None, Some(2), None, false);
    store
        .join_room("CHAT1", "bob", Some("Bob"), Some(20), None, false, None)
        .unwrap();
    let chat = action(
        &store,
        "CHAT1",
        json!({"type": "CHAT", "seat": 2, "text": "hello table"}),
    );
    assert_eq!(chat["detail"]["text"], "hello table");
    assert_eq!(chat["detail"]["name"], "Bob");
    assert!(store
        .room_action("CHAT1", &json!({"type": "CHAT", "seat": 2, "text": "  "}))
        .is_err());
    let log = store.room_log("CHAT1", 0).unwrap();
    assert!(log["entries"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["kind"] == "chat" && e["payload"]["text"] == "hello table"));

    // Leave marks seat disconnected; rejoining the same user reconnects and preserves life.
    action(&store, "CHAT1", json!({"type": "INCREMENT_LIFE", "seat": 2, "delta": 4}));
    let left = store.leave_room("CHAT1", Some("bob"), None).unwrap();
    assert_eq!(left["left"]["seat"], 2);
    assert!(!store.get_room("CHAT1").unwrap().seat(2).unwrap().connected);
    let rejoin = store
        .join_room("CHAT1", "bob", Some("Bobby"), Some(99), None, false, None)
        .unwrap();
    assert_eq!(rejoin["seat"], 2);
    assert_eq!(rejoin["reconnect"], true);
    let room = store.get_room("CHAT1").unwrap();
    let seat2 = room.seat(2).unwrap();
    assert!(seat2.connected);
    assert_eq!(seat2.life, 24);
    assert_eq!(seat2.name, "Bobby");
    let presence = action(&store, "CHAT1", json!({"type": "PRESENCE", "seat": 2}));
    assert_eq!(presence["detail"]["connected"], true);
    let log = store.room_log("CHAT1", 0).unwrap();
    assert!(log["entries"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["kind"] == "player_reconnected"));
}

#[test]
fn p24a_share_link() {
    let (_tmp, store) = temp_store();
    let room = store
        .create_room("SHARE1", Some("Share Room"), "mtgas", None, None, None, false, "host", None)
        .unwrap();
    assert_eq!(room["share_path"], "/r/SHARE1");
    assert_eq!(room["share_url"], "/r/SHARE1");
    let core_room = store.get_room("share1").unwrap();
    assert_eq!(core_room.to_json()["share_path"], "/r/SHARE1");
    let lobby = store.rooms().unwrap();
    assert_eq!(lobby["rooms"][0]["sharePath"], "/r/SHARE1");
    assert_eq!(lobby["rooms"][0]["roomId"], "SHARE1");
    let src = include_str!("main.rs");
    assert!(src.contains("\"/r/{code}\""));
    assert!(src.contains("\"/spectate/{code}\""));
    assert!(src.contains("\"/api/rooms/{code}/share\""));
}

#[test]
fn p24a_game_log_and_history() {
    let (_tmp, store) = temp_store();
    create_test_room(&store, "LOG1", "mtgas", None, Some(2), None, false);
    store
        .join_room("LOG1", "bob", Some("Bob"), Some(20), None, false, None)
        .unwrap();
    action(&store, "LOG1", json!({"type": "INCREMENT_LIFE", "seat": 1}));
    action(&store, "LOG1", json!({"type": "CHAT", "seat": 2, "text": "log test"}));
    action(
        &store,
        "LOG1",
        json!({"type": "LOAD_DECK", "seat": 1, "deck_id": 1, "seed": 7}),
    );
    action(&store, "LOG1", json!({"type": "DRAW", "seat": 1, "n": 1}));
    action(&store, "LOG1", json!({"type": "RESET_GAME"}));
    let room = store.get_room("LOG1").unwrap();
    let log = store.room_log("LOG1", 0).unwrap();
    let entries = log["entries"].as_array().unwrap();
    assert_eq!(entries.len() as i64, room.log_seq);
    let kinds: Vec<&str> = entries
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"player_joined"));
    assert!(kinds.contains(&"life_changed"));
    assert!(kinds.contains(&"chat"));
    assert!(kinds.contains(&"deck_loaded"));
    assert!(kinds.contains(&"card_drawn"));
    assert!(kinds.contains(&"game_reset"));
    let seqs: Vec<i64> = entries
        .iter()
        .map(|e| e["seq"].as_i64().unwrap())
        .collect();
    assert!(seqs.windows(2).all(|w| w[0] < w[1]));
    assert!(entries.iter().all(|e| e["created_at"].as_str().map(|s| !s.is_empty()).unwrap_or(false)));
    let after = store.room_log("LOG1", 3).unwrap();
    assert!(after["entries"]
        .as_array()
        .unwrap()
        .iter()
        .all(|e| e["seq"].as_i64().unwrap() > 3));
    let history = store.room_history("LOG1").unwrap();
    assert_eq!(history["chats"], 1);
    assert_eq!(history["resets"], 1);
    assert_eq!(history["total"], room.log_seq);
    assert_eq!(history["kind"], "mtgas");
    assert_eq!(history["events"].as_array().unwrap().len(), room.log_seq as usize);
}

#[test]
fn p24_rust_single_binary_surface() {
    assert_eq!(RUNTIME, "rust-single-binary");
    assert_eq!(env!("CARGO_PKG_NAME"), core::APP_NAME);
    assert!(!port_core::VERSION.is_empty());
    assert!(ATTRIBUTION.contains("no copied upstream code"));
    assert!(MIGRATION.1.contains("CREATE TABLE IF NOT EXISTS rooms"));
    assert!(MIGRATION.1.contains("CREATE TABLE IF NOT EXISTS users"));
    assert!(MIGRATION.1.contains("CREATE TABLE IF NOT EXISTS decks"));
    assert!(MIGRATION.1.contains("CREATE TABLE IF NOT EXISTS images"));
    // Opening from a completely empty temp data dir creates SQLite, migrations,
    // embedded fixture seed and provenance without any external runtime/database.
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let store = Store::open(dir).unwrap();
    assert!(dir.join("port.sqlite3").exists());
    assert!(store.decks(None).unwrap()["total"].as_i64().unwrap() >= 1);
    assert!(store.counts().unwrap()["cards"].as_u64().unwrap() >= 17);
    let prov = store.read_provenance();
    assert!(prov
        .iter()
        .any(|r| r["source"] == "embedded:fixtures/cards.json"));
    assert!(prov
        .iter()
        .any(|r| r["source"] == "embedded:fixtures/decks.json"));
    let health = port_core::health_payload(
        crate::core::PORT_ID,
        json!({"runtime": RUNTIME, "room_kinds": ["mtgas", "mtgnode", "senseis"]}),
    );
    assert_eq!(health["runtime"], "rust-single-binary");
    assert_eq!(health["port"], "p24-mtg-analysis-suite");
}

#[test]
fn p24_shared_room_protocol() {
    let (_tmp, store) = temp_store();
    // The same shared protocol works for all three upstream room kinds.
    for (code, kind) in [("PROTOA", "mtgas"), ("PROTOB", "mtgnode"), ("PROTOC", "senseis")] {
        create_test_room(&store, code, kind, None, Some(4), Some(20), false);
        store
            .join_room(code, "p2", Some("P2"), Some(20), None, false, None)
            .unwrap();
        let inc = action(&store, code, json!({"type": "INCREMENT_LIFE", "seat": 1}));
        assert_eq!(inc["users"].as_array().unwrap()[0]["userId"], "host");
        assert_eq!(inc["users"].as_array().unwrap()[0]["life"], 21);
        let chat = action(&store, code, json!({"type": "CHAT", "seat": 2, "text": "shared"}));
        assert_eq!(chat["room"]["kind"], kind);
        assert_eq!(chat["detail"]["text"], "shared");
        assert!(chat["room"]["share_path"].as_str().unwrap().starts_with("/r/"));
    }
    // senseis-compatible envelope fields (type/userId/roomId/life/spectatorMode).
    let req = ActionRequest::from_value(&json!({
        "type": "SET_LIFE_REQUEST",
        "roomId": "PROTOC",
        "userId": "p2",
        "life": "27"
    }))
    .unwrap();
    assert_eq!(req.value, Some(27));
    assert_eq!(req.user_id.as_deref(), Some("p2"));
    let room = store.room_action(
        "PROTOC",
        &json!({"type": "SET_LIFE_REQUEST", "roomId": "PROTOC", "userId": "p2", "life": "27"}),
    );
    assert!(room.is_ok());
    assert_eq!(store.get_room("PROTOC").unwrap().seat(2).unwrap().life, 27);
    assert_eq!(
        ActionRequest::from_value(&json!({"type": "NOPE", "seat": 1})).unwrap().action,
        "NOPE"
    );
    assert!(store
        .room_action("PROTOC", &json!({"type": "NOPE", "seat": 1}))
        .is_err());
    assert!(ActionRequest::from_value(&json!({"seat": 1})).is_err());
}

// ---------------------------------------------------------------------------
// P24b: mtgnode
// ---------------------------------------------------------------------------

#[test]
fn p24b_lobby_listing() {
    let (_tmp, store) = temp_store();
    assert_eq!(store.rooms().unwrap()["total"], 0);
    create_test_room(&store, "LOBBY1", "mtgas", None, Some(2), None, false);
    create_test_room(&store, "LOBBY2", "mtgnode", Some("secret"), Some(2), None, true);
    let rooms = store.rooms().unwrap();
    assert_eq!(rooms["total"], 2);
    let list = rooms["rooms"].as_array().unwrap();
    let open = list.iter().find(|r| r["roomId"] == "LOBBY1").unwrap();
    assert_eq!(open["kind"], "mtgas");
    assert_eq!(open["userCount"], 1);
    assert_eq!(open["seatCount"], 1);
    assert_eq!(open["isPrivate"], false);
    assert_eq!(open["full"], false);
    assert_eq!(open["selfPlay"], false);
    let private = list.iter().find(|r| r["roomId"] == "LOBBY2").unwrap();
    assert_eq!(private["isPrivate"], true);
    assert_eq!(private["selfPlay"], true);
    assert_eq!(private["seatCount"], 2);
    assert_eq!(private["full"], true);
    assert_eq!(private["maxSeats"], 2);
    assert_eq!(private["kind"], "mtgnode");
    // mtgnode's get_and_clean lobby JSON shape.
    let games = store.rooms().unwrap();
    assert_eq!(games["games"].as_array().unwrap().len(), 2);
    // Deleting a room removes it from the lobby.
    let deleted = store.delete_room("LOBBY1").unwrap();
    assert_eq!(deleted["deleted"], 1);
    assert_eq!(store.rooms().unwrap()["total"], 1);
    assert_eq!(store.get_room("LOBBY1").unwrap_err(), RoomError::RoomNotFound);
}

#[test]
fn p24b_deck_builder_search_and_user_decks() {
    let catalog = fixture_catalog();
    let goblins = catalog.search("Goblin").unwrap();
    assert!(goblins.iter().any(|c| c.name == "Goblin Guide"));
    assert!(goblins.iter().any(|c| c.name == "Krenko, Mob Boss"));
    let red_instants = catalog.search("t:instant c:r").unwrap();
    let names: Vec<&str> = red_instants.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, vec!["Lightning Bolt", "Shock"]);
    let quoted = catalog.search("name:\"Lightning Bolt\"").unwrap();
    assert_eq!(quoted.len(), 1);
    assert_eq!(quoted[0].name, "Lightning Bolt");
    let eld = catalog.search("set:ELD").unwrap();
    assert_eq!(eld.len(), 2);
    let cheap = catalog.search("cmc<=1").unwrap();
    assert!(cheap.len() >= 10);
    assert!(cheap.iter().all(|c| c.mana_value <= 1.0));
    assert!(catalog.search("cmc>4").unwrap().is_empty());
    assert_eq!(catalog.search("").unwrap_err(), RoomError::BadQuery("query must not be empty".into()));
    assert!(matches!(
        catalog.search("\"unterminated").unwrap_err(),
        RoomError::BadQuery(_)
    ));
    assert!(matches!(
        catalog.search("foo:bar").unwrap_err(),
        RoomError::BadQuery(_)
    ));
    assert!(matches!(
        catalog.search("cmc<abc").unwrap_err(),
        RoomError::BadQuery(_)
    ));
    assert!(matches!(
        catalog.search("c:x").unwrap_err(),
        RoomError::BadQuery(_)
    ));
    assert_eq!(catalog.sets().len(), 9);
    assert_eq!(catalog.set_cards("ELD").len(), 2);
    assert_eq!(catalog.card_by_id("c-lightning-bolt").unwrap().name, "Lightning Bolt");

    let (_tmp, store) = temp_store();
    let user = store.register_user("deckuser", "pw").unwrap();
    assert_eq!(user["username"], "deckuser");
    let uid = store.user_id_by_username("deckuser").unwrap();
    let parsed = store.parse_deck_text(&fixture_deck_text()).unwrap();
    assert_eq!(parsed.total_cards, 14);
    let (deck_id, parsed2, _sha) = store
        .parse_and_insert_deck(
            Some(uid),
            Some("Builder Deck"),
            &fixture_deck_text(),
            "api:test",
        )
        .unwrap();
    assert_eq!(parsed2.total_cards, 14);
    let decks = store.decks(Some("deckuser")).unwrap();
    assert_eq!(decks["total"], 1);
    assert_eq!(decks["decks"][0]["id"], deck_id);
    assert_eq!(decks["decks"][0]["user"], "deckuser");
    assert_eq!(decks["decks"][0]["total_cards"], 14);
    assert_eq!(decks["decks"][0]["sideboard_count"], 3);
    let detail = store.deck_detail(deck_id).unwrap();
    assert_eq!(detail["name"], "Builder Deck");
    assert_eq!(detail["cards"].as_array().unwrap().len(), 8);
    assert!(store.deck_detail(9999).is_err());
    let deleted = store.delete_deck(deck_id).unwrap();
    assert_eq!(deleted["deleted"], 1);
    assert_eq!(store.decks(Some("deckuser")).unwrap()["total"], 0);
    let missing_user_decks = store.decks(Some("nobody")).unwrap_err();
    assert!(matches!(missing_user_decks, RoomError::UserNotFound(_)));
}

#[test]
fn p24b_self_play_debug_zone() {
    let (_tmp, store) = temp_store();
    let room = create_test_room(&store, "SELF1", "mtgnode", None, Some(2), Some(20), true);
    assert_eq!(room["self_play"], true);
    assert_eq!(room["kind"], "mtgnode");
    let seats = room["seats"].as_array().unwrap();
    assert_eq!(seats.len(), 2);
    assert_eq!(seats[0]["user_id"], "host");
    assert_eq!(seats[1]["user_id"], "host#2");
    assert_eq!(seats[1]["name"], "Player 2");
    let lobby = store.rooms().unwrap();
    let entry = &lobby["rooms"][0];
    assert_eq!(entry["selfPlay"], true);
    assert_eq!(entry["full"], true);
    // Both mirrored seats can act independently (play against yourself).
    action(
        &store,
        "SELF1",
        json!({"type": "LOAD_DECK", "seat": 1, "deck_id": 1, "seed": 11}),
    );
    action(
        &store,
        "SELF1",
        json!({"type": "LOAD_DECK", "seat": 2, "deck_id": 1, "seed": 11}),
    );
    action(&store, "SELF1", json!({"type": "DRAW", "seat": 1, "n": 1}));
    action(&store, "SELF1", json!({"type": "DRAW", "seat": 2, "n": 2}));
    let state = store.get_room("SELF1").unwrap();
    assert_eq!(state.seat(1).unwrap().hand.len(), 1);
    assert_eq!(state.seat(2).unwrap().hand.len(), 2);
    assert_eq!(state.seat(1).unwrap().hand[0].name, state.seat(2).unwrap().hand[0].name);
    // A non-self-play room refuses the mirror helper.
    let (_tmp2, store2) = temp_store();
    let mut normal = RoomState::new("NORM", None, RoomKind::Mtgas, None, Some(2), None, false).unwrap();
    normal.join("u1", Some("U1"), None, None, false, None).unwrap();
    assert!(normal.add_self_play_mirror().is_err());
}

#[test]
fn p24b_create_join_rooms() {
    let (_tmp, store) = temp_store();
    // create/join by code; case-insensitive room lookup
    create_test_room(&store, "JOIN1", "mtgnode", Some("pw123"), Some(2), Some(30), false);
    assert_eq!(
        store.join_room("JOIN1", "u2", Some("U2"), None, None, false, Some("wrong")).unwrap_err(),
        RoomError::InvalidPass
    );
    let joined = store
        .join_room("JOIN1", "u2", Some("U2"), None, None, false, Some("pw123"))
        .unwrap();
    assert_eq!(joined["seat"], 2);
    assert_eq!(joined["room"]["seats"][1]["life"], 30);
    let full = store
        .join_room("JOIN1", "u3", Some("U3"), None, None, false, Some("pw123"))
        .unwrap_err();
    assert_eq!(full, RoomError::RoomFull);
    // Existing user reconnects instead of duplicating.
    let reconnect = store
        .join_room("JOIN1", "u2", None, None, None, false, Some("pw123"))
        .unwrap();
    assert_eq!(reconnect["reconnect"], true);
    assert_eq!(reconnect["seat"], 2);
    assert_eq!(store.get_room("JOIN1").unwrap().seats.len(), 2);
    // Explicit seat conflict.
    create_test_room(&store, "JOIN2", "mtgas", None, Some(3), None, false);
    let taken = store
        .join_room("JOIN2", "u2", None, None, Some(1), false, None)
        .unwrap_err();
    assert_eq!(taken, RoomError::SeatTaken(1));
    let spectator = store
        .join_room("JOIN2", "spec", Some("Spec"), None, None, true, None)
        .unwrap();
    assert_eq!(spectator["spectator"], true);
    assert_eq!(spectator["seat"], Value::Null);
    assert_eq!(store.get_room("JOIN2").unwrap().seats.len(), 1);
    // Duplicate room code refused.
    assert_eq!(
        store
            .create_room("JOIN2", None, "mtgas", None, None, None, false, "other", None)
            .unwrap_err(),
        RoomError::RoomExists
    );
    // Missing user id refused at store boundary.
    let missing = store
        .join_room("JOIN2", "   ", None, None, None, false, None)
        .unwrap_err();
    assert_eq!(missing, RoomError::MissingUserId);
    let unknown = store.get_room("NOPE").unwrap_err();
    assert_eq!(unknown, RoomError::RoomNotFound);
}

#[test]
fn p24b_chat_presence() {
    let (_tmp, store) = temp_store();
    create_test_room(&store, "CHAT2", "mtgnode", None, Some(2), None, false);
    store
        .join_room("CHAT2", "spec", Some("Watcher"), None, None, true, None)
        .unwrap();
    let chat = action(
        &store,
        "CHAT2",
        json!({"type": "CHAT", "user_id": "spec", "text": "spectating"}),
    );
    assert_eq!(chat["detail"]["spectator"], true);
    assert_eq!(chat["detail"]["name"], "Watcher");
    assert_eq!(chat["detail"]["seat"], Value::Null);
    let room = store.get_room("CHAT2").unwrap();
    assert_eq!(room.spectators.len(), 1);
    assert!(room.spectators[0].connected);
    // Presence update for a spectator and disconnect marks connected=false.
    let presence = action(&store, "CHAT2", json!({"type": "PRESENCE", "user_id": "spec"}));
    assert_eq!(presence["detail"]["spectator"], true);
    let left = store.leave_room("CHAT2", Some("spec"), None).unwrap();
    assert_eq!(left["left"]["spectator"], true);
    assert_eq!(store.get_room("CHAT2").unwrap().spectators.len(), 0);
}

#[test]
fn p24b_card_zones_drag_drop() {
    let (_tmp, store) = temp_store();
    create_test_room(&store, "DROP1", "mtgnode", None, Some(2), None, false);
    action(
        &store,
        "DROP1",
        json!({"type": "LOAD_DECK", "seat": 1, "deck_id": 1, "seed": 5}),
    );
    action(&store, "DROP1", json!({"type": "DRAW", "seat": 1, "n": 2}));
    let room = store.get_room("DROP1").unwrap();
    let card_id = room.seat(1).unwrap().hand[0].id;
    let card_name = room.seat(1).unwrap().hand[0].name.clone();
    // Drag from hand to battlefield with coordinates.
    let moved = action(
        &store,
        "DROP1",
        json!({"type": "DRAG_DROP", "seat": 1, "card_id": card_id, "zone": "battlefield", "x": 44.0, "y": 88.0}),
    );
    assert_eq!(moved["detail"]["from"], "hand");
    assert_eq!(moved["detail"]["to"], "battlefield");
    assert_eq!(moved["detail"]["x"], 44.0);
    let room = store.get_room("DROP1").unwrap();
    let on_bf = room.seat(1).unwrap().battlefield.iter().find(|c| c.id == card_id).unwrap();
    assert_eq!(on_bf.name, card_name);
    assert_eq!(on_bf.x, Some(44.0));
    // Tapping then dragging to graveyard clears combat/tap flags and coordinates.
    action(&store, "DROP1", json!({"type": "TAP", "seat": 1, "card_id": card_id}));
    action(
        &store,
        "DROP1",
        json!({"type": "MOVE_CARD", "seat": 1, "card_id": card_id, "zone": "graveyard"}),
    );
    let room = store.get_room("DROP1").unwrap();
    let gy = room.seat(1).unwrap().graveyard.iter().find(|c| c.id == card_id).unwrap();
    assert!(!gy.tapped && !gy.attacking);
    assert_eq!(gy.x, None);
    // Dragging to library puts the card on top (index 0).
    action(
        &store,
        "DROP1",
        json!({"type": "MOVE_CARD", "seat": 1, "card_id": card_id, "zone": "library"}),
    );
    let room = store.get_room("DROP1").unwrap();
    assert_eq!(room.seat(1).unwrap().library[0].id, card_id);
    // Invalid zone and missing card are refused.
    assert!(store
        .room_action(
            "DROP1",
            &json!({"type": "MOVE_CARD", "seat": 1, "card_id": card_id, "zone": "sideboard"})
        )
        .is_err());
    assert!(store
        .room_action(
            "DROP1",
            &json!({"type": "MOVE_CARD", "seat": 1, "card_id": 99999, "zone": "hand"})
        )
        .is_err());
    assert!(store
        .room_action("DROP1", &json!({"type": "MOVE_CARD", "seat": 1, "card_id": card_id}))
        .is_err());
}

#[test]
fn p24b_local_image_sources() {
    let (tmp, store) = temp_store();
    let bytes = FIXTURE_LOCAL_IMAGE.as_bytes();
    let imported = store
        .import_image_bytes(bytes, "local-card.svg", "Sol Ring", "file:fixtures/local-card.svg")
        .unwrap();
    assert_eq!(imported["name"], "Sol Ring");
    assert_eq!(imported["slug"], "sol-ring");
    assert_eq!(imported["image_url"], "/api/images/sol-ring");
    assert_eq!(imported["local_source"], true);
    assert_eq!(imported["remote_fetch"], false);
    assert_eq!(imported["sha256"], port_core::sha256_hex(bytes));
    assert_eq!(imported["path"], "images/sol-ring.svg");
    assert!(tmp.path().join("images/sol-ring.svg").exists());
    let images = store.images().unwrap();
    assert_eq!(images["total"], 1);
    assert_eq!(images["remote_fetch"], false);
    assert_eq!(images["source_mode"], "local-only");
    assert_eq!(images["images"][0]["name"], "sol ring");
    // Lookup works by card name and by URL slug.
    let (mime, data, meta) = store.image_for("Sol Ring").unwrap();
    assert_eq!(mime, "image/svg+xml");
    assert_eq!(data, bytes);
    assert_eq!(meta["sha256"], port_core::sha256_hex(bytes));
    assert!(store.image_for("sol-ring").is_some());
    assert!(store.image_for("Lightning Bolt").is_none());
    // Card JSON only exposes a local image URL when one was imported; never remote.
    let catalog = fixture_catalog();
    let sol = catalog.card_by_name("Sol Ring", None).unwrap();
    let sol_json = card_json(&store, sol);
    assert_eq!(sol_json["image_url"], "/api/images/sol-ring");
    assert_eq!(sol_json["image_source"], "local");
    assert_eq!(sol_json["remote_fetch"], false);
    let bolt = catalog.card_by_name("Lightning Bolt", None).unwrap();
    let bolt_json = card_json(&store, bolt);
    assert_eq!(bolt_json["image_url"], Value::Null);
    assert_eq!(bolt_json["image_source"], "none");
    // Replacing an image updates the record and removes the old file when the path changes.
    let png_bytes = b"\x89PNG\r\n\x1a\nsynthetic";
    let replaced = store
        .import_image_bytes(png_bytes, "other.png", "Sol Ring", "file:other.png")
        .unwrap();
    assert_eq!(replaced["path"], "images/sol-ring.png");
    assert!(!tmp.path().join("images/sol-ring.svg").exists());
    // Bad inputs rejected; no network fetch path exists.
    assert!(store.import_image_bytes(b"", "x.svg", "X", "file:x.svg").is_err());
    assert!(store.import_image_bytes(b"abc", "x.exe", "X", "file:x.exe").is_err());
    assert!(store.import_image_bytes(b"abc", "x.svg", "  ", "file:x.svg").is_err());
    let src = include_str!("main.rs");
    assert!(!src.contains("reqwest"));
    assert!(!src.contains("ureq"));
    assert!(!src.contains("mtgimage"));
    assert!(!src.contains("magiccards.info"));
}

#[test]
fn p24b_accounts_sessions() {
    let (_tmp, store) = temp_store();
    let user = store.register_user("planeswalker", "pw1").unwrap();
    assert_eq!(user["username"], "planeswalker");
    assert_eq!(user["authenticated"], true);
    let token = user["token"].as_str().unwrap().to_string();
    assert_eq!(token.len(), 64);
    // Duplicate registration refused.
    assert_eq!(
        store.register_user("planeswalker", "pw2").unwrap_err(),
        RoomError::UserExists
    );
    // Login with wrong password / unknown user.
    assert_eq!(
        store.authenticate_user("planeswalker", "wrong").unwrap_err(),
        RoomError::InvalidPass
    );
    assert!(matches!(
        store.authenticate_user("nobody", "pw1").unwrap_err(),
        RoomError::UserNotFound(_)
    ));
    let login = store.authenticate_user("planeswalker", "pw1").unwrap();
    assert_eq!(login["authenticated"], true);
    assert_eq!(login["token"], token);
    // Session token resolves to the user.
    let me = store.user_by_token(&token).unwrap();
    assert_eq!(me["username"], "planeswalker");
    assert_eq!(me["authenticated"], true);
    assert_eq!(store.user_by_token("bad-token").unwrap_err(), RoomError::InvalidPass);
    assert_eq!(store.user_by_token("").unwrap_err(), RoomError::InvalidPass);
    // Username/password validation.
    assert!(store.register_user("x", "pw").is_err());
    assert!(store.register_user("bad name!", "pw").is_err());
    assert!(store.register_user("gooduser", "").is_err());
    // Global override issues a new deterministic token for the new password hash.
    let changed = store.register_user("otheruser", "pw").unwrap();
    assert_ne!(changed["token"], token);
    // Session persists across reopen of the same data dir.
    let tmp = tempfile::tempdir().unwrap();
    let store2 = Store::open(tmp.path()).unwrap();
    let u = store2.register_user("persist", "pw").unwrap();
    drop(store2);
    let store3 = Store::open(tmp.path()).unwrap();
    let me2 = store3.user_by_token(u["token"].as_str().unwrap()).unwrap();
    assert_eq!(me2["username"], "persist");
}

// ---------------------------------------------------------------------------
// P24c: senseis-top
// ---------------------------------------------------------------------------

#[test]
fn p24c_life_counter_plus_minus() {
    let (_tmp, store) = temp_store();
    let room = create_test_room(&store, "SLIFE", "senseis", None, Some(4), Some(40), false);
    assert_eq!(room["starting_life"], 40);
    assert_eq!(room["seats"][0]["life"], 40);
    let plus = action(&store, "SLIFE", json!({"type": "INCREMENT_LIFE", "user_id": "host"}));
    assert_eq!(plus["detail"]["life"], 41);
    let minus = action(&store, "SLIFE", json!({"type": "DECREMENT_LIFE", "user_id": "host"}));
    assert_eq!(minus["detail"]["life"], 40);
    let twice = action(
        &store,
        "SLIFE",
        json!({"type": "INCREMENT_LIFE", "seat": 1, "delta": 2}),
    );
    assert_eq!(twice["detail"]["life"], 42);
    let target = action(
        &store,
        "SLIFE",
        json!({"type": "SET_LIFE_REQUEST", "roomId": "SLIFE", "userId": "host", "life": 13}),
    );
    assert_eq!(target["detail"]["life"], 13);
    assert_eq!(
        store
            .room_action("SLIFE", &json!({"type": "SET_LIFE_REQUEST", "seat": 1, "value": "not-a-number"}))
            .unwrap_err(),
        RoomError::InvalidLife
    );
    assert_eq!(
        store
            .room_action("SLIFE", &json!({"type": "INCREMENT_LIFE", "seat": 1, "delta": 0}))
            .unwrap_err(),
        RoomError::InvalidLife
    );
    assert_eq!(
        store
            .room_action("SLIFE", &json!({"type": "DECREMENT_LIFE", "seat": 1, "delta": -1}))
            .unwrap_err(),
        RoomError::InvalidLife
    );
}

#[test]
fn p24c_shared_room_code_url() {
    assert_eq!(validate_room_code(" ab-c1 ").unwrap(), "AB-C1");
    assert_eq!(validate_room_code("").unwrap_err(), RoomError::MissingRoomId);
    assert!(matches!(
        validate_room_code("ab").unwrap_err(),
        RoomError::BadRequest(_)
    ));
    assert!(matches!(
        validate_room_code("bad code!").unwrap_err(),
        RoomError::BadRequest(_)
    ));
    assert_eq!(generate_room_code("seed", 0).len(), 6);
    assert_eq!(generate_room_code("seed", 0), generate_room_code("seed", 0));
    assert_ne!(generate_room_code("seed", 0), generate_room_code("seed", 1));
    let (tmp, store) = temp_store();
    let room = store
        .create_room("room-9", Some("URL Room"), "senseis", None, None, None, false, "host", None)
        .unwrap();
    assert_eq!(room["code"], "ROOM-9");
    assert_eq!(room["share_path"], "/r/ROOM-9");
    assert_eq!(store.get_room("room-9").unwrap().code, "ROOM-9");
    let _ = tmp;
    let src = include_str!("main.rs");
    assert!(src.contains("\"/r/{code}\""));
    assert!(src.contains("http_shared_room_ui"));
    let html = include_str!("../assets/index.html");
    assert!(html.contains("id=\"share-link\""));
    assert!(html.contains("id=\"spectator-link\""));
}

#[test]
fn p24c_multiplayer_seats() {
    let (_tmp, store) = temp_store();
    create_test_room(&store, "MULTI", "senseis", None, Some(5), Some(20), false);
    for i in 2..=5 {
        let joined = store
            .join_room("MULTI", &format!("u{i}"), Some(&format!("Player {i}")), Some(20 + i as i64), None, false, None)
            .unwrap();
        assert_eq!(joined["seat"], i);
    }
    let full = store
        .join_room("MULTI", "u6", None, None, None, false, None)
        .unwrap_err();
    assert_eq!(full, RoomError::RoomFull);
    let room = store.get_room("MULTI").unwrap();
    assert_eq!(room.seats.len(), 5);
    let lives: Vec<i32> = room.seats.iter().map(|s| s.life).collect();
    assert_eq!(lives, vec![20, 22, 23, 24, 25]);
    let colors: Vec<&str> = room.seats.iter().map(|s| s.color.as_str()).collect();
    assert_eq!(colors.len(), 5);
    assert!(colors.iter().all(|c| c.starts_with('#')));
    let state = room.to_json();
    assert_eq!(state["seats"].as_array().unwrap().len(), 5);
    for seat in state["seats"].as_array().unwrap() {
        assert!(seat["life"].is_i64());
        assert!(seat["name"].is_string());
        assert!(seat["color"].is_string());
    }
    assert_eq!(room.max_seats, 5);
    // UI exposes a seat per-player life card and +/- controls.
    let js = include_str!("../assets/app.js");
    assert!(js.contains("data-life-seat"));
    assert!(js.contains("data-life-delta"));
    assert!(js.contains("Increase life for seat"));
    // Creating with max_seats above the upstream limit is refused.
    assert!(store
        .create_room("TOOMANY", None, "senseis", None, Some(6), None, false, "host", None)
        .is_err());
}

#[test]
fn p24c_table_counters() {
    let (_tmp, store) = temp_store();
    create_test_room(&store, "CNTR", "senseis", None, Some(4), None, false);
    let poison = action(
        &store,
        "CNTR",
        json!({"type": "COUNTER", "seat": 1, "name": "Poison", "delta": 2}),
    );
    assert_eq!(poison["detail"]["name"], "poison");
    assert_eq!(poison["detail"]["value"], 2);
    let energy = action(
        &store,
        "CNTR",
        json!({"type": "SET_COUNTER", "seat": 1, "name": "energy", "value": 5}),
    );
    assert_eq!(energy["detail"]["value"], 5);
    let dec = action(
        &store,
        "CNTR",
        json!({"type": "COUNTER", "seat": 1, "name": "poison", "delta": -1}),
    );
    assert_eq!(dec["detail"]["value"], 1);
    let room = store.get_room("CNTR").unwrap();
    let counters = &room.seat(1).unwrap().counters;
    assert_eq!(counters.get("poison"), Some(&1));
    assert_eq!(counters.get("energy"), Some(&5));
    assert!(store
        .room_action("CNTR", &json!({"type": "COUNTER", "seat": 1, "name": "bad/name", "delta": 1}))
        .is_err());
    assert!(store
        .room_action("CNTR", &json!({"type": "COUNTER", "seat": 1, "name": "", "delta": 1}))
        .is_err());
    assert!(store
        .room_action("CNTR", &json!({"type": "COUNTER", "seat": 1, "name": "poison", "value": 99999}))
        .is_err());
    // Reset clears counters (covered explicitly in reset test); counters logged.
    let log = store.room_log("CNTR", 0).unwrap();
    assert!(log["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "counter_changed")
        .count()
        >= 3);
    let html = include_str!("../assets/index.html");
    assert!(html.contains("Table counter"));
}

#[test]
fn p24c_turn_and_seat_customization() {
    let (_tmp, store) = temp_store();
    create_test_room(&store, "TURN1", "senseis", None, Some(4), None, false);
    store
        .join_room("TURN1", "u2", Some("Player 2"), Some(20), None, false, None)
        .unwrap();
    let next = action(&store, "TURN1", json!({"type": "NEXT_TURN"}));
    assert_eq!(next["detail"]["turn_seat"], 2);
    assert_eq!(next["detail"]["round"], 1);
    let next2 = action(&store, "TURN1", json!({"type": "NEXT_TURN"}));
    assert_eq!(next2["detail"]["turn_seat"], 1);
    assert_eq!(next2["detail"]["round"], 2);
    let set_turn = action(&store, "TURN1", json!({"type": "SET_TURN", "seat": 2}));
    assert_eq!(set_turn["detail"]["seat"], 2);
    assert_eq!(store.get_room("TURN1").unwrap().turn_seat, 2);

    let update = action(
        &store,
        "TURN1",
        json!({"type": "SEAT_UPDATE", "seat": 1, "name": "Adventurer", "color": "#ff00aa"}),
    );
    assert_eq!(update["detail"]["name"], "Adventurer");
    assert_eq!(update["detail"]["color"], "#ff00aa");
    assert_eq!(update["detail"]["changed"], json!(["name", "color"]));
    let named = action(
        &store,
        "TURN1",
        json!({"type": "UPDATE_SEAT", "seat": 2, "color": "green"}),
    );
    assert_eq!(named["detail"]["color"], "green");
    let room = store.get_room("TURN1").unwrap();
    assert_eq!(room.seat(1).unwrap().name, "Adventurer");
    assert_eq!(room.seat(1).unwrap().color, "#ff00aa");
    assert_eq!(room.seat(2).unwrap().color, "green");
    // Validation
    assert!(store
        .room_action("TURN1", &json!({"type": "SEAT_UPDATE", "seat": 1, "color": "not-a-color"}))
        .is_err());
    assert!(store
        .room_action("TURN1", &json!({"type": "SEAT_UPDATE", "seat": 1, "name": "   "}))
        .is_err());
    assert!(store
        .room_action("TURN1", &json!({"type": "SEAT_UPDATE", "seat": 1}))
        .is_err());
    let html = include_str!("../assets/index.html");
    assert!(html.contains("id=\"next-turn\""));
    assert!(html.contains("Player colour"));
    assert!(html.contains("Player name"));
}

#[test]
fn p24c_reset_game() {
    let (_tmp, store) = temp_store();
    create_test_room(&store, "RESET1", "senseis", None, Some(4), Some(40), false);
    store
        .join_room("RESET1", "u2", Some("P2"), Some(40), None, false, None)
        .unwrap();
    action(&store, "RESET1", json!({"type": "SET_LIFE_REQUEST", "seat": 1, "value": 7}));
    action(&store, "RESET1", json!({"type": "COUNTER", "seat": 1, "name": "poison", "delta": 3}));
    action(&store, "RESET1", json!({"type": "LOAD_DECK", "seat": 1, "deck_id": 1, "seed": 9}));
    action(&store, "RESET1", json!({"type": "DRAW", "seat": 1, "n": 2}));
    action(&store, "RESET1", json!({"type": "NEXT_TURN"}));
    let reset = action(&store, "RESET1", json!({"type": "RESET_GAME"}));
    assert_eq!(reset["detail"]["starting_life"], 40);
    assert_eq!(reset["detail"]["reset_count"], 1);
    assert_eq!(reset["detail"]["turn_seat"], 1);
    assert_eq!(reset["detail"]["round"], 1);
    let room = store.get_room("RESET1").unwrap();
    for seat in &room.seats {
        assert_eq!(seat.life, 40);
        assert!(seat.alive);
        assert!(seat.counters.is_empty());
        assert!(seat.hand.is_empty());
        assert!(seat.battlefield.is_empty());
        assert!(seat.library.is_empty());
    }
    assert_eq!(room.reset_count, 1);
    let log = store.room_log("RESET1", 0).unwrap();
    assert!(log["entries"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["kind"] == "game_reset"));
    let html = include_str!("../assets/index.html");
    assert!(html.contains("Reset / restart game"));
}

#[test]
fn p24c_spectator_mode() {
    let (_tmp, store) = temp_store();
    create_test_room(&store, "SPEC1", "senseis", None, Some(2), None, false);
    let spec = store
        .join_room("SPEC1", "watcher", Some("Watcher"), None, None, true, None)
        .unwrap();
    assert_eq!(spec["spectator"], true);
    assert_eq!(spec["seat"], Value::Null);
    assert_eq!(spec["users"].as_array().unwrap().len(), 1);
    assert_eq!(spec["users"][0]["userId"], "host");
    assert_eq!(spec["users"][0]["spectatorMode"], false);
    let room = store.get_room("SPEC1").unwrap();
    assert_eq!(room.seats.len(), 1);
    assert_eq!(room.spectators.len(), 1);
    assert_eq!(room.spectators[0].user_id, "watcher");
    assert!(room.spectators[0].connected);
    // Spectator cannot mutate a seat (no seat index).
    assert!(store
        .room_action("SPEC1", &json!({"type": "INCREMENT_LIFE", "user_id": "watcher"}))
        .is_err());
    // Second spectator doesn't consume a seat and duplicate user reconnects.
    store
        .join_room("SPEC1", "watcher2", Some("Watcher 2"), None, None, true, None)
        .unwrap();
    let again = store
        .join_room("SPEC1", "watcher", None, None, None, true, None)
        .unwrap();
    assert_eq!(again["reconnect"], true);
    let room = store.get_room("SPEC1").unwrap();
    assert_eq!(room.seats.len(), 1);
    assert_eq!(room.spectators.len(), 2);
    let lobby = store.rooms().unwrap();
    assert_eq!(lobby["rooms"][0]["spectatorCount"], 2);
    // Spectator leave removes them.
    let left = store.leave_room("SPEC1", Some("watcher2"), None).unwrap();
    assert_eq!(left["left"]["spectator"], true);
    assert_eq!(store.get_room("SPEC1").unwrap().spectators.len(), 1);
    // Spectator join needs an existing room (strict mode in upstream).
    assert_eq!(
        store
            .join_room("NOPE", "watcher", None, None, None, true, None)
            .unwrap_err(),
        RoomError::RoomNotFound
    );
    let src = include_str!("main.rs");
    assert!(src.contains("http_spectate_ui"));
    let html = include_str!("../assets/index.html");
    assert!(html.contains("spectator-link"));
    let js = include_str!("../assets/app.js");
    assert!(js.contains("spectator"));
}

#[test]
fn p24c_mobile_ui_assets() {
    let html = include_str!("../assets/index.html");
    let css = include_str!("../assets/style.css");
    let js = include_str!("../assets/app.js");
    assert!(html.contains("width=device-width"));
    assert!(html.contains("initial-scale=1"));
    assert!(html.contains("aria-label"));
    assert!(html.contains("aria-live"));
    assert!(css.contains("@media (max-width: 720px)"));
    assert!(css.contains("grid-template-columns: 1fr"));
    assert!(css.contains("min-height: 46px"));
    assert!(css.contains("min-height: 40px"));
    assert!(css.contains(":focus-visible"));
    assert!(css.contains("prefers-reduced-motion"));
    assert!(css.contains("repeat(auto-fit, minmax("));
    assert!(js.contains("refreshLobby"));
    assert!(js.contains("connectWs"));
    assert!(js.contains("localStorage"));
    for text in [html, css, js] {
        assert!(!text.contains("http://") && !text.contains("https://"));
    }
}

#[test]
fn p24c_presence_reconnect() {
    let (_tmp, store) = temp_store();
    create_test_room(&store, "PRES1", "senseis", None, Some(4), Some(20), false);
    store
        .join_room("PRES1", "u2", Some("P2"), Some(20), None, false, None)
        .unwrap();
    action(&store, "PRES1", json!({"type": "SET_LIFE_REQUEST", "seat": 2, "value": 12}));
    action(&store, "PRES1", json!({"type": "COUNTER", "seat": 2, "name": "poison", "delta": 2}));
    store.leave_room("PRES1", Some("u2"), None).unwrap();
    let room = store.get_room("PRES1").unwrap();
    assert!(!room.seat(2).unwrap().connected);
    let rejoin = store
        .join_room("PRES1", "u2", None, Some(99), None, false, None)
        .unwrap();
    assert_eq!(rejoin["reconnect"], true);
    let room = store.get_room("PRES1").unwrap();
    let seat2 = room.seat(2).unwrap();
    assert!(seat2.connected);
    assert_eq!(seat2.life, 12);
    assert_eq!(seat2.counters.get("poison"), Some(&2));
    // Reconnect via explicit presence action.
    store.leave_room("PRES1", Some("u2"), None).unwrap();
    action(&store, "PRES1", json!({"type": "PRESENCE", "user_id": "u2"}));
    assert!(store.get_room("PRES1").unwrap().seat(2).unwrap().connected);
    let log = store.room_log("PRES1", 0).unwrap();
    assert!(log["entries"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["kind"] == "player_reconnected"));
    let js = include_str!("../assets/app.js");
    assert!(js.contains("lastRoom"));
    assert!(js.contains("localStorage"));
    assert!(js.contains("Presence: connected"));
    assert!(js.contains("p24.lastRoom"));
}

#[test]
fn p24c_history_log() {
    let (_tmp, store) = temp_store();
    create_test_room(&store, "HIST1", "senseis", None, Some(4), None, false);
    store
        .join_room("HIST1", "u2", Some("P2"), Some(20), None, false, None)
        .unwrap();
    action(&store, "HIST1", json!({"type": "INCREMENT_LIFE", "seat": 1}));
    action(&store, "HIST1", json!({"type": "DECREMENT_LIFE", "seat": 2}));
    action(&store, "HIST1", json!({"type": "CHAT", "seat": 1, "text": "hi"}));
    action(&store, "HIST1", json!({"type": "NEXT_TURN"}));
    action(&store, "HIST1", json!({"type": "RESET_GAME"}));
    let history = store.room_history("HIST1").unwrap();
    assert_eq!(history["kind"], "senseis");
    assert_eq!(history["chats"], 1);
    assert_eq!(history["resets"], 1);
    assert_eq!(history["round"], 1);
    assert_eq!(history["reset_count"], 1);
    let events = history["events"].as_array().unwrap();
    assert!(events.len() >= 7);
    assert!(events.iter().all(|e| e["seq"].as_i64().is_some()));
    assert!(events.iter().all(|e| e["created_at"].as_str().is_some()));
    let kinds: Vec<&str> = events.iter().map(|e| e["kind"].as_str().unwrap()).collect();
    assert!(kinds.contains(&"turn_changed"));
    assert!(kinds.contains(&"life_changed"));
    assert!(kinds.contains(&"chat"));
    assert!(kinds.contains(&"game_reset"));
    let filtered = store.room_log("HIST1", 4).unwrap();
    assert!(filtered["entries"]
        .as_array()
        .unwrap()
        .iter()
        .all(|e| e["seq"].as_i64().unwrap() > 4));
    let html = include_str!("../assets/index.html");
    assert!(html.contains("Game log &amp; history"));
    assert!(html.contains("id=\"game-log\""));
}

// ---------------------------------------------------------------------------
// Storage round-trip
// ---------------------------------------------------------------------------

#[test]
fn p24_export_import_roundtrip() {
    let (tmp, store) = temp_store();
    let user = store.register_user("exportuser", "pw").unwrap();
    let uid = store.user_id_by_username("exportuser").unwrap();
    let (deck_id, _p, _s) = store
        .parse_and_insert_deck(Some(uid), Some("Export Deck"), &fixture_deck_text(), "api:export-test")
        .unwrap();
    store.shuffle_deck(deck_id, 77).unwrap();
    create_test_room(&store, "EXP1", "senseis", None, Some(4), Some(20), false);
    store
        .join_room("EXP1", "u2", Some("P2"), Some(20), None, false, None)
        .unwrap();
    action(&store, "EXP1", json!({"type": "SET_LIFE_REQUEST", "seat": 1, "value": 33}));
    action(&store, "EXP1", json!({"type": "CHAT", "seat": 1, "text": "export me"}));
    store
        .import_image_bytes(FIXTURE_LOCAL_IMAGE.as_bytes(), "local-card.svg", "Sol Ring", "file:fixture.svg")
        .unwrap();
    let export_path = tmp.path().join("export.json");
    let exported = store.export_file(&export_path).unwrap();
    assert_eq!(exported["exported"]["rooms"], 1);
    assert_eq!(exported["exported"]["users"], 1);
    assert_eq!(exported["exported"]["decks"], 2); // seeded + imported
    assert_eq!(exported["exported"]["images"], 1);

    let tmp2 = tempfile::tempdir().unwrap();
    let store2 = Store::open(tmp2.path()).unwrap();
    let raw = fs::read_to_string(&export_path).unwrap();
    let imported = store2
        .import_snapshot(&raw, "file:export.json")
        .unwrap();
    assert_eq!(imported["imported"]["users"], 1);
    assert_eq!(imported["imported"]["decks"], 2);
    assert_eq!(imported["imported"]["rooms"], 1);
    assert_eq!(imported["imported"]["images"], 1);
    let room = store2.get_room("EXP1").unwrap();
    assert_eq!(room.seat(1).unwrap().life, 33);
    assert_eq!(room.seat(2).unwrap().name, "P2");
    let log = store2.room_log("EXP1", 0).unwrap();
    assert!(log["entries"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["payload"]["text"] == "export me"));
    let _login = store2.authenticate_user("exportuser", "pw").unwrap();
    let me = store2.user_by_token(user["token"].as_str().unwrap()).unwrap();
    assert_eq!(me["username"], "exportuser");
    let deck = store2.deck_detail(deck_id).unwrap();
    assert_eq!(deck["name"], "Export Deck");
    assert_eq!(deck["shuffle_seed"], 77);
    assert!(store2
        .read_provenance()
        .iter()
        .any(|r| r["source"] == "file:export.json"));
    // Invalid export payloads are refused without changing state.
    assert!(store2.import_snapshot(r#"{"schema":"wrong"}"#, "x").is_err());
    assert!(store2.import_snapshot("not json", "x").is_err());
    assert_eq!(store2.rooms().unwrap()["total"], 1);
}

#[test]
fn p24_shared_room_validation_edges() {
    // Required room/player validation and upstream error names.
    assert_eq!(validate_room_code("").unwrap_err().code(), "MISSING_ROOM_ID");
    assert_eq!(RoomError::RoomFull.code(), "ROOM_FULL");
    assert_eq!(RoomError::InvalidPass.code(), "INVALID_PASS");
    assert_eq!(RoomError::RoomNotFound.code(), "ROOM_NOT_FOUND");
    assert_eq!(RoomError::UserExists.code(), "USER_EXISTS");
    assert_eq!(RoomError::UserNotFound("x".into()).code(), "USER_NOT_FOUND");
    assert_eq!(RoomError::InvalidLife.code(), "INVALID_LIFE");
    assert_eq!(RoomError::MissingUserId.code(), "MISSING_USER_ID");
    assert_eq!(normalize_color("red").unwrap(), "red");
    assert_eq!(normalize_color("#ABC").unwrap(), "#abc");
    assert!(normalize_color("").is_err());
    assert!(normalize_color("#12").is_err());
    assert_eq!(slugify("Krenko, Mob Boss"), "krenko-mob-boss");
    assert_eq!(canonical_name("  Sol   Ring "), "sol ring");
    // Deck list with section headers and SB: prefix.
    let catalog = fixture_catalog();
    let parsed = parse_decklist(
        "Deck\n4 Opt\nCommander\n1 Krenko, Mob Boss\nSB: 2 Duress\n",
        Some(&catalog),
    )
    .unwrap();
    assert_eq!(parsed.main_count, 4);
    assert_eq!(parsed.commander_count, 1);
    assert_eq!(parsed.sideboard_count, 2);
    assert_eq!(parsed.total_cards, 7);
    // ActionRequest accepts aliases and rejects bad numbers.
    let req = ActionRequest::from_value(&json!({
        "action": "seat_update",
        "seatId": 2,
        "name": "Alias",
        "color": "blue"
    }))
    .unwrap();
    assert_eq!(req.name.as_deref(), Some("Alias"));
    assert_eq!(req.seat, Some(2));
    assert!(ActionRequest::from_value(&json!({
        "type": "DRAW", "seat": "not-a-number"
    }))
    .is_err());
}

#[test]
fn p24_fixture_hashes_and_attribution() {
    assert!(!FIXTURE_CARDS.is_empty());
    assert!(!FIXTURE_DECKS.is_empty());
    assert!(!FIXTURE_SAMPLE_DECK.is_empty());
    assert!(FIXTURE_LOCAL_IMAGE.contains("synthetic placeholder fixture"));
    assert!(FIXTURE_LOCAL_IMAGE.contains("<svg"));
    assert!(!FIXTURE_LOCAL_IMAGE.contains("http://www.w3.org/2000/svg\" aria-label=\"card art"));
    assert!(NOTICE_TEXT.contains("spider312/mtgas"));
    assert!(NOTICE_TEXT.contains("Yomguithereal/mtgnode"));
    assert!(NOTICE_TEXT.contains("alexzaworski/senseis-top"));
    assert!(NOTICE_TEXT.contains("not affiliated"));
    assert!(FIXTURE_CARDS.contains(CARDS_SCHEMA));
    assert!(FIXTURE_DECKS.contains(DECKS_SCHEMA));
    assert!(NOTICE_TEXT.contains(EXPORT_SCHEMA));
    let _: BTreeMap<String, i64> = BTreeMap::new();
}

#[test]
fn p24_parity_ui_workflows_and_base64_upload() {
    // UI exposes the room/tabletop/deck-builder workflows added for parity close:
    // attack target, keyboard-accessible card actions, exact life set, spectator
    // join, local image upload, set browsing, deck parse/detail/delete, history.
    let html = include_str!("../assets/index.html");
    let js = include_str!("../assets/app.js");
    let css = include_str!("../assets/style.css");
    assert!(html.contains("skip-link") && html.contains("id=\"main\""));
    assert!(html.contains("id=\"set-life-form\"") && html.contains("id=\"set-life-seat\""));
    assert!(html.contains("id=\"join-spectator\""));
    assert!(html.contains("id=\"image-import-form\"") && html.contains("id=\"image-file\""));
    assert!(html.contains("id=\"sets-list\"") && html.contains("id=\"parse-form\""));
    assert!(html.contains("id=\"deck-detail\"") && html.contains("id=\"history-summary\""));
    assert!(html.contains("id=\"deck-pick\"") && html.contains("id=\"logout-user\""));
    assert!(!html.contains("draggable"));
    assert!(js.contains("data-card-action") && js.contains("handleCardAction"));
    assert!(js.contains("'ATTACK'") && js.contains("'UNTAP'") && js.contains("'SET_LIFE_REQUEST'"));
    assert!(js.contains("joinSpectator") && js.contains("content_base64"));
    assert!(js.contains("viewDeck") && js.contains("deleteDeck") && js.contains("parseDeck"));
    assert!(js.contains("refreshHistory") && js.contains("connectedPresence"));
    assert!(js.contains("selfPlay") && js.contains("spectatorCount"));
    assert!(css.contains(".skip-link") && css.contains(".table-wrap") && css.contains("button.mini"));
    // Base64 decoder accepts raw, padded and data-URL forms, rejects invalid input.
    assert_eq!(decode_base64("aGVsbG8=").as_deref(), Some(&b"hello"[..]));
    assert_eq!(decode_base64("data:image/svg+xml;base64,PHN2Zz4=").as_deref(), Some(&b"<svg>"[..]));
    assert_eq!(decode_base64("YQ==").as_deref(), Some(&b"a"[..]));
    assert_eq!(decode_base64("YWI=").as_deref(), Some(&b"ab"[..]));
    assert!(decode_base64("not base64!").is_none());
    assert!(decode_base64("").is_none());
    // The same decoder feeds the local image import path used by the UI.
    let (_tmp, store) = temp_store();
    let bytes = decode_base64("PHN2ZyBhcmlhLWxhYmVsPSJ0ZXN0Ij48L3N2Zz4=").unwrap();
    let imported = store
        .import_image_bytes(&bytes, "local-card.svg", "Sol Ring", "api:local")
        .unwrap();
    assert_eq!(imported["slug"], "sol-ring");
    assert_eq!(imported["local_source"], true);
    assert_eq!(imported["remote_fetch"], false);
    assert_eq!(store.image_for("Sol Ring").unwrap().1, bytes);
}
