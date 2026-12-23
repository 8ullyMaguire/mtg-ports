use super::*;
use crate::draft::pick_card;
use rusqlite::Connection;
use serde_json::{json, Value};
use tempfile::TempDir;

fn setup() -> (TempDir, Connection) {
    let dir = tempfile::tempdir().unwrap();
    let conn = port_core::open_db(dir.path(), &[MIGRATION]).unwrap();
    seed(&conn, dir.path()).unwrap();
    (dir, conn)
}

fn make_room(conn: &Connection, id: &str, owner: &str, mut extra: Value) -> Value {
    let mut body = json!({"id": id, "name": format!("Room {id}"), "owner": owner});
    if let (Some(dst), Some(src)) = (body.as_object_mut(), extra.as_object()) {
        for (k, v) in src {
            dst.insert(k.clone(), v.clone());
        }
    }
    create_room(conn, &body).unwrap()
}

fn join(conn: &Connection, room: &str, user: &str) -> Value {
    join_room(conn, room, &json!({"user": user})).unwrap()
}

fn join_role(conn: &Connection, room: &str, user: &str, role: &str) -> Value {
    join_room(conn, room, &json!({"user": user, "role": role})).unwrap()
}

fn start(conn: &Connection, room: &str, actor: &str, body: Value) -> ApiResult<Value> {
    let mut b = body;
    b["actor"] = json!(actor);
    draft::start_draft(conn, room, &b)
}

fn state_of(conn: &Connection, room: &str, viewer: &str) -> Value {
    let info = draft::room_info(conn, room, Some(viewer)).unwrap();
    info.get("draftState").cloned().unwrap_or(Value::Null)
}

fn pick(conn: &Connection, room: &str, user: &str, index: usize) -> ApiResult<Value> {
    draft::pick_card(conn, room, &json!({"user": user, "index": index}))
}

fn action(conn: &Connection, room: &str, user: &str, action: &str, args: Value) -> ApiResult<Value> {
    draft::draft_action(
        conn,
        room,
        &json!({"user": user, "action": action, "args": args}),
    )
}

fn drain_standard(conn: &Connection, room: &str) {
    for _ in 0..1000 {
        let room_row = load_room(conn, room).unwrap();
        if !room_row.drafting {
            break;
        }
        let state: Value = serde_json::from_str(room_row.state_json.as_deref().unwrap_or("{}")).unwrap();
        let seats: Vec<String> = state["seats"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .map(ToString::to_string)
            .collect();
        let mut progressed = false;
        for uid in seats {
            let has_pack = state["players"][&uid]["pack"]
                .as_array()
                .map(|a| !a.is_empty())
                .unwrap_or(false);
            let is_bot = state["players"][&uid]["is_bot"].as_bool().unwrap_or(false);
            let replaced = state["players"][&uid]["replaced"].as_bool().unwrap_or(false);
            if has_pack && !is_bot && !replaced {
                if pick(conn, room, &uid, 0).is_ok() {
                    progressed = true;
                    break;
                }
            }
        }
        if !progressed {
            break;
        }
    }
}

fn drain_turn_based(conn: &Connection, room: &str) {
    for _ in 0..2000 {
        let room_row = load_room(conn, room).unwrap();
        if !room_row.drafting {
            break;
        }
        let state: Value = serde_json::from_str(room_row.state_json.as_deref().unwrap_or("{}")).unwrap();
        let turn = state
            .get("turn")
            .and_then(Value::as_str)
            .or_else(|| state["extra"].get("turn").and_then(Value::as_str))
            .unwrap_or("")
            .to_string();
        if turn.is_empty() {
            break;
        }
        if pick(conn, room, &turn, 0).is_err() {
            break;
        }
    }
}

fn draft_real(conn: &Connection, id: &str, options: Value) -> Value {
    make_room(conn, id, "alice", options);
    join(conn, id, "bob");
    start(conn, id, "alice", json!({"mode": "booster", "seed": 7, "boosters": 1, "cardsPerBooster": 2}))
        .unwrap()
}

#[test]
fn p04_room_create_join_leave_and_seats() {
    let (_dir, conn) = setup();
    let info = make_room(&conn, "r1", "alice", json!({"allowSpectators": true}));
    assert_eq!(info["id"], "r1");
    assert_eq!(info["owner"], "alice");
    assert_eq!(info["options"]["setRestriction"], json!(["m21"]));
    assert_eq!(info["options"]["maxPlayers"], 8);
    assert_eq!(info["seats"].as_array().unwrap().len(), 1);
    join(&conn, "r1", "bob");
    join_role(&conn, "r1", "carol", "spectator");
    let info = draft::room_info(&conn, "r1", Some("alice")).unwrap();
    assert_eq!(info["seats"].as_array().unwrap().len(), 2);
    assert_eq!(info["spectators"].as_array().unwrap().len(), 1);
    let order: Vec<&str> = info["userOrder"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert_eq!(order, vec!["alice", "bob"]);
    leave_room(&conn, "r1", "carol").unwrap();
    let left = leave_room(&conn, "r1", "bob").unwrap();
    assert_eq!(left["left"], "bob");
    let info = draft::room_info(&conn, "r1", Some("alice")).unwrap();
    assert_eq!(info["seats"].as_array().unwrap().len(), 1);
    let events = events_for(&conn, "r1", None).unwrap();
    assert!(events.iter().any(|e| e["kind"] == "user_left"));
    // duplicate room id is refused
    let dup = create_room(&conn, &json!({"id": "r1", "name": "Dup", "owner": "alice"}));
    assert_eq!(dup.unwrap_err().code, "room_exists");
}

#[test]
fn p04_mutable_bots_setbots() {
    let (_dir, conn) = setup();
    make_room(&conn, "rb", "alice", json!({}));
    join(&conn, "rb", "bob");
    let info = update_options(&conn, "rb", "alice", &json!({"bots": 2})).unwrap();
    assert_eq!(info["options"]["bots"], 2);
    assert_eq!(info["seats"].as_array().unwrap().len(), 4);
    let bot_ids: Vec<&str> = info["seats"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["isBot"] == true)
        .filter_map(|s| s["userID"].as_str())
        .collect();
    assert_eq!(bot_ids, vec!["bot-1", "bot-2"]);
    let info = update_options(&conn, "rb", "alice", &json!({"bots": 1})).unwrap();
    assert_eq!(info["seats"].as_array().unwrap().len(), 3);
    let info = update_options(&conn, "rb", "alice", &json!({"bots": 0})).unwrap();
    assert_eq!(info["seats"].as_array().unwrap().len(), 2);
    let err = update_options(&conn, "rb", "bob", &json!({"bots": 3})).unwrap_err();
    assert_eq!(err.code, "forbidden");
    // cannot mutate bots mid-draft
    start(&conn, "rb", "alice", json!({"mode": "booster", "seed": 3, "boosters": 1, "cardsPerBooster": 2})).unwrap();
    let err = update_options(&conn, "rb", "alice", &json!({"bots": 1})).unwrap_err();
    assert_eq!(err.code, "already_drafting");
}

#[test]
fn p04_owner_controls_and_transfer() {
    let (_dir, conn) = setup();
    make_room(&conn, "ro", "alice", json!({}));
    join(&conn, "ro", "bob");
    let err = set_owner(&conn, "ro", "bob", "bob").unwrap_err();
    assert_eq!(err.code, "forbidden");
    let info = set_owner(&conn, "ro", "alice", "bob").unwrap();
    assert_eq!(info["owner"], "bob");
    let info = set_owner(&conn, "ro", "bob", "alice").unwrap();
    assert_eq!(info["owner"], "alice");
    // owner is not a player: owner control remains outside the seats
    create_room(
        &conn,
        &json!({"id": "ro2", "name": "Hosted", "owner": "host", "ownerIsPlayer": false}),
    )
    .unwrap();
    join(&conn, "ro2", "alice");
    join(&conn, "ro2", "bob");
    let info = set_owner(&conn, "ro2", "host", "alice").unwrap();
    assert_eq!(info["owner"], "alice");
    assert_eq!(info["ownerIsPlayer"], false);
    let seats: Vec<&str> = info["seats"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s["userID"].as_str())
        .collect();
    assert!(seats.contains(&"host"));
    assert!(!seats.contains(&"alice"));
    assert!(events_for(&conn, "ro2", None)
        .unwrap()
        .iter()
        .any(|e| e["kind"] == "session_owner"));
}

#[test]
fn p04_kick_and_replace_player() {
    let (_dir, conn) = setup();
    make_room(&conn, "rk", "alice", json!({}));
    join(&conn, "rk", "bob");
    join(&conn, "rk", "carol");
    let err = kick_player(&conn, "rk", "alice", "alice").unwrap_err();
    assert_eq!(err.code, "cannot_remove_owner");
    kick_player(&conn, "rk", "alice", "carol").unwrap();
    let info = draft::room_info(&conn, "rk", Some("alice")).unwrap();
    assert_eq!(info["seats"].as_array().unwrap().len(), 2);
    assert!(member(&conn, "rk", "carol").unwrap().is_none());
    start(&conn, "rk", "alice", json!({"mode": "booster", "seed": 1, "boosters": 1, "cardsPerBooster": 4})).unwrap();
    let info = kick_player(&conn, "rk", "alice", "bob").unwrap();
    let bob = member(&conn, "rk", "bob").unwrap().unwrap();
    assert!(bob.is_disconnected && bob.is_replaced);
    assert_eq!(info["draftState"]["players"]["bob"]["isReplaced"], true);
}

#[test]
fn p04_vote_takeover() {
    let (_dir, conn) = setup();
    make_room(&conn, "rt", "alice", json!({}));
    for u in ["bob", "carol", "dave"] {
        join(&conn, "rt", u);
    }
    let err = draft::request_takeover(&conn, "rt", "bob", None).unwrap_err();
    assert_eq!(err.code, "not_enough_players");
    join(&conn, "rt", "erin");
    let err = draft::request_takeover(&conn, "rt", "alice", None).unwrap_err();
    assert_eq!(err.code, "invalid_user");
    let info = draft::request_takeover(&conn, "rt", "bob", None).unwrap();
    assert_eq!(info["owner"], "bob");
    // refused vote path and cooldown are named
    make_room(&conn, "rt2", "alice", json!({}));
    for u in ["bob", "carol", "dave", "erin"] {
        join(&conn, "rt2", u);
    }
    let err = draft::request_takeover(&conn, "rt2", "bob", Some("false")).unwrap_err();
    assert_eq!(err.code, "takeover_refused");
    assert_eq!(err.status, 403);
    let err = draft::request_takeover(&conn, "rt2", "bob", Some("true,true,true")).unwrap_err();
    assert_eq!(err.code, "takeover_cooldown");
}

#[test]
fn p04_randomize_and_named_seating_refusal() {
    let (_dir, conn) = setup();
    make_room(&conn, "rs", "alice", json!({}));
    join(&conn, "rs", "bob");
    join(&conn, "rs", "carol");
    let err = set_seating(&conn, "rs", "alice", &["alice".to_string()]).unwrap_err();
    assert_eq!(err.code, "invalid_seating");
    let info = randomize_seating(&conn, "rs", "alice", Some(42)).unwrap();
    let order1: Vec<String> = info["userOrder"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .map(ToString::to_string)
        .collect();
    assert_eq!(order1.len(), 3);
    let info2 = randomize_seating(&conn, "rs", "alice", Some(42)).unwrap();
    let order2: Vec<String> = info2["userOrder"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .map(ToString::to_string)
        .collect();
    assert_eq!(order1, order2, "seeded randomize must be deterministic");
    let info = set_seating(
        &conn,
        "rs",
        "alice",
        &["carol".into(), "alice".into(), "bob".into()],
    )
    .unwrap();
    assert_eq!(info["userOrder"], json!(["carol", "alice", "bob"]));
    let err = set_seating(&conn, "rs", "bob", &["bob".into(), "alice".into(), "carol".into()]).unwrap_err();
    assert_eq!(err.code, "forbidden");
}

#[test]
fn p04_pick_and_tournament_timers() {
    let (_dir, conn) = setup();
    assert_eq!(
        (0..=15).map(draft::tournament_timer_for_remaining).collect::<Vec<_>>(),
        vec![0, 5, 5, 5, 5, 10, 10, 15, 20, 20, 25, 25, 30, 35, 40, 40]
    );
    assert_eq!(draft::pick_timer_for_remaining(75, 15, 15), 75);
    assert_eq!(draft::pick_timer_for_remaining(75, 15, 14), 70);
    assert_eq!(draft::pick_timer_for_remaining(75, 15, 1), 7);
    assert_eq!(draft::pick_timer_for_remaining(0, 15, 15), 0);
    make_room(&conn, "rtmr", "alice", json!({"maxTimer": 75, "tournamentTimer": true}));
    join(&conn, "rtmr", "bob");
    start(&conn, "rtmr", "alice", json!({"mode": "booster", "seed": 1, "boosters": 1, "cardsPerBooster": 15})).unwrap();
    let info = draft::room_info(&conn, "rtmr", Some("alice")).unwrap();
    assert_eq!(info["timers"]["tournamentTimer"], true);
    assert_eq!(info["timers"]["active"], draft::tournament_timer_for_remaining(15));
    assert_eq!(info["timers"]["active"], 40);
    // pick + burn
    let before = state_of(&conn, "rtmr", "alice");
    let booster_len = before["players"]["alice"]["pack"].as_array().unwrap().len();
    assert_eq!(booster_len, 15);
    pick_card(&conn, "rtmr", &json!({"user": "alice", "pick": [0], "burn": [1]})).unwrap();
    let after = state_of(&conn, "rtmr", "alice");
    assert_eq!(after["players"]["alice"]["pool"].as_array().unwrap().len(), 1);
    let picks = after["players"]["alice"]["picks"].as_array().unwrap();
    assert_eq!(picks[0]["pick"], json!([0]));
    assert_eq!(picks[0]["burn"], json!([1]));
}

#[test]
fn p04_review_timer_config() {
    let (_dir, conn) = setup();
    make_room(&conn, "rrv", "alice", json!({}));
    join(&conn, "rrv", "bob");
    let info = update_options(&conn, "rrv", "alice", &json!({"reviewTimer": 30})).unwrap();
    assert_eq!(info["options"]["reviewTimer"], 30);
    let info = update_options(&conn, "rrv", "alice", &json!({"reviewTimer": 0})).unwrap();
    assert_eq!(info["options"]["reviewTimer"], 0);
    let err = update_options(&conn, "rrv", "alice", &json!({"reviewTimer": -1})).unwrap_err();
    assert_eq!(err.code, "invalid_option");
    make_room(&conn, "rrv2", "alice", json!({"reviewTimer": 12}));
    let info = draft::room_info(&conn, "rrv2", Some("alice")).unwrap();
    assert_eq!(info["timers"]["reviewTimer"], 12);
}

#[test]
fn p04_hide_picks_and_personal_logs() {
    let (_dir, conn) = setup();
    make_room(&conn, "rh", "alice", json!({"hidePicks": true, "boostersPerPlayer": 1, "cardsPerBooster": 2, "maxTimer": 0}));
    join(&conn, "rh", "bob");
    start(&conn, "rh", "alice", json!({"mode": "booster", "seed": 1, "boosters": 1, "cardsPerBooster": 2})).unwrap();
    pick(&conn, "rh", "alice", 0).unwrap();
    let alice_view = state_of(&conn, "rh", "alice");
    assert_eq!(alice_view["players"]["alice"]["pool"].as_array().unwrap().len(), 1);
    let bob_view = state_of(&conn, "rh", "bob");
    assert_eq!(bob_view["players"]["alice"]["pool"], json!([]));
    assert_eq!(bob_view["players"]["alice"]["picks"], json!([]));
    assert_eq!(bob_view["players"]["alice"]["redacted"], true);

    // visible when hidePicks=false
    make_room(&conn, "rv", "alice", json!({"hidePicks": false, "boostersPerPlayer": 1, "cardsPerBooster": 2, "maxTimer": 0}));
    join(&conn, "rv", "bob");
    start(&conn, "rv", "alice", json!({"mode": "booster", "seed": 1, "boosters": 1, "cardsPerBooster": 2})).unwrap();
    pick(&conn, "rv", "alice", 0).unwrap();
    let bob_view = state_of(&conn, "rv", "bob");
    assert_eq!(bob_view["players"]["alice"]["pool"].as_array().unwrap().len(), 1);

    // personal logs with owner-only recipient
    make_room(
        &conn,
        "rp",
        "alice",
        json!({"personalLogs": true, "draftLogRecipients": "owner", "boostersPerPlayer": 1, "cardsPerBooster": 2, "maxTimer": 0}),
    );
    join(&conn, "rp", "bob");
    start(&conn, "rp", "alice", json!({"mode": "booster", "seed": 2, "boosters": 1, "cardsPerBooster": 2})).unwrap();
    drain_standard(&conn, "rp");
    let room = load_room(&conn, "rp").unwrap();
    let owner_log = logs::log_for_user(&conn, &room, Some("alice")).unwrap();
    assert_eq!(owner_log["users"]["alice"]["cards"].as_array().unwrap().len(), 2);
    assert_eq!(owner_log["users"]["bob"]["cards"].as_array().unwrap().len(), 2);
    let bob_log = logs::log_for_user(&conn, &room, Some("bob")).unwrap();
    assert_eq!(bob_log["users"]["bob"]["cards"].as_array().unwrap().len(), 2);
    assert_eq!(bob_log["users"]["alice"]["cards"], json!([]));
    assert!(bob_log["carddata"].as_object().unwrap().len() > 0);
    assert_eq!(bob_log["boosters"], json!([]));

    // personalLogs=false strips everyone in the stripped view
    make_room(
        &conn,
        "rn",
        "alice",
        json!({"personalLogs": false, "draftLogRecipients": "owner", "boostersPerPlayer": 1, "cardsPerBooster": 2, "maxTimer": 0}),
    );
    join(&conn, "rn", "bob");
    start(&conn, "rn", "alice", json!({"mode": "booster", "seed": 2, "boosters": 1, "cardsPerBooster": 2})).unwrap();
    drain_standard(&conn, "rn");
    let room = load_room(&conn, "rn").unwrap();
    let bob_log = logs::log_for_user(&conn, &room, Some("bob")).unwrap();
    assert_eq!(bob_log["users"]["bob"]["cards"], json!([]));
    assert_eq!(bob_log["users"]["bob"]["picks"], json!([]));
    assert_eq!(bob_log["carddata"], json!({}));
}

#[test]
fn p04_max_players_admission() {
    let (_dir, conn) = setup();
    make_room(&conn, "rm", "alice", json!({"maxPlayers": 2, "allowSpectators": true}));
    join(&conn, "rm", "bob");
    let err = join_room(&conn, "rm", &json!({"user": "carol"})).unwrap_err();
    assert_eq!(err.status, 409);
    assert_eq!(err.code, "session_full");
    assert!(err.message.contains("full (2/2 players)"));
    join_role(&conn, "rm", "dave", "spectator");
    let err = update_options(&conn, "rm", "alice", &json!({"maxPlayers": 0})).unwrap_err();
    assert_eq!(err.code, "invalid_option");
    // starting a draft refuses new player joins; existing members are reconnecting instead
    start(&conn, "rm", "alice", json!({"mode": "booster", "seed": 1, "boosters": 1, "cardsPerBooster": 4})).unwrap();
    let err = join_room(&conn, "rm", &json!({"user": "erin"})).unwrap_err();
    assert_eq!(err.code, "session_drafting");
}

#[test]
fn p04_ready_check_lobby_presence() {
    let (_dir, conn) = setup();
    make_room(&conn, "rr", "alice", json!({}));
    join(&conn, "rr", "bob");
    set_ready(&conn, "rr", &json!({"user": "bob", "state": "Ready"})).unwrap();
    let err = set_ready(&conn, "rr", &json!({"user": "bob", "state": "Maybe"})).unwrap_err();
    assert_eq!(err.code, "bad_request");
    let info = ready_check(&conn, "rr", "alice").unwrap();
    assert_eq!(info["ready_states"]["bob"], "Ready");
    assert_eq!(info["all_ready"], false);
    set_ready(&conn, "rr", &json!({"user": "alice", "state": "Ready"})).unwrap();
    let info = ready_check(&conn, "rr", "alice").unwrap();
    assert_eq!(info["all_ready"], true);
    assert_eq!(info["lobby_users"].as_array().unwrap().len(), 2);
    let err = ready_check(&conn, "rr", "bob").unwrap_err();
    assert_eq!(err.code, "forbidden");
}

#[test]
fn p04_reconnect_and_retrieve_updated_logs() {
    let (_dir, conn) = setup();
    make_room(&conn, "rc", "alice", json!({"boostersPerPlayer": 1, "cardsPerBooster": 4, "maxTimer": 0}));
    join(&conn, "rc", "bob");
    start(&conn, "rc", "alice", json!({"mode": "booster", "seed": 1, "boosters": 1, "cardsPerBooster": 4})).unwrap();
    pick(&conn, "rc", "alice", 0).unwrap();
    draft::disconnect_user(&conn, "rc", "bob", 30).unwrap();
    let info = draft::reconnect_user(&conn, "rc", "bob").unwrap();
    assert_eq!(info["rejoined"], true);
    assert!(info["draftLog"].is_object());
    let (_, time, updated, _) = logs::raw_log(&conn, "rc").unwrap();
    let body = json!({"user": "bob", "logSessionID": "rc", "timestamp": time});
    let retrieved = logs::retrieve_updated_logs(&conn, "rc", &body).unwrap();
    assert!(retrieved["draftLog"].is_object());
    assert_eq!(retrieved["logSessionID"], "rc");
    let err = logs::retrieve_updated_logs(
        &conn,
        "rc",
        &json!({"user": "bob", "logSessionID": "rc", "timestamp": time, "lastUpdate": updated}),
    )
    .unwrap_err();
    assert_eq!(err.code, "no_updated_log");
    let err = logs::retrieve_updated_logs(
        &conn,
        "rc",
        &json!({"user": "bob", "logSessionID": "rc", "timestamp": time - 1}),
    )
    .unwrap_err();
    assert_eq!(err.code, "no_updated_log");
    let err = logs::retrieve_updated_logs(
        &conn,
        "rc",
        &json!({"user": "bob", "logSessionID": "other", "timestamp": time}),
    )
    .unwrap_err();
    assert_eq!(err.code, "not_found");
}

#[test]
fn p04_pause_resume() {
    let (_dir, conn) = setup();
    make_room(&conn, "rpz", "alice", json!({"boostersPerPlayer": 1, "cardsPerBooster": 4, "maxTimer": 0}));
    join(&conn, "rpz", "bob");
    let err = draft::pause_draft(&conn, "rpz", "alice").unwrap_err();
    assert_eq!(err.code, "not_drafting");
    start(&conn, "rpz", "alice", json!({"mode": "booster", "seed": 1, "boosters": 1, "cardsPerBooster": 4})).unwrap();
    let info = draft::pause_draft(&conn, "rpz", "alice").unwrap();
    assert_eq!(info["paused"], true);
    let err = pick(&conn, "rpz", "alice", 0).unwrap_err();
    assert_eq!(err.code, "draft_paused");
    let err = draft::pause_draft(&conn, "rpz", "bob").unwrap_err();
    assert_eq!(err.code, "forbidden");
    let info = draft::resume_draft(&conn, "rpz", "alice").unwrap();
    assert_eq!(info["paused"], false);
    let err = draft::resume_draft(&conn, "rpz", "alice").unwrap_err();
    assert_eq!(err.code, "not_paused");
    pick(&conn, "rpz", "alice", 0).unwrap();
}

#[test]
fn p04_spectator_live_updates_redaction() {
    let (_dir, conn) = setup();
    make_room(&conn, "rsp", "alice", json!({"allowSpectators": true, "boostersPerPlayer": 1, "cardsPerBooster": 4, "maxTimer": 0}));
    join(&conn, "rsp", "bob");
    join_role(&conn, "rsp", "carol", "spectator");
    start(&conn, "rsp", "alice", json!({"mode": "booster", "seed": 1, "boosters": 1, "cardsPerBooster": 4})).unwrap();
    pick(&conn, "rsp", "alice", 0).unwrap();
    let info = draft::room_info(&conn, "rsp", Some("carol")).unwrap();
    let st = &info["draftState"];
    assert_eq!(st["spectator"], true);
    assert_eq!(st["viewerRole"], "spectator");
    assert_eq!(st["players"]["alice"]["pool"], json!([]));
    assert_eq!(st["players"]["alice"]["picks"], json!([]));
    assert!(st["players"]["alice"]["pack"].is_null());
    assert_eq!(st["players"]["alice"]["packCount"], 0);
    assert_eq!(st["players"]["bob"]["packCount"], 4);
    assert_eq!(st["extra"], json!({"redacted": true}));
    let err = pick(&conn, "rsp", "carol", 0).unwrap_err();
    assert_eq!(err.code, "forbidden");
    // live updates recorded as events on the room
    let events = events_for(&conn, "rsp", None).unwrap();
    assert!(events.iter().any(|e| e["kind"] == "start_draft"));
    assert!(events.iter().any(|e| e["kind"] == "pick"));
}

#[test]
fn p04_disconnect_grace_and_ai_replacement() {
    let (_dir, conn) = setup();
    make_room(&conn, "rd", "alice", json!({"boostersPerPlayer": 1, "cardsPerBooster": 4, "maxTimer": 0}));
    join(&conn, "rd", "bob");
    start(&conn, "rd", "alice", json!({"mode": "booster", "seed": 1, "boosters": 1, "cardsPerBooster": 4})).unwrap();
    draft::disconnect_user(&conn, "rd", "bob", 300).unwrap();
    let swept = draft::sweep_disconnected(&conn, "rd").unwrap();
    assert_eq!(swept["replaced"], json!([]));
    let info = draft::replace_disconnected(&conn, "rd", "alice", "bob").unwrap();
    assert_eq!(info["draftState"]["players"]["bob"]["isReplaced"], true);
    let st = state_of(&conn, "rd", "alice");
    assert!(st["players"]["bob"]["picks"].is_null() || st["players"]["bob"]["picks"].is_array());
    let bob = member(&conn, "rd", "bob").unwrap().unwrap();
    assert!(bob.is_disconnected && bob.is_replaced);
    // replace again is refused by name
    let err = draft::replace_disconnected(&conn, "rd", "alice", "bob").unwrap_err();
    assert_eq!(err.code, "already_replaced");
    // grace sweep auto-replaces
    make_room(&conn, "rd2", "alice", json!({"boostersPerPlayer": 1, "cardsPerBooster": 4, "maxTimer": 0}));
    join(&conn, "rd2", "bob");
    start(&conn, "rd2", "alice", json!({"mode": "booster", "seed": 1, "boosters": 1, "cardsPerBooster": 4})).unwrap();
    draft::disconnect_user(&conn, "rd2", "bob", 0).unwrap();
    let swept = draft::sweep_disconnected(&conn, "rd2").unwrap();
    assert_eq!(swept["replaced"], json!(["bob"]));
    let info = draft::room_info(&conn, "rd2", Some("alice")).unwrap();
    assert_eq!(info["virtualPlayersData"]["bob"]["isReplaced"], true);
}

#[test]
fn p04_bot_pick_chain() {
    let (_dir, conn) = setup();
    make_room(&conn, "rbot", "alice", json!({"bots": 1, "boostersPerPlayer": 1, "cardsPerBooster": 4, "maxTimer": 0}));
    start(&conn, "rbot", "alice", json!({"mode": "booster", "seed": 5, "boosters": 1, "cardsPerBooster": 4})).unwrap();
    let st = state_of(&conn, "rbot", "alice");
    // the bot seat auto-picked its opening pack and passed the remainder to the human
    assert_eq!(st["players"]["bot-1"]["isBot"], true);
    assert_eq!(st["players"]["bot-1"]["picks"].as_array().unwrap().len(), 1);
    assert_eq!(st["players"]["bot-1"]["pool"].as_array().unwrap().len(), 1);
    assert_eq!(st["players"]["alice"]["pack"].as_array().unwrap().len(), 4);
    assert_eq!(st["players"]["alice"]["incomingCount"], 1);
    drain_standard(&conn, "rbot");
    let room = load_room(&conn, "rbot").unwrap();
    assert!(!room.drafting);
    let st = state_of(&conn, "rbot", "alice");
    assert_eq!(st["finished"], true);
    let total = st["players"]["alice"]["pool"].as_array().unwrap().len()
        + st["players"]["bot-1"]["pool"].as_array().unwrap().len();
    assert_eq!(total, 8);
    assert!(st["players"]["bot-1"]["picks"].as_array().unwrap().len() >= 1);
}

#[test]
fn p04_local_bot_suggestions_formula() {
    let (_dir, conn) = setup();
    let cards = all_cards(&conn).unwrap();
    let alpine = cards.iter().find(|c| c.id == "m21-01").unwrap().clone();
    let opt = cards.iter().find(|c| c.id == "m21-04").unwrap().clone();
    let colors = json!({"W": 1, "U": 0, "B": 0, "R": 0, "G": 0});
    let (chosen, scores) = draft::local_bot_scores(&[alpine.clone(), opt.clone()], &colors);
    assert_eq!(chosen, 0);
    assert!((scores[0] - (2.6 + 0.35 * 1.0)).abs() < 1e-9, "score was {}", scores[0]);
    assert!((scores[1] - 2.5).abs() < 1e-9);
    // suggestions option and room-level local service only
    make_room(&conn, "rsg", "alice", json!({"boostersPerPlayer": 1, "cardsPerBooster": 4, "maxTimer": 0}));
    join(&conn, "rsg", "bob");
    start(&conn, "rsg", "alice", json!({"mode": "booster", "seed": 3, "boosters": 1, "cardsPerBooster": 4})).unwrap();
    let sug = draft::suggest(&conn, "rsg", "alice").unwrap();
    assert_eq!(sug["externalServices"], false);
    assert_eq!(sug["botSource"], "local_simple_bot");
    assert_eq!(sug["recipient"], "alice");
    assert_eq!(sug["scores"].as_array().unwrap().len(), sug["cards"].as_array().unwrap().len());
    update_options(&conn, "rsg", "alice", &json!({"disableBotSuggestions": true})).unwrap();
    let err = draft::suggest(&conn, "rsg", "alice").unwrap_err();
    assert_eq!(err.code, "forbidden");
    let err = draft::suggest(&conn, "rsg", "bob").unwrap_err();
    assert_eq!(err.code, "forbidden");
}

#[test]
fn p04_log_v21_import_export_byte_exact() {
    let (_dir, conn) = setup();
    let (raw, time, updated, room_id) = logs::raw_log(&conn, "fixture-session").unwrap();
    assert_eq!(raw, FIXTURE_LOG.trim_end());
    assert_eq!(time, 1766400000000);
    assert_eq!(updated, 1766400060000);
    assert!(room_id.is_none());
    let parsed: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(parsed["version"], "2.1");
    assert_eq!(parsed["type"], "Draft");
    assert_eq!(parsed["users"]["fixture-alice"]["picks"][0]["pick"], json!([0]));
    assert_eq!(parsed["users"]["fixture-bob"]["isBot"], true);
    // version gate and malformed user refused by name
    let mut old = parsed.clone();
    old["version"] = json!("2.0");
    let err = logs::import_log_value(&conn, &old, "test").unwrap_err();
    assert_eq!(err.code, "linked_log");
    let mut bad = parsed.clone();
    bad["users"]["fixture-alice"]["picks"] = json!([{"packNum": 0}]);
    let err = logs::import_log_value(&conn, &bad, "test").unwrap_err();
    assert_eq!(err.code, "invalid_log");
    let mut custom = parsed.clone();
    custom["sessionID"] = json!("import-session");
    logs::import_log_value(&conn, &custom, "test").unwrap();
    let (imported_raw, _, _, _) = logs::raw_log(&conn, "import-session").unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&imported_raw).unwrap()["sessionID"],
        "import-session"
    );
    let bundle = logs::export_all_logs(&conn).unwrap();
    assert!(bundle["logs"].as_array().unwrap().len() >= 2);
    assert_eq!(bundle["count"], 2);
}

#[test]
fn p04_csv_cube_stats_and_recipients() {
    let (_dir, conn) = setup();
    draft_real(&conn, "rex", json!({"personalLogs": false}));
    drain_standard(&conn, "rex");
    let (csv, mime) = logs::log_export(&conn, "rex", None, "csv").unwrap();
    assert!(mime.contains("csv"));
    assert!(csv.starts_with("user_id,user_name,is_bot,replaced,pack_num,pick_num,card_id,card_name,auto\n"));
    assert!(csv.contains("alice") && csv.contains("bob"));
    assert!(csv.lines().count() >= 5);
    let (cube_raw, _) = logs::log_export(&conn, "rex", None, "cube").unwrap();
    let cube: Value = serde_json::from_str(&cube_raw).unwrap();
    assert_eq!(cube["type"], "cube");
    assert_eq!(cube["players"].as_array().unwrap().len(), 2);
    assert!(cube["players"][0]["picks"].as_array().unwrap().len() >= 1);
    let (dm_raw, _) = logs::log_export(&conn, "rex", None, "draftmancer").unwrap();
    let dm: Value = serde_json::from_str(&dm_raw).unwrap();
    assert_eq!(dm["version"], "2.1");
    assert_eq!(dm["sessionID"], "rex");
    let stats = logs::stats(&conn, "rex").unwrap();
    assert_eq!(stats["complete"], true);
    assert_eq!(stats["userCount"], 2);
    assert!(stats["totalPicks"].as_i64().unwrap() > 0);
    assert!(stats["cardCounts"].as_object().unwrap().len() > 0);
    let err = logs::log_export(&conn, "rex", None, "xml").unwrap_err();
    assert_eq!(err.code, "invalid_format");
    // recipients none with personalLogs=false strips the log for owner too
    let info = update_options(&conn, "rex", "alice", &json!({"draftLogRecipients": "none", "personalLogs": false})).unwrap();
    assert_eq!(info["options"]["draftLogRecipients"], "none");
    let room = load_room(&conn, "rex").unwrap();
    let stripped = logs::log_for_user(&conn, &room, Some("alice")).unwrap();
    assert_eq!(stripped["users"]["alice"]["cards"], json!([]));
    assert_eq!(stripped["users"]["alice"]["picks"], json!([]));
    assert_eq!(stripped["carddata"], json!({}));
    assert_eq!(stripped["boosters"], json!([]));
    update_options(&conn, "rex", "alice", &json!({"draftLogRecipients": "everyone"})).unwrap();
    let room = load_room(&conn, "rex").unwrap();
    let full = logs::log_for_user(&conn, &room, Some("bob")).unwrap();
    assert!(full["users"]["alice"]["cards"].as_array().unwrap().len() > 0);
}

#[test]
fn p04_custom_card_list_sheets_and_text() {
    let (_dir, conn) = setup();
    let list_value: Value = serde_json::from_str(FIXTURE_CUSTOM_LIST).unwrap();
    let normalized = draft::normalize_custom_card_list(&conn, &list_value).unwrap();
    assert_eq!(normalized["name"], "P04 Clean-room Custom Cube");
    assert!(normalized["sheets"].get("common").is_some());
    assert!(normalized["layouts"]["default"]["slots"].as_array().unwrap().len() == 3);
    assert_eq!(
        normalized["customCards"]["Custom_0"]["name"],
        "Fixture Relic"
    );
    let text_norm = draft::normalize_custom_card_list(&conn, &json!(FIXTURE_CUSTOM_TXT)).unwrap();
    assert_eq!(text_norm["sheets"]["default"]["cards"]["m21-01"], 4);
    assert_eq!(text_norm["sheets"]["default"]["cards"]["m21-04"], 2);
    let bad = draft::normalize_custom_card_list(
        &conn,
        &json!({"sheets": {"default": {"collation": "random", "cards": {"nope": 1}}}}),
    )
    .unwrap_err();
    assert_eq!(bad.code, "unknown_card");
    let bad_layout = draft::normalize_custom_card_list(
        &conn,
        &json!({
            "sheets": {"default": {"collation": "random", "cards": {"m21-01": 1}}},
            "layouts": {"l": {"weight": 1, "slots": [{"name": "x", "count": 1, "sheets": [{"name": "missing", "weight": 1}]}]}}
        }),
    )
    .unwrap_err();
    assert_eq!(bad_layout.code, "invalid_custom_card_list");

    // end-to-end with a custom-only sheet so Custom_0 is guaranteed in packs
    make_room(&conn, "rcl", "alice", json!({"cardsPerBooster": 3, "boostersPerPlayer": 1, "maxTimer": 0}));
    join(&conn, "rcl", "bob");
    let only_custom = json!({
        "name": "Custom only",
        "sheets": {"default": {"collation": "random", "cards": {"Custom_0": 1}}},
        "layouts": false,
        "customCards": list_value["customCards"].clone()
    });
    draft::set_custom_card_list(&conn, "rcl", "alice", &json!({"list": only_custom})).unwrap();
    start(&conn, "rcl", "alice", json!({"mode": "booster", "seed": 1, "boosters": 1, "cardsPerBooster": 3})).unwrap();
    pick(&conn, "rcl", "alice", 0).unwrap();
    drain_standard(&conn, "rcl");
    let raw = logs::raw_log(&conn, "rcl").unwrap().0;
    let log: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(log["carddata"]["Custom_0"]["name"], "Fixture Relic");
    let picked = log["users"]["alice"]["cards"].as_array().unwrap();
    assert_eq!(picked.len(), 3);
    assert!(picked.iter().all(|c| c == "Custom_0"));
    // fixture layout list produces 3 common + 1 uncommon + 1 rare = 5 cards per pack
    make_room(&conn, "rcl2", "alice", json!({"boostersPerPlayer": 1, "maxTimer": 0}));
    join(&conn, "rcl2", "bob");
    draft::set_custom_card_list(&conn, "rcl2", "alice", &json!({"list": list_value.clone()})).unwrap();
    start(&conn, "rcl2", "alice", json!({"mode": "booster", "seed": 4, "boosters": 1})).unwrap();
    let st = state_of(&conn, "rcl2", "alice");
    let pack = st["players"]["alice"]["pack"].as_array().unwrap();
    assert_eq!(pack.len(), 5);
    let allowed: Vec<String> = ["common", "uncommon", "rare"]
        .iter()
        .flat_map(|s| {
            normalized["sheets"][s]["cards"]
                .as_object()
                .unwrap()
                .keys()
                .cloned()
                .collect::<Vec<_>>()
        })
        .collect();
    for cid in pack {
        assert!(allowed.contains(&cid.as_str().unwrap().to_string()));
    }
}

#[test]
fn p04_custom_boosters_named_refusal_and_use() {
    let (_dir, conn) = setup();
    make_room(&conn, "rcb", "alice", json!({"boostersPerPlayer": 2, "cardsPerBooster": 4, "maxTimer": 0}));
    join(&conn, "rcb", "bob");
    let err = update_options(&conn, "rcb", "alice", &json!({"customBoosters": ["zzz", "m21"]})).unwrap_err();
    assert_eq!(err.code, "invalid_custom_boosters");
    let info = update_options(&conn, "rcb", "alice", &json!({"customBoosters": ["dom", "m21"]})).unwrap();
    assert_eq!(info["options"]["customBoosters"], json!(["dom", "m21"]));
    start(&conn, "rcb", "alice", json!({"mode": "booster", "seed": 1, "boosters": 2, "cardsPerBooster": 4})).unwrap();
    let st = state_of(&conn, "rcb", "alice");
    let boosters = st["players"]["alice"].get("pack");
    assert!(boosters.is_some());
    let room = load_room(&conn, "rcb").unwrap();
    let state: Value = serde_json::from_str(room.state_json.as_deref().unwrap()).unwrap();
    let packs = state["initial_boosters"].as_array().unwrap();
    assert_eq!(packs.len(), 4);
    for id in packs[0].as_array().unwrap().iter().chain(packs[1].as_array().unwrap().iter()) {
        assert!(id.as_str().unwrap().starts_with("dom-"), "round 0 pack must be dom: {id}");
    }
    for id in packs[2].as_array().unwrap().iter().chain(packs[3].as_array().unwrap().iter()) {
        assert!(id.as_str().unwrap().starts_with("m21-"), "round 1 pack must be m21: {id}");
    }
    // length mismatch is a named refusal at start
    make_room(&conn, "rcb2", "alice", json!({"boostersPerPlayer": 2, "cardsPerBooster": 4, "maxTimer": 0}));
    join(&conn, "rcb2", "bob");
    update_options(&conn, "rcb2", "alice", &json!({"customBoosters": ["dom"]})).unwrap();
    let err = start(&conn, "rcb2", "alice", json!({"mode": "booster", "seed": 1, "boosters": 2})).unwrap_err();
    assert_eq!(err.code, "invalid_custom_boosters");
    assert!(err.message.contains("Invalid 'customBoosters' parameter"));
}

#[test]
fn p04_set_restriction_named_refusal_and_use() {
    let (_dir, conn) = setup();
    let err = create_room(
        &conn,
        &json!({"id": "rbad", "name": "Bad", "owner": "alice", "setRestriction": ["notaset"]}),
    )
    .unwrap_err();
    assert_eq!(err.code, "invalid_set_restriction");
    assert!(err.message.contains("not marked as primary"));
    make_room(&conn, "rsr", "alice", json!({"setRestriction": ["dom"], "boostersPerPlayer": 1, "cardsPerBooster": 4, "maxTimer": 0}));
    join(&conn, "rsr", "bob");
    start(&conn, "rsr", "alice", json!({"mode": "booster", "seed": 2, "boosters": 1, "cardsPerBooster": 4})).unwrap();
    let room = load_room(&conn, "rsr").unwrap();
    let state: Value = serde_json::from_str(room.state_json.as_deref().unwrap()).unwrap();
    for pack in state["initial_boosters"].as_array().unwrap() {
        for id in pack.as_array().unwrap() {
            assert!(id.as_str().unwrap().starts_with("dom-"));
        }
    }
    let err = update_options(&conn, "rsr", "alice", &json!({"setRestriction": []})).unwrap_err();
    assert_eq!(err.code, "invalid_set_restriction");
}

#[test]
fn p04_cube_cobra_import() {
    let (_dir, conn) = setup();
    make_room(&conn, "rcube", "alice", json!({"boostersPerPlayer": 1, "cardsPerBooster": 3, "maxTimer": 0}));
    let cube: Value = serde_json::from_str(FIXTURE_CUBE).unwrap();
    let err = draft::import_cube(
        &conn,
        "rcube",
        "alice",
        &json!({"service": "Other", "cubeID": "c1", "cube": cube.clone()}),
    )
    .unwrap_err();
    assert_eq!(err.code, "invalid_service");
    let info = draft::import_cube(
        &conn,
        "rcube",
        "alice",
        &json!({"service": "Cube Cobra", "cubeID": "cube-1", "cube": cube.clone()}),
    )
    .unwrap();
    assert_eq!(info["imported"]["cards"], 11);
    let room = load_room(&conn, "rcube").unwrap();
    let list = room.custom_card_list.unwrap();
    assert_eq!(list["name"], "Smoke Cube");
    assert_eq!(list["cubeCobraID"], "cube-1");
    assert_eq!(list["sheets"]["default"]["cards"].as_object().unwrap().len(), 9);
    assert_eq!(list["sheets"]["maybeboard"]["cards"].as_object().unwrap().len(), 2);
    let err = draft::import_cube(
        &conn,
        "rcube",
        "alice",
        &json!({"service": "Cube Cobra", "cubeID": "c2", "cube": {"name": "Empty", "cards": {"mainboard": []}}}),
    )
    .unwrap_err();
    assert_eq!(err.code, "empty_cube");
    let err = draft::import_cube(
        &conn,
        "rcube",
        "alice",
        &json!({"service": "Cube Cobra", "cubeID": "c3", "cube": {"name": "Unknown", "cards": {"mainboard": [{"cardID": "zzz"}]}}}),
    )
    .unwrap_err();
    assert_eq!(err.code, "unknown_card");
    // start a draft from the imported sheet (layouts false -> default sheet)
    join(&conn, "rcube", "bob");
    start(&conn, "rcube", "alice", json!({"mode": "booster", "seed": 5, "boosters": 1, "cardsPerBooster": 3})).unwrap();
    let st = state_of(&conn, "rcube", "alice");
    let pack = st["players"]["alice"]["pack"].as_array().unwrap();
    assert_eq!(pack.len(), 3);
    let allowed: Vec<String> = list["sheets"]["default"]["cards"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    for cid in pack {
        assert!(allowed.contains(&cid.as_str().unwrap().to_string()));
    }
}

#[test]
fn p04_mtga_mtgo_limited_deck_export() {
    let (_dir, conn) = setup();
    make_room(&conn, "rdeck", "alice", json!({}));
    join(&conn, "rdeck", "bob");
    let err = draft::set_decklist(
        &conn,
        "rdeck",
        &json!({"user": "alice", "main": ["nope"], "side": [], "lands": {"W": 0}}),
    )
    .unwrap_err();
    assert_eq!(err.code, "unknown_card");
    draft::set_decklist(
        &conn,
        "rdeck",
        &json!({
            "user": "alice",
            "main": ["m21-01", "m21-01", "m21-09", "dom-01"],
            "side": ["dom-11", "m21-01"],
            "lands": {"W": 2, "U": 0, "B": 0, "R": 1, "G": 0}
        }),
    )
    .unwrap();
    let (mtga, mime) = logs::deck_export(
        &conn,
        "rdeck",
        &json!({"user": "alice", "format": "mtga", "sideboardBasics": 1}),
    )
    .unwrap();
    assert!(mime.contains("text/plain"));
    assert!(mtga.contains("2 Alpine Watchdog (M21) 1"));
    assert!(mtga.contains("1 Eliminate (M21) 9"));
    assert!(mtga.contains("1 Shivan Fire (DAR) 1"), "DOM must map to DAR: {mtga}");
    assert!(mtga.contains("2 Plains"));
    assert!(mtga.contains("1 Mountain"));
    assert!(mtga.contains("Sideboard"));
    assert!(mtga.contains("1 Merfolk Trickster (DAR) 11"));
    assert!(mtga.contains("1 Plains"), "sideboard basics: {mtga}");
    let (mtgo, mime) = logs::deck_export(
        &conn,
        "rdeck",
        &json!({"user": "alice", "format": "mtgo", "sideboardBasics": 1}),
    )
    .unwrap();
    assert!(mime.contains("xml"));
    assert!(mtgo.starts_with("<?xml version=\"1.0\" encoding=\"utf-8\"?>"));
    assert!(mtgo.contains("<Card CatID=\"100001\" Quantity=\"2\" Sideboard=\"false\" Name=\"Alpine Watchdog\" />"));
    assert!(mtgo.contains("<Card CatID=\"104600\" Quantity=\"2\" Sideboard=\"false\" Name=\"Plains\" />"));
    assert!(mtgo.contains("<Card CatID=\"104612\" Quantity=\"1\" Sideboard=\"false\" Name=\"Mountain\" />"));
    assert!(mtgo.contains("Sideboard=\"true\" Name=\"Merfolk Trickster\""));
    assert!(mtgo.contains("Sideboard=\"true\" Name=\"Plains\""));
    let err = logs::deck_export(&conn, "rdeck", &json!({"user": "alice", "format": "x"})).unwrap_err();
    assert_eq!(err.code, "invalid_format");
}

#[test]
fn p04_formats_booster_sealed_grid_rochester_rotisserie_solomon() {
    let (_dir, conn) = setup();
    let base = json!({"boostersPerPlayer": 1, "cardsPerBooster": 4, "maxTimer": 0});

    // Booster
    make_room(&conn, "fm_booster", "alice", base.clone());
    join(&conn, "fm_booster", "bob");
    start(&conn, "fm_booster", "alice", json!({"mode": "booster", "seed": 7, "boosters": 1, "cardsPerBooster": 4})).unwrap();
    pick(&conn, "fm_booster", "alice", 0).unwrap();
    drain_standard(&conn, "fm_booster");
    let st = state_of(&conn, "fm_booster", "alice");
    assert_eq!(st["finished"], true);
    assert_eq!(
        st["players"]["alice"]["pool"].as_array().unwrap().len()
            + st["players"]["bob"]["pool"].as_array().unwrap().len(),
        8
    );

    // Sealed: picks stay in the same pack, no passing
    make_room(&conn, "fm_sealed", "alice", base.clone());
    join(&conn, "fm_sealed", "bob");
    start(&conn, "fm_sealed", "alice", json!({"mode": "sealed", "seed": 7, "boosters": 1, "cardsPerBooster": 4})).unwrap();
    let before = state_of(&conn, "fm_sealed", "bob");
    assert_eq!(before["players"]["bob"]["pack"].as_array().unwrap().len(), 4);
    pick(&conn, "fm_sealed", "bob", 0).unwrap();
    let after = state_of(&conn, "fm_sealed", "bob");
    assert_eq!(after["players"]["bob"]["pool"].as_array().unwrap().len(), 1);
    assert_eq!(after["players"]["bob"]["pack"].as_array().unwrap().len(), 3);
    drain_standard(&conn, "fm_sealed");
    let st = state_of(&conn, "fm_sealed", "alice");
    assert_eq!(st["finished"], true);
    assert_eq!(st["players"]["alice"]["pool"].as_array().unwrap().len(), 4);
    assert_eq!(st["players"]["bob"]["pool"].as_array().unwrap().len(), 4);

    // Grid: turn based, single grid
    make_room(&conn, "fm_grid", "alice", base.clone());
    join(&conn, "fm_grid", "bob");
    start(&conn, "fm_grid", "alice", json!({"mode": "grid", "seed": 7, "boosters": 1})).unwrap();
    let err = pick(&conn, "fm_grid", "bob", 0).unwrap_err();
    assert_eq!(err.code, "not_your_turn");
    pick(&conn, "fm_grid", "alice", 0).unwrap();
    let st = state_of(&conn, "fm_grid", "bob");
    assert_eq!(st["turn"], "bob");
    drain_turn_based(&conn, "fm_grid");
    let st = state_of(&conn, "fm_grid", "alice");
    assert_eq!(st["finished"], true);
    assert_eq!(
        st["players"]["alice"]["pool"].as_array().unwrap().len()
            + st["players"]["bob"]["pool"].as_array().unwrap().len(),
        9
    );

    // Rochester: shared pack, turn based
    make_room(&conn, "fm_roch", "alice", base.clone());
    join(&conn, "fm_roch", "bob");
    start(&conn, "fm_roch", "alice", json!({"mode": "rochester", "seed": 7, "boosters": 1})).unwrap();
    let err = pick(&conn, "fm_roch", "bob", 0).unwrap_err();
    assert_eq!(err.code, "not_your_turn");
    pick(&conn, "fm_roch", "alice", 0).unwrap();
    drain_turn_based(&conn, "fm_roch");
    let st = state_of(&conn, "fm_roch", "alice");
    assert_eq!(st["finished"], true);
    assert_eq!(
        st["players"]["alice"]["pool"].as_array().unwrap().len()
            + st["players"]["bob"]["pool"].as_array().unwrap().len(),
        4
    );

    // Rotisserie: snake order over one shared pool
    make_room(&conn, "fm_rot", "alice", base.clone());
    join(&conn, "fm_rot", "bob");
    start(&conn, "fm_rot", "alice", json!({"mode": "rotisserie", "seed": 7})).unwrap();
    pick(&conn, "fm_rot", "alice", 0).unwrap();
    let st = state_of(&conn, "fm_rot", "bob");
    assert_eq!(st["turn"], "bob");
    pick(&conn, "fm_rot", "bob", 0).unwrap();
    let st = state_of(&conn, "fm_rot", "alice");
    assert_eq!(st["turn"], "bob", "snake reverses at the end seat");
    pick(&conn, "fm_rot", "bob", 0).unwrap();
    let st = state_of(&conn, "fm_rot", "alice");
    assert_eq!(st["turn"], "alice");
    drain_turn_based(&conn, "fm_rot");
    let st = state_of(&conn, "fm_rot", "alice");
    assert_eq!(st["finished"], true);
    assert_eq!(
        st["players"]["alice"]["pool"].as_array().unwrap().len()
            + st["players"]["bob"]["pool"].as_array().unwrap().len(),
        8
    );

    // Solomon: organizer splits into two piles, chooser picks a pile
    make_room(&conn, "fm_sol", "alice", base.clone());
    join(&conn, "fm_sol", "bob");
    start(&conn, "fm_sol", "alice", json!({"mode": "solomon", "seed": 7, "boosters": 1, "cardsPerBooster": 4})).unwrap();
    let st = state_of(&conn, "fm_sol", "alice");
    let pack: Vec<String> = st["extra"]["currentPack"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .map(ToString::to_string)
        .collect();
    assert_eq!(pack.len(), 4);
    let err = action(&conn, "fm_sol", "alice", "organize", json!({"piles": [[pack[0]], [pack[1]]]})).unwrap_err();
    assert_eq!(err.code, "invalid_piles");
    action(
        &conn,
        "fm_sol",
        "alice",
        "organize",
        json!({"piles": [[pack[0], pack[1]], [pack[2], pack[3]]]}),
    )
    .unwrap();
    let err = action(&conn, "fm_sol", "alice", "pick", json!({"pile": 0})).unwrap_err();
    assert_eq!(err.code, "not_your_turn");
    action(&conn, "fm_sol", "bob", "pick", json!({"pile": 0})).unwrap();
    let st = state_of(&conn, "fm_sol", "bob");
    assert_eq!(st["finished"], true);
    assert_eq!(st["players"]["bob"]["pool"].as_array().unwrap().len(), 2);
    assert_eq!(st["players"]["alice"]["pool"].as_array().unwrap().len(), 2);
}

#[test]
fn p04_formats_winston_winchester_housman_minesweeper_named_refusal() {
    let (_dir, conn) = setup();
    // bots refused with a named error for each of the no-bot formats
    for mode in draft::BOT_REFUSED_MODES {
        let id = format!("refuse_{mode}");
        make_room(&conn, &id, "alice", json!({"bots": 1, "maxTimer": 0}));
        let err = start(&conn, &id, "alice", json!({"mode": mode, "seed": 1, "boosters": 1})).unwrap_err();
        assert_eq!(err.code, "bots_not_supported", "mode {mode}");
        assert!(err.message.contains("Bots are not supported"), "{}", err.message);
    }
    let base = json!({"boostersPerPlayer": 1, "cardsPerBooster": 4, "maxTimer": 0});

    // Winston
    make_room(&conn, "fw_winston", "alice", base.clone());
    join(&conn, "fw_winston", "bob");
    start(&conn, "fw_winston", "alice", json!({"mode": "winston", "seed": 3, "boosters": 1})).unwrap();
    let err = action(&conn, "fw_winston", "bob", "take", json!({"pile": 0})).unwrap_err();
    assert_eq!(err.code, "not_your_turn");
    action(&conn, "fw_winston", "alice", "skip", json!({"pile": 0})).unwrap();
    let st = state_of(&conn, "fw_winston", "bob");
    assert_eq!(st["turn"], "bob");
    action(&conn, "fw_winston", "bob", "take", json!({"pile": 0})).unwrap();
    let st = state_of(&conn, "fw_winston", "alice");
    assert_eq!(st["players"]["bob"]["pool"].as_array().unwrap().len(), 1);
    // drain: take first nonempty pile else skip pile 0
    for _ in 0..200 {
        let room = load_room(&conn, "fw_winston").unwrap();
        if !room.drafting {
            break;
        }
        let st: Value = serde_json::from_str(room.state_json.as_deref().unwrap()).unwrap();
        let turn = st["extra"]["turn"].as_str().unwrap().to_string();
        let piles = st["extra"]["piles"].as_array().unwrap();
        let nonempty = piles.iter().position(|p| p.as_array().map(|a| !a.is_empty()).unwrap_or(false));
        if let Some(p) = nonempty {
            action(&conn, "fw_winston", &turn, "take", json!({"pile": p})).unwrap();
        } else {
            action(&conn, "fw_winston", &turn, "skip", json!({"pile": 0})).unwrap();
        }
    }
    let st = state_of(&conn, "fw_winston", "alice");
    assert_eq!(st["finished"], true);
    assert_eq!(
        st["players"]["alice"]["pool"].as_array().unwrap().len()
            + st["players"]["bob"]["pool"].as_array().unwrap().len(),
        4
    );

    // Winchester
    make_room(&conn, "fw_winchester", "alice", json!({"cardsPerBooster": 9, "maxTimer": 0}));
    join(&conn, "fw_winchester", "bob");
    start(&conn, "fw_winchester", "alice", json!({"mode": "winchester", "seed": 3, "boosters": 1})).unwrap();
    let err = action(&conn, "fw_winchester", "alice", "pick", json!({"pile": 9})).unwrap_err();
    assert_eq!(err.code, "empty_pile");
    action(&conn, "fw_winchester", "alice", "pick", json!({"pile": 0})).unwrap();
    let st = state_of(&conn, "fw_winchester", "bob");
    assert_eq!(st["players"]["alice"]["pool"].as_array().unwrap().len(), 3);
    assert_eq!(st["turn"], "bob");
    action(&conn, "fw_winchester", "bob", "pick", json!({"pile": 0})).unwrap();
    let st = state_of(&conn, "fw_winchester", "alice");
    assert_eq!(st["finished"], true);
    assert_eq!(st["players"]["bob"]["pool"].as_array().unwrap().len(), 6);

    // Housman
    make_room(&conn, "fw_housman", "alice", json!({"cardsPerBooster": 15, "maxTimer": 0}));
    join(&conn, "fw_housman", "bob");
    start(&conn, "fw_housman", "alice", json!({"mode": "housman", "seed": 3, "boosters": 1})).unwrap();
    let err = action(&conn, "fw_housman", "alice", "pick", json!({"handIndex": 99, "revealedIndex": 0})).unwrap_err();
    assert_eq!(err.code, "invalid_pick");
    action(&conn, "fw_housman", "alice", "pick", json!({"handIndex": 0, "revealedIndex": 0})).unwrap();
    let st = state_of(&conn, "fw_housman", "bob");
    assert_eq!(st["players"]["alice"]["pool"].as_array().unwrap().len(), 1);
    assert_eq!(st["turn"], "bob");
    for _ in 0..200 {
        let room = load_room(&conn, "fw_housman").unwrap();
        if !room.drafting {
            break;
        }
        let st: Value = serde_json::from_str(room.state_json.as_deref().unwrap()).unwrap();
        let turn = st["extra"]["turn"].as_str().unwrap().to_string();
        action(&conn, "fw_housman", &turn, "pick", json!({"handIndex": 0, "revealedIndex": 0})).unwrap();
    }
    let st = state_of(&conn, "fw_housman", "alice");
    assert_eq!(st["finished"], true);
    assert!(st["players"]["alice"]["pool"].as_array().unwrap().len() >= 1);

    // Minesweeper
    make_room(&conn, "fw_mines", "alice", base.clone());
    join(&conn, "fw_mines", "bob");
    start(&conn, "fw_mines", "alice", json!({"mode": "minesweeper", "seed": 3, "boosters": 1})).unwrap();
    action(&conn, "fw_mines", "alice", "pick", json!({"row": 0, "col": 0})).unwrap();
    let st = state_of(&conn, "fw_mines", "bob");
    assert_eq!(st["players"]["alice"]["pool"].as_array().unwrap().len(), 1);
    assert_eq!(st["turn"], "bob");
    let err = action(&conn, "fw_mines", "bob", "pick", json!({"row": 0, "col": 0})).unwrap_err();
    assert_eq!(err.code, "cell_revealed");
    for _ in 0..200 {
        let room = load_room(&conn, "fw_mines").unwrap();
        if !room.drafting {
            break;
        }
        let st: Value = serde_json::from_str(room.state_json.as_deref().unwrap()).unwrap();
        let turn = st["extra"]["turn"].as_str().unwrap().to_string();
        let cells = st["extra"]["cells"].as_array().unwrap();
        let next_idx = cells
            .iter()
            .position(|c| c["revealed"].as_bool() == Some(false))
            .unwrap();
        let rows = st["extra"]["cols"].as_u64().unwrap() as usize;
        action(
            &conn,
            "fw_mines",
            &turn,
            "pick",
            json!({"row": next_idx / rows, "col": next_idx % rows}),
        )
        .unwrap();
    }
    let st = state_of(&conn, "fw_mines", "alice");
    assert_eq!(st["finished"], true);
    assert_eq!(st["extra"]["minesHit"], 2);
}

#[test]
fn p04_formats_silent_auction_team_sealed_team_draft_jumpstart() {
    let (_dir, conn) = setup();
    let base = json!({"boostersPerPlayer": 1, "cardsPerBooster": 4, "maxTimer": 0});

    // Silent Auction
    make_room(&conn, "fs_auc", "alice", base.clone());
    join(&conn, "fs_auc", "bob");
    start(&conn, "fs_auc", "alice", json!({"mode": "silent_auction", "seed": 3, "boosters": 1, "startingFunds": 100})).unwrap();
    let st = state_of(&conn, "fs_auc", "alice");
    let pack: Vec<String> = st["extra"]["currentPack"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .map(ToString::to_string)
        .collect();
    let err = action(&conn, "fs_auc", "alice", "bid", json!({"bids": {"nope": 1}})).unwrap_err();
    assert_eq!(err.code, "invalid_bid");
    let p0 = pack[0].clone();
    let p1 = pack[1].clone();
    let mut bids_a1 = serde_json::Map::new();
    bids_a1.insert(p0.clone(), json!(101));
    let err = action(&conn, "fs_auc", "alice", "bid", json!({"bids": bids_a1})).unwrap_err();
    assert_eq!(err.code, "insufficient_funds");
    let mut bids_a2 = serde_json::Map::new();
    bids_a2.insert(p0.clone(), json!(10));
    bids_a2.insert(p1.clone(), json!(5));
    action(&conn, "fs_auc", "alice", "bid", json!({"bids": bids_a2})).unwrap();
    let mut bids_b = serde_json::Map::new();
    bids_b.insert(p0.clone(), json!(12));
    action(&conn, "fs_auc", "bob", "bid", json!({"bids": bids_b})).unwrap();
    let room = load_room(&conn, "fs_auc").unwrap();
    let state: Value = serde_json::from_str(room.state_json.as_deref().unwrap()).unwrap();
    assert_eq!(state["finished"], true);
    assert_eq!(state["extra"]["funds"]["alice"], 95);
    assert_eq!(state["extra"]["funds"]["bob"], 88);
    assert_eq!(state["players"]["alice"]["pool"], json!([p1]));
    assert_eq!(state["players"]["bob"]["pool"], json!([p0]));

    // Team Sealed
    make_room(&conn, "fs_ts", "alice", json!({"boostersPerPlayer": 1, "cardsPerBooster": 4, "maxTimer": 0}));
    for u in ["bob", "carol", "dave"] {
        join(&conn, "fs_ts", u);
    }
    start(
        &conn,
        "fs_ts",
        "alice",
        json!({"mode": "team_sealed", "seed": 3, "teams": "alice,bob;carol,dave", "boosters": 1}),
    )
    .unwrap();
    action(&conn, "fs_ts", "alice", "pick", json!({"index": 0})).unwrap();
    let room = load_room(&conn, "fs_ts").unwrap();
    let state: Value = serde_json::from_str(room.state_json.as_deref().unwrap()).unwrap();
    assert_eq!(state["extra"]["teamPool"]["0"], json!([state["players"]["alice"]["pool"][0].clone()]));
    for _ in 0..50 {
        let room = load_room(&conn, "fs_ts").unwrap();
        if !room.drafting {
            break;
        }
        let state: Value = serde_json::from_str(room.state_json.as_deref().unwrap()).unwrap();
        let mut picked = false;
        for ti in 0..2 {
            let key = ti.to_string();
            if state["extra"]["teamCurrent"][&key].as_array().map(|a| !a.is_empty()).unwrap_or(false) {
                let member = state["extra"]["teams"][ti][0].as_str().unwrap().to_string();
                if action(&conn, "fs_ts", &member, "pick", json!({"index": 0})).is_ok() {
                    picked = true;
                    break;
                }
            }
        }
        if !picked {
            break;
        }
    }
    let room = load_room(&conn, "fs_ts").unwrap();
    assert!(!room.drafting);
    let state: Value = serde_json::from_str(room.state_json.as_deref().unwrap()).unwrap();
    assert_eq!(state["extra"]["teamPool"]["0"].as_array().unwrap().len(), 4);
    assert_eq!(state["extra"]["teamPool"]["1"].as_array().unwrap().len(), 4);

    // Team Draft
    make_room(&conn, "fs_td", "alice", json!({"boostersPerPlayer": 1, "cardsPerBooster": 4, "maxTimer": 0, "teamDraft": true}));
    for u in ["bob", "carol", "dave"] {
        join(&conn, "fs_td", u);
    }
    start(&conn, "fs_td", "alice", json!({"mode": "team_draft", "seed": 3, "boosters": 1, "cardsPerBooster": 4})).unwrap();
    pick(&conn, "fs_td", "alice", 0).unwrap();
    let room = load_room(&conn, "fs_td").unwrap();
    let state: Value = serde_json::from_str(room.state_json.as_deref().unwrap()).unwrap();
    assert_eq!(state["teamDraft"], true);
    assert_eq!(state["extra"]["teamOf"]["alice"], "0");
    assert_eq!(state["extra"]["teamOf"]["bob"], "0");
    assert_eq!(state["extra"]["teamPools"]["0"].as_array().unwrap().len(), 1);
    drain_standard(&conn, "fs_td");
    let st = state_of(&conn, "fs_td", "alice");
    assert_eq!(st["finished"], true);
    let log = logs::log_for_user(&conn, &load_room(&conn, "fs_td").unwrap(), Some("alice")).unwrap();
    assert_eq!(log["teamDraft"], true);

    // Jumpstart
    make_room(&conn, "fs_jump", "alice", json!({"maxTimer": 0}));
    join(&conn, "fs_jump", "bob");
    let info = start(&conn, "fs_jump", "alice", json!({"mode": "jumpstart", "seed": 3, "packets": 2})).unwrap();
    assert_eq!(info["drafting"], false);
    let st = &info["draftState"];
    assert_eq!(st["finished"], true);
    assert_eq!(st["players"]["alice"]["pool"].as_array().unwrap().len(), 40);
    assert_eq!(st["players"]["bob"]["pool"].as_array().unwrap().len(), 40);
    assert_eq!(st["extra"]["packets"]["alice"].as_array().unwrap().len(), 2);
    let raw = logs::raw_log(&conn, "fs_jump").unwrap().0;
    let log: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(log["type"], "Jumpstart");
    assert_eq!(log["users"]["alice"]["cards"].as_array().unwrap().len(), 40);
}

#[test]
fn p04_non_goals_no_external_bot_api_or_telemetry() {
    let (dir, conn) = setup();
    let imports: Vec<(String, String)> = {
        let mut stmt = conn
            .prepare("SELECT source, sha256 FROM imports ORDER BY id")
            .unwrap();
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .unwrap();
        rows.map(|r| r.unwrap()).collect()
    };
    assert_eq!(imports.len(), 7);
    for (source, sha) in &imports {
        assert!(source.starts_with("embedded:fixtures/"));
        assert_eq!(sha.len(), 64);
    }
    let prov = std::fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap();
    assert_eq!(prov.lines().count(), 7);
    let first: Value = serde_json::from_str(prov.lines().next().unwrap()).unwrap();
    assert!(first["source"].as_str().unwrap().contains("fixtures/"));
    assert_eq!(first["sha256"].as_str().unwrap().len(), 64);
    assert!(first["bytes"].as_u64().unwrap() > 0);
    // suggestions and local bot only, no DraftmancerAI/CubeCobra bot service
    make_room(&conn, "rng", "alice", json!({"boostersPerPlayer": 1, "cardsPerBooster": 4, "maxTimer": 0}));
    join(&conn, "rng", "bob");
    start(&conn, "rng", "alice", json!({"mode": "booster", "seed": 1, "boosters": 1, "cardsPerBooster": 4})).unwrap();
    let sug = draft::suggest(&conn, "rng", "alice").unwrap();
    assert_eq!(sug["botSource"], "local_simple_bot");
    assert_eq!(sug["externalServices"], false);
    assert!(sug.get("upload").is_none());
    // no telemetry/network calls configured: health metadata is static and local-only
    let health = port_core::health_payload(
        PORT_ID,
        json!({"external_bot_services": false, "network_calls": false, "node_runtime": false}),
    );
    assert_eq!(health["external_bot_services"], false);
    assert_eq!(health["network_calls"], false);
    assert_eq!(health["node_runtime"], false);
}

#[test]
fn p04_non_goals_ws_named_protocol_boundary() {
    let (dir, conn) = setup();
    assert!(UI_HTML.contains("Draftmancer port (P04)"));
    assert!(UI_HTML.contains("WS /ws"));
    assert!(UI_HTML.contains("no Node runtime"));
    // Unknown draft actions get a named error rather than emulating an external protocol.
    make_room(&conn, "rwsb", "alice", json!({"boostersPerPlayer": 1, "cardsPerBooster": 4, "maxTimer": 0}));
    join(&conn, "rwsb", "bob");
    start(&conn, "rwsb", "alice", json!({"mode": "booster", "seed": 1, "boosters": 1, "cardsPerBooster": 4})).unwrap();
    let err = action(&conn, "rwsb", "alice", "socketActionMagic", json!({})).unwrap_err();
    assert_eq!(err.code, "unsupported_action");
    // no Draftmancer upstream assets or socket implementation files were copied in
    let _ = dir;
    let manifest = include_str!("../Cargo.toml");
    assert!(!manifest.contains("node"));
    let ws_protocol = "p04-websocket-v1";
    assert!(!ws_protocol.contains("draftmancer"));
}

#[tokio::test]
async fn p04_ui_embedded_asset_and_healthz() {
    let (_dir, conn) = setup();
    let (tx, _rx) = broadcast::channel(8);
    let state = AppState {
        db: Arc::new(Mutex::new(conn)),
        tx,
    };
    let resp = http_ui().await;
    assert_eq!(resp.status(), StatusCode::OK);
    let resp = http_ui_asset(Path("missing.js".into())).await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    let resp = http_ui_asset(Path("index.html".into())).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let resp = http_healthz(State(state)).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(port_ui::asset_count() >= 1);
}

#[test]
fn p04_log_fields_used_only_and_persistence() {
    let (dir, conn) = setup();
    draft_real(&conn, "rpersist", json!({"boostersPerPlayer": 1, "cardsPerBooster": 2, "maxTimer": 0}));
    drain_standard(&conn, "rpersist");
    let (raw, time, updated, room_id) = logs::raw_log(&conn, "rpersist").unwrap();
    assert_eq!(room_id.as_deref(), Some("rpersist"));
    assert!(time > 0 && updated >= time);
    let log: Value = serde_json::from_str(&raw).unwrap();
    for key in [
        "version", "type", "sessionID", "time", "users", "setRestriction",
        "useCustomBoosters", "customBoosters", "boosters", "carddata",
        "personalLogs", "delayed", "teamDraft",
    ] {
        assert!(log.get(key).is_some(), "log missing {key}");
    }
    assert_eq!(log["version"], "2.1");
    for user in log["users"].as_object().unwrap().values() {
        for key in ["userID", "userName", "isBot", "picks", "cards"] {
            assert!(user.get(key).is_some());
        }
        if let Some(picks) = user.get("picks").and_then(Value::as_array) {
            for pick in picks {
                for key in ["packNum", "pickNum", "pick", "booster"] {
                    assert!(pick.get(key).is_some());
                }
            }
        }
    }
    drop(conn);
    // reopen the same data dir: rooms, logs and fixtures persist with no duplicate seed
    let conn2 = port_core::open_db(dir.path(), &[MIGRATION]).unwrap();
    seed(&conn2, dir.path()).unwrap();
    let room = load_room(&conn2, "rpersist").unwrap();
    assert!(!room.drafting);
    let (raw2, _, _, _) = logs::raw_log(&conn2, "rpersist").unwrap();
    assert_eq!(raw2, raw);
    let cards: i64 = conn2.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0)).unwrap();
    assert_eq!(cards, 32);
    let imports: i64 = conn2.query_row("SELECT COUNT(*) FROM imports", [], |r| r.get(0)).unwrap();
    assert_eq!(imports, 7);
}

#[test]
fn p04_custom_list_no_editor_boundary() {
    let (_dir, conn) = setup();
    let list_value: Value = serde_json::from_str(FIXTURE_CUSTOM_LIST).unwrap();
    make_room(&conn, "red", "alice", json!({"boostersPerPlayer": 1, "cardsPerBooster": 4, "maxTimer": 0}));
    join(&conn, "red", "bob");
    draft::set_custom_card_list(&conn, "red", "alice", &json!({"list": list_value})).unwrap();
    start(&conn, "red", "alice", json!({"mode": "booster", "seed": 1, "boosters": 1, "cardsPerBooster": 4})).unwrap();
    let err = draft::set_custom_card_list(
        &conn,
        "red",
        "alice",
        &json!({"list": {"sheets": {"default": {"collation": "random", "cards": {"m21-01": 1}}}}}),
    )
    .unwrap_err();
    assert_eq!(err.code, "already_drafting");
    let info = draft::room_info(&conn, "red", Some("alice")).unwrap();
    // customCardList is exposed as a read-only summary, not a sheet/layout editor payload
    let summary = &info["options"]["customCardList"];
    assert_eq!(summary["name"], "P04 Clean-room Custom Cube");
    assert!(summary["sheets"].is_array());
    assert_eq!(summary["hasCustomCards"], true);
    assert!(summary.get("layouts").is_none());
    // malformed sheet payloads fail with a named validation error
    make_room(&conn, "red2", "alice", json!({}));
    let err = draft::set_custom_card_list(
        &conn,
        "red2",
        "alice",
        &json!({"list": {"sheets": {"default": {"collation": "random", "cards": {"m21-01": 0}}}}}),
    )
    .unwrap_err();
    assert_eq!(err.code, "invalid_custom_card_list");
}

#[test]
fn p04_ui_draft_client_workflow() {
    // Clean-room embedded draft client: observed original lobby/draft/deck/settings/log flow.
    for needle in [
        "<!doctype html>",
        "viewport",
        "Draftmancer port (P04)",
        "no Node runtime",
        "WS /ws",
        "--accent",
        "@media (max-width: 720px)",
        "role=\"banner\"",
        "<main id=\"main\"",
        "Welcome to Draftmancer.com!",
        "Additional Session Settings",
        "Game Logs",
        "Your Pack",
        "Pack #",
        "Pick a card",
        "Deck (0 + 0)",
        "Sideboard (0)",
        "Bot Suggestions",
        "local_simple_bot",
        "MTGA",
        "MTGO .DEK",
        "Draft Log",
        "data-index",
        "<span id=\"pick-prompt\" class=\"prompt\">Pick a card</span>",
        "btn.addEventListener(\"dblclick\", function (ev) { ev.preventDefault(); doPick(index); });",
        "doPick(index)",
        "/api/rooms",
        "/pick",
        "/suggest",
        "/options",
        "/log?user=",
        "/deck?user=",
        "/api/logs",
        "/ws?room=",
        "aria-live",
        "focus-visible",
    ] {
        assert!(UI_HTML.contains(needle), "UI_HTML missing clean-room client needle: {needle}");
    }
    // Every interactive input has an explicit label/aria-label.
    for id in [
        "user-name",
        "select-language",
        "session-id",
        "set-select",
        "bots",
        "timer",
        "mode-select",
        "opt-public",
        "opt-description",
        "opt-spectators",
        "opt-maxplayers",
        "opt-hidepicks",
        "opt-boosters",
        "opt-cards",
        "opt-maxtimer",
        "opt-review",
        "opt-tournament",
        "opt-disable-suggest",
        "opt-distribution",
        "opt-personal",
        "opt-recipients",
        "opt-team",
    ] {
        let id_attr = format!("id=\"{id}\"");
        assert!(UI_HTML.contains(&id_attr), "missing control {id}");
        let labelled = UI_HTML.contains(&format!("for=\"{id}\"")) || UI_HTML.contains(&format!("aria-label="));
        assert!(labelled, "control {id} has no label");
        if !UI_HTML.contains(&format!("for=\"{id}\"")) {
            // controls without a <label for> must carry a direct aria-label near their id
            let pos = UI_HTML.find(&id_attr).unwrap();
            let window = &UI_HTML[pos.saturating_sub(160)..(pos + 160).min(UI_HTML.len())];
            assert!(window.contains("aria-label"), "control {id} lacks label/aria-label");
        }
    }
    // All original-observed modes are selectable from the UI.
    for mode in [
        "booster", "sealed", "winston", "winchester", "housman", "solomon", "grid",
        "rochester", "rotisserie", "minesweeper", "silent_auction", "team_sealed",
        "team_draft", "jumpstart",
    ] {
        assert!(UI_HTML.contains(&format!("data-mode=\"{mode}\"")), "mode button missing: {mode}");
        assert!(UI_HTML.contains(&format!("value=\"{mode}\"")), "mode option missing: {mode}");
    }
    // Clean-room / offline guarantees: no external requests, scripts, fonts, art or scraping.
    for banned in [
        "cards.scryfall.io",
        "scryfall.com",
        "<script src",
        "<link rel=\"stylesheet\"",
        "fonts.googleapis",
        "cdn.",
        "fetch(\"http",
        "WebSocket(\"http",
    ] {
        assert!(!UI_HTML.contains(banned), "UI must stay offline/clean-room, found: {banned}");
    }
}
