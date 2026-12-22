//! Draftmancer log v2.1 import/export, CSV/cube/stats, MTGO conversion and deck exports.

use crate::core::*;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};

fn collect_card_ids(value: &Value, map: &HashMap<String, Card>, out: &mut HashSet<String>) {
    match value {
        Value::String(s) => {
            if map.contains_key(s) {
                out.insert(s.clone());
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_card_ids(v, map, out);
            }
        }
        Value::Object(obj) => {
            for v in obj.values() {
                collect_card_ids(v, map, out);
            }
        }
        _ => {}
    }
}

pub fn build_room_log(conn: &Connection, room: &Room, state: &Value) -> ApiResult<Value> {
    let card_map = card_lookup(
        conn,
        if room.use_custom_card_list {
            room.custom_card_list.as_ref()
        } else {
            None
        },
    )?;
    let mut ids = HashSet::new();
    collect_card_ids(state, &card_map, &mut ids);
    let mut carddata = Map::new();
    for id in &ids {
        if let Some(card) = card_map.get(id) {
            carddata.insert(id.clone(), card.to_json());
        }
    }
    let members = members(conn, &room.id)?;
    let decklists: HashMap<String, Value> = members
        .into_iter()
        .filter_map(|m| {
            m.decklist
                .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
                .map(|v| (m.user_id, v))
        })
        .collect();
    let seats: Vec<String> = state
        .get("seats")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(ToString::to_string).collect())
        .unwrap_or_default();
    let mut users = Map::new();
    for uid in &seats {
        let p = &state["players"][uid];
        let picks: Vec<Value> = p
            .get("picks")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .map(|pick| {
                        let mut obj = pick.as_object().cloned().unwrap_or_default();
                        obj.remove("auto");
                        Value::Object(obj)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let cards = p.get("pool").cloned().unwrap_or(json!([]));
        let mut user_obj = json!({
            "userID": p.get("user_id").cloned().unwrap_or(json!(uid)),
            "userName": p.get("user_name").cloned().unwrap_or(json!(uid)),
            "isBot": p.get("is_bot").cloned().unwrap_or(json!(false)),
            "picks": picks,
            "cards": cards,
        });
        if let Some(decklist) = decklists.get(uid) {
            user_obj["decklist"] = decklist.clone();
        }
        if p.get("replaced").and_then(Value::as_bool).unwrap_or(false) {
            user_obj["isReplaced"] = json!(true);
        }
        users.insert(uid.clone(), user_obj);
    }
    let time = room.draft_time.unwrap_or_else(now_ms);
    let mut log = json!({
        "version": "2.1",
        "type": state.get("type").cloned().unwrap_or(json!("Draft")),
        "sessionID": room.id,
        "time": time,
        "lastUpdated": now_ms(),
        "users": Value::Object(users),
        "setRestriction": room.set_restriction,
        "useCustomBoosters": room.custom_boosters.iter().any(|s| !s.is_empty()),
        "customBoosters": if room.custom_boosters.iter().any(|s| !s.is_empty()) { json!(room.custom_boosters) } else { json!([]) },
        "boosters": state.get("initial_boosters").cloned().unwrap_or(json!([])),
        "carddata": Value::Object(carddata),
        "personalLogs": room.personal_logs,
        "delayed": false,
        "teamDraft": room.team_draft,
    });
    if state.get("mode").and_then(Value::as_str) == Some("team_draft") {
        log["teamDraft"] = json!(true);
    }
    if let Some(extra) = state.get("extra") {
        if let Some(packets) = extra.get("packets") {
            log["packets"] = packets.clone();
        }
    }
    Ok(log)
}

pub fn sync_room_log(conn: &Connection, room: &Room, state: &Value) -> ApiResult<Value> {
    let log = build_room_log(conn, room, state)?;
    let existing_time: Option<i64> = conn
        .query_row(
            "SELECT time FROM draft_logs WHERE session_id=?1",
            [&room.id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    let time = existing_time.unwrap_or_else(|| room.draft_time.unwrap_or_else(now_ms));
    let last_updated = now_ms();
    conn.execute(
        "INSERT INTO draft_logs(session_id,room_id,data,time,last_updated,imported_from)
         VALUES (?1,?2,?3,?4,?5,NULL)
         ON CONFLICT(session_id) DO UPDATE SET
           room_id=excluded.room_id, data=excluded.data, last_updated=excluded.last_updated",
        params![room.id, room.id, log.to_string(), time, last_updated],
    )
    .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    Ok(log)
}

pub fn finalize_room_log(conn: &Connection, room: &Room) -> ApiResult<()> {
    conn.execute(
        "UPDATE draft_logs SET last_updated=?2 WHERE session_id=?1",
        params![room.id, now_ms()],
    )
    .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    Ok(())
}

pub fn raw_log(conn: &Connection, session_id: &str) -> ApiResult<(String, i64, i64, Option<String>)> {
    conn.query_row(
        "SELECT data,time,last_updated,room_id FROM draft_logs WHERE session_id=?1",
        [session_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )
    .optional()
    .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?
    .ok_or_else(|| ApiError::not_found(format!("Draft log '{session_id}' not found.")))
}

fn strip_log(log: &Value, viewer: Option<&str>, personal: bool) -> Value {
    let mut stripped = log.clone();
    let carddata = log.get("carddata").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut own_card_ids: HashSet<String> = HashSet::new();
    if let Some(users) = stripped.get_mut("users").and_then(Value::as_object_mut) {
        for (uid, user) in users.iter_mut() {
            let keep = personal && viewer == Some(uid.as_str());
            if keep {
                if let Some(cards) = user.get("cards").and_then(Value::as_array) {
                    for cid in cards {
                        if let Some(s) = cid.as_str() {
                            own_card_ids.insert(s.to_string());
                        }
                    }
                }
                if let Some(picks) = user.get("picks").and_then(Value::as_array) {
                    for pick in picks {
                        if let Some(booster) = pick.get("booster").and_then(Value::as_array) {
                            for cid in booster {
                                if let Some(s) = cid.as_str() {
                                    own_card_ids.insert(s.to_string());
                                }
                            }
                        }
                    }
                }
            } else {
                user["cards"] = json!([]);
                user["picks"] = json!([]);
                if let Some(obj) = user.as_object_mut() {
                    obj.remove("decklist");
                }
            }
        }
    }
    if personal && viewer.is_some() {
        let mut data = Map::new();
        for id in own_card_ids {
            if let Some(card) = carddata.get(&id) {
                data.insert(id, card.clone());
            }
        }
        stripped["carddata"] = Value::Object(data);
    } else {
        stripped["carddata"] = json!({});
    }
    stripped["boosters"] = json!([]);
    stripped
}

fn viewer_allowed_personal(conn: &Connection, room: &Room, viewer: Option<&str>) -> bool {
    match viewer {
        None => false,
        Some(uid) => {
            if uid == room.owner {
                return true;
            }
            member(conn, &room.id, uid)
                .ok()
                .flatten()
                .map(|m| m.role == "player")
                .unwrap_or(false)
        }
    }
}

pub fn log_for_user(conn: &Connection, room: &Room, viewer: Option<&str>) -> ApiResult<Value> {
    let (raw, _time, _updated, _room_id) = raw_log(conn, &room.id)?;
    let log: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
    if room.drafting && viewer != Some(room.owner.as_str()) {
        let personal = room.personal_logs && viewer_allowed_personal(conn, room, viewer);
        return Ok(strip_log(&log, viewer, personal));
    }
    let full_allowed = match room.draft_log_recipients.as_str() {
        "everyone" => true,
        "owner" | "delayed" => viewer == Some(room.owner.as_str()),
        "none" => false,
        _ => true,
    };
    if full_allowed {
        return Ok(log);
    }
    let personal = room.personal_logs && viewer_allowed_personal(conn, room, viewer);
    Ok(strip_log(&log, viewer, personal))
}

pub fn retrieve_updated_logs(conn: &Connection, room_id: &str, input: &Value) -> ApiResult<Value> {
    let room = load_room(conn, room_id)?;
    let user = input
        .get("user")
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::bad_request("bad_request", "'user' is required."))?;
    let log_session = input
        .get("logSessionID")
        .or_else(|| input.get("log_session_id"))
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::bad_request("bad_request", "'logSessionID' is required."))?;
    let timestamp = input
        .get("timestamp")
        .and_then(Value::as_i64)
        .ok_or_else(|| ApiError::bad_request("bad_request", "'timestamp' is required."))?;
    let last_update = input
        .get("lastUpdate")
        .or_else(|| input.get("last_update"))
        .and_then(Value::as_i64);
    let (raw, stored_time, stored_updated, stored_room) = raw_log(conn, log_session)?;
    if stored_room.as_deref() != Some(room_id) {
        return Err(ApiError::not_found("Draft log not found for this session."));
    }
    if timestamp != stored_time {
        return Err(ApiError::new(
            404,
            "no_updated_log",
            "Draft log doesn't match the supplied timestamp.",
        ));
    }
    if let Some(last) = last_update {
        if last >= stored_updated {
            return Err(ApiError::new(
                404,
                "no_updated_log",
                "No updated draft log available.",
            ));
        }
    }
    let _ = raw;
    let log = log_for_user(conn, &room, Some(user))?;
    Ok(json!({
        "room": room_id,
        "logSessionID": log_session,
        "timestamp": timestamp,
        "lastUpdated": stored_updated,
        "draftLog": log,
    }))
}

fn validate_log(value: &Value) -> ApiResult<()> {
    let obj = value
        .as_object()
        .ok_or_else(|| ApiError::bad_request("invalid_log", "Log must be a JSON object."))?;
    let version = obj.get("version").and_then(Value::as_str).unwrap_or("");
    if !version.starts_with("2.1") {
        return Err(ApiError::bad_request(
            "linked_log",
            "Only Draftmancer log v2.1 can be imported.",
        ));
    }
    if obj.get("type").and_then(Value::as_str).is_none() {
        return Err(ApiError::bad_request("invalid_log", "Log is missing 'type'."));
    }
    if obj.get("sessionID").and_then(Value::as_str).is_none() {
        return Err(ApiError::bad_request("invalid_log", "Log is missing 'sessionID'."));
    }
    if obj.get("time").and_then(Value::as_i64).is_none() {
        return Err(ApiError::bad_request("invalid_log", "Log is missing numeric 'time'."));
    }
    let users = obj
        .get("users")
        .and_then(Value::as_object)
        .ok_or_else(|| ApiError::bad_request("invalid_log", "Log is missing 'users'."))?;
    if users.is_empty() {
        return Err(ApiError::bad_request("invalid_log", "Log has no users."));
    }
    for (uid, user) in users {
        if user.get("userID").and_then(Value::as_str).is_none()
            || user.get("userName").and_then(Value::as_str).is_none()
        {
            return Err(ApiError::bad_request(
                "invalid_log",
                format!("User '{uid}' is missing userID or userName."),
            ));
        }
        if let Some(picks) = user.get("picks").and_then(Value::as_array) {
            for pick in picks {
                if pick.get("packNum").and_then(Value::as_i64).is_none()
                    || pick.get("pickNum").and_then(Value::as_i64).is_none()
                    || pick.get("pick").and_then(Value::as_array).is_none()
                    || pick.get("booster").and_then(Value::as_array).is_none()
                {
                    return Err(ApiError::bad_request(
                        "invalid_log",
                        format!("User '{uid}' has a malformed pick."),
                    ));
                }
            }
        }
    }
    if let Some(restriction) = obj.get("setRestriction") {
        if !restriction.is_array() {
            return Err(ApiError::bad_request(
                "invalid_log",
                "setRestriction must be an array.",
            ));
        }
    }
    if let Some(carddata) = obj.get("carddata") {
        if !carddata.is_object() {
            return Err(ApiError::bad_request("invalid_log", "carddata must be an object."));
        }
    }
    Ok(())
}

pub fn import_log_raw(conn: &Connection, raw: &str, source: &str) -> ApiResult<Value> {
    let trimmed = raw.trim_end();
    let value: Value = serde_json::from_str(trimmed)
        .map_err(|e| ApiError::bad_request("invalid_json", format!("Invalid JSON: {e}")))?;
    validate_log(&value)?;
    let session_id = value["sessionID"].as_str().unwrap_or("").to_string();
    let time = value["time"].as_i64().unwrap_or(0);
    let last_updated = value
        .get("lastUpdated")
        .and_then(Value::as_i64)
        .unwrap_or(time);
    conn.execute(
        "INSERT INTO draft_logs(session_id,room_id,data,time,last_updated,imported_from)
         VALUES (?1,NULL,?2,?3,?4,?5)
         ON CONFLICT(session_id) DO UPDATE SET
           data=excluded.data, time=excluded.time, last_updated=excluded.last_updated, imported_from=excluded.imported_from",
        params![session_id, trimmed, time, last_updated, source],
    )
    .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    let mut out = value;
    out["imported"] = json!({"sessionID": session_id, "bytes": trimmed.len(), "source": source});
    Ok(out)
}

pub fn import_log_value(conn: &Connection, value: &Value, source: &str) -> ApiResult<Value> {
    validate_log(value)?;
    import_log_raw(conn, &value.to_string(), source)
}

pub fn export_all_logs(conn: &Connection) -> ApiResult<Value> {
    let mut stmt = conn
        .prepare("SELECT data FROM draft_logs ORDER BY session_id")
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    let mut logs = Vec::new();
    for row in rows {
        let raw = row.map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
        if let Ok(value) = serde_json::from_str::<Value>(&raw) {
            logs.push(value);
        }
    }
    Ok(json!({"object": "list", "count": logs.len(), "logs": logs}))
}

fn csv_escape(field: &str) -> String {
    if field.contains(',') || field.contains('"') || field.contains('\n') || field.contains('\r') {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

fn oracle_map(log: &Value) -> HashMap<String, String> {
    let mut map = HashMap::new();
    if let Some(carddata) = log.get("carddata").and_then(Value::as_object) {
        for (id, card) in carddata {
            let oracle = card
                .get("oracle_id")
                .and_then(Value::as_str)
                .unwrap_or(id)
                .to_string();
            map.insert(id.clone(), oracle);
        }
    }
    map
}

fn log_to_csv(log: &Value) -> String {
    let carddata = log.get("carddata").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut out = String::from("user_id,user_name,is_bot,replaced,pack_num,pick_num,card_id,card_name,auto\n");
    if let Some(users) = log.get("users").and_then(Value::as_object) {
        for user in users.values() {
            let uid = user.get("userID").and_then(Value::as_str).unwrap_or("");
            let uname = user.get("userName").and_then(Value::as_str).unwrap_or("");
            let is_bot = user.get("isBot").and_then(Value::as_bool).unwrap_or(false);
            let replaced = user.get("isReplaced").and_then(Value::as_bool).unwrap_or(false);
            if let Some(picks) = user.get("picks").and_then(Value::as_array) {
                for pick in picks {
                    let pack_num = pick.get("packNum").and_then(Value::as_i64).unwrap_or(0);
                    let pick_num = pick.get("pickNum").and_then(Value::as_i64).unwrap_or(0);
                    let chosen: Vec<&str> = pick
                        .get("pick")
                        .and_then(Value::as_array)
                        .map(|a| a.iter().filter_map(Value::as_str).collect())
                        .unwrap_or_default();
                    let booster: Vec<&str> = pick
                        .get("booster")
                        .and_then(Value::as_array)
                        .map(|a| a.iter().filter_map(Value::as_str).collect())
                        .unwrap_or_default();
                    let auto = pick.get("auto").and_then(Value::as_bool).unwrap_or(false);
                    if chosen.is_empty() {
                        let cid = booster.first().copied().unwrap_or("");
                        let name = carddata
                            .get(cid)
                            .and_then(|c| c.get("name"))
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        out.push_str(&format!(
                            "{},{},{},{},{},{},{},{},{}\n",
                            csv_escape(uid),
                            csv_escape(uname),
                            is_bot,
                            replaced,
                            pack_num,
                            pick_num,
                            csv_escape(cid),
                            csv_escape(name),
                            auto
                        ));
                    } else {
                        for idx in chosen {
                            let cid = idx
                                .parse::<usize>()
                                .ok()
                                .and_then(|i| booster.get(i).copied())
                                .unwrap_or("");
                            let name = carddata
                                .get(cid)
                                .and_then(|c| c.get("name"))
                                .and_then(Value::as_str)
                                .unwrap_or("");
                            out.push_str(&format!(
                                "{},{},{},{},{},{},{},{},{}\n",
                                csv_escape(uid),
                                csv_escape(uname),
                                is_bot,
                                replaced,
                                pack_num,
                                pick_num,
                                csv_escape(cid),
                                csv_escape(name),
                                auto
                            ));
                        }
                    }
                }
            }
        }
    }
    out
}

fn log_to_cube(log: &Value) -> Value {
    let omap = oracle_map(log);
    let mut players = Vec::new();
    if let Some(users) = log.get("users").and_then(Value::as_object) {
        for user in users.values() {
            let picks: Vec<Value> = user
                .get("picks")
                .and_then(Value::as_array)
                .map(|picks| {
                    picks
                        .iter()
                        .map(|pick| {
                            let booster: Vec<String> = pick
                                .get("booster")
                                .and_then(Value::as_array)
                                .map(|a| {
                                    a.iter()
                                        .filter_map(Value::as_str)
                                        .map(|id| omap.get(id).cloned().unwrap_or_else(|| id.to_string()))
                                        .collect()
                                })
                                .unwrap_or_default();
                            json!({
                                "booster": booster,
                                "picks": pick.get("pick").cloned().unwrap_or(json!([])),
                                "burn": pick.get("burn").cloned().unwrap_or(json!([])),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            let cards: Vec<String> = user
                .get("cards")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(|id| omap.get(id).cloned().unwrap_or_else(|| id.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            players.push(json!({
                "userID": user.get("userID").cloned().unwrap_or(Value::Null),
                "userName": user.get("userName").cloned().unwrap_or(Value::Null),
                "isBot": user.get("isBot").and_then(Value::as_bool).unwrap_or(false),
                "picks": picks,
                "decklist": {"main": cards, "side": []},
            }));
        }
    }
    json!({
        "type": "cube",
        "sessionID": log.get("sessionID").cloned().unwrap_or(Value::Null),
        "players": players,
    })
}

pub fn log_export(
    conn: &Connection,
    room_id: &str,
    user: Option<&str>,
    format: &str,
) -> ApiResult<(String, String)> {
    let room = load_room(conn, room_id)?;
    let fmt = format.to_lowercase();
    match fmt.as_str() {
        "draftmancer" | "json" => {
            let log = log_for_user(conn, &room, user)?;
            Ok((serde_json::to_string_pretty(&log).unwrap_or_default(), "application/json".into()))
        }
        "csv" => {
            let (raw, _, _, _) = raw_log(conn, &room.id)?;
            let log: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
            Ok((log_to_csv(&log), "text/csv".into()))
        }
        "cube" => {
            let (raw, _, _, _) = raw_log(conn, &room.id)?;
            let log: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
            Ok((serde_json::to_string_pretty(&log_to_cube(&log)).unwrap_or_default(), "application/json".into()))
        }
        _ => Err(ApiError::bad_request(
            "invalid_format",
            "Invalid format. Use draftmancer, json, csv or cube.",
        )),
    }
}

pub fn stats(conn: &Connection, room_id: &str) -> ApiResult<Value> {
    let room = load_room(conn, room_id)?;
    let (raw, time, updated, _) = raw_log(conn, &room.id)?;
    let log: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
    let carddata = log.get("carddata").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut users_out = Map::new();
    let mut card_counts: Map<String, Value> = Map::new();
    let mut color_counts: Map<String, Value> = Map::new();
    let mut total_picks = 0i64;
    if let Some(users) = log.get("users").and_then(Value::as_object) {
        for (uid, user) in users {
            let picks_count = user.get("picks").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0);
            let cards = user
                .get("cards")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let mut colors = Map::new();
            for cid in &cards {
                let id = cid.as_str().unwrap_or("");
                if let Some(card) = carddata.get(id) {
                    if let Some(arr) = card.get("colors").and_then(Value::as_array) {
                        for c in arr {
                            if let Some(color) = c.as_str() {
                                let cur = colors.get(color).and_then(Value::as_i64).unwrap_or(0);
                                colors.insert(color.to_string(), json!(cur + 1));
                                let cur = color_counts.get(color).and_then(Value::as_i64).unwrap_or(0);
                                color_counts.insert(color.to_string(), json!(cur + 1));
                            }
                        }
                    }
                }
                let cur = card_counts.get(id).and_then(Value::as_i64).unwrap_or(0);
                card_counts.insert(id.to_string(), json!(cur + 1));
            }
            total_picks += picks_count as i64;
            users_out.insert(
                uid.clone(),
                json!({
                    "userID": uid,
                    "userName": user.get("userName").cloned().unwrap_or(Value::Null),
                    "isBot": user.get("isBot").and_then(Value::as_bool).unwrap_or(false),
                    "picks": picks_count,
                    "cards": cards.len(),
                    "colorCounts": colors,
                }),
            );
        }
    }
    Ok(json!({
        "room": room_id,
        "type": log.get("type").cloned().unwrap_or(Value::Null),
        "time": time,
        "lastUpdated": updated,
        "complete": !room.drafting,
        "totalPicks": total_picks,
        "userCount": users_out.len(),
        "users": users_out,
        "cardCounts": card_counts,
        "colorCounts": color_counts,
    }))
}

// ---------------------------------------------------------------------------
// Deck export (MTGA / MTGO)
// ---------------------------------------------------------------------------

fn fix_mtga_set(set_code: &str) -> String {
    match set_code.to_uppercase().as_str() {
        "DOM" => "DAR".into(),
        other => other.into(),
    }
}

fn group_in_order(ids: &[String], card_map: &HashMap<String, Card>) -> Vec<(String, usize)> {
    let mut order: Vec<String> = Vec::new();
    let mut counts: HashMap<String, usize> = HashMap::new();
    for id in ids {
        if !counts.contains_key(id) {
            order.push(id.clone());
        }
        *counts.entry(id.clone()).or_insert(0) += 1;
    }
    let _ = card_map;
    order
        .into_iter()
        .map(|id| {
            let count = counts.get(&id).copied().unwrap_or(1);
            (id, count)
        })
        .collect()
}

fn lands_map(decklist: &Value) -> HashMap<String, i64> {
    let mut out = HashMap::new();
    if let Some(lands) = decklist.get("lands").and_then(Value::as_object) {
        for (color, count) in lands {
            if let Some(n) = count.as_i64() {
                if n > 0 {
                    out.insert(color.clone(), n);
                }
            }
        }
    }
    out
}

pub fn deck_export(
    conn: &Connection,
    room_id: &str,
    input: &Value,
) -> ApiResult<(String, String)> {
    let room = load_room(conn, room_id)?;
    let user = input
        .get("user")
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::bad_request("bad_request", "'user' is required."))?;
    let format = input
        .get("format")
        .and_then(Value::as_str)
        .unwrap_or("mtga")
        .to_lowercase();
    let m = require_member(conn, room_id, user)?;
    let card_map = card_lookup(
        conn,
        if room.use_custom_card_list {
            room.custom_card_list.as_ref()
        } else {
            None
        },
    )?;
    let decklist: Value = match m.decklist.as_ref().and_then(|raw| serde_json::from_str::<Value>(raw).ok()) {
        Some(deck) => deck,
        None => {
            let state: Value = room
                .state_json
                .as_ref()
                .and_then(|raw| serde_json::from_str(raw).ok())
                .unwrap_or(Value::Null);
            let pool = state["players"][user]["pool"].clone();
            json!({"main": if pool.is_null() { json!([]) } else { pool }, "side": [], "lands": {"W":0,"U":0,"B":0,"R":0,"G":0}})
        }
    };
    let main_ids: Vec<String> = decklist
        .get("main")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(ToString::to_string).collect())
        .unwrap_or_default();
    let side_ids: Vec<String> = decklist
        .get("side")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(ToString::to_string).collect())
        .unwrap_or_default();
    let lands = lands_map(&decklist);
    let sideboard_basics = input
        .get("sideboardBasics")
        .and_then(Value::as_u64)
        .unwrap_or(0);

    match format.as_str() {
        "mtga" => {
            let mut out = String::new();
            for (id, count) in group_in_order(&main_ids, &card_map) {
                let card = card_map.get(&id).ok_or_else(|| {
                    ApiError::bad_request("unknown_card", format!("Unknown card id '{id}'."))
                })?;
                out.push_str(&format!(
                    "{} {} ({}) {}\n",
                    count,
                    card.name,
                    fix_mtga_set(&card.set),
                    card.collector_number
                ));
            }
            for (color, basic, _) in BASIC_LAND_NAMES {
                if let Some(count) = lands.get(color) {
                    if *count > 0 {
                        out.push_str(&format!("{} {}\n", count, basic));
                    }
                }
            }
            if !side_ids.is_empty() {
                out.push_str("\nSideboard\n");
                let mut lessons: Vec<String> = Vec::new();
                let mut rest: Vec<String> = Vec::new();
                for id in &side_ids {
                    let is_lesson = card_map
                        .get(id)
                        .map(|c| {
                            let tl = format!("{} {}", c.type_line, c.subtypes.join(" "));
                            tl.contains("Lesson")
                        })
                        .unwrap_or(false);
                    if is_lesson {
                        lessons.push(id.clone());
                    } else {
                        rest.push(id.clone());
                    }
                }
                let ordered_side: Vec<String> = lessons.into_iter().chain(rest).collect();
                for (id, count) in group_in_order(&ordered_side, &card_map) {
                    let card = card_map.get(&id).ok_or_else(|| {
                        ApiError::bad_request("unknown_card", format!("Unknown card id '{id}'."))
                    })?;
                    out.push_str(&format!(
                        "{} {} ({}) {}\n",
                        count,
                        card.name,
                        fix_mtga_set(&card.set),
                        card.collector_number
                    ));
                }
                if sideboard_basics > 0 {
                    for (color, basic, _) in BASIC_LAND_NAMES {
                        if lands.get(color).copied().unwrap_or(0) > 0 {
                            out.push_str(&format!("{} {}\n", sideboard_basics, basic));
                        }
                    }
                }
            }
            Ok((out, "text/plain".into()))
        }
        "mtgo" => {
            let escape_xml = |s: &str| -> String {
                s.replace('&', "and")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;")
                    .replace('"', "&quot;")
            };
            let mut out = String::from(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Deck xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\n  <NetDeckID>0</NetDeckID>\n  <PrebuiltDeckID>0</PrebuiltDeckID>\n  <Cards>\n",
            );
            let grouped_main = group_in_order(&main_ids, &card_map);
            for (id, count) in &grouped_main {
                let card = card_map.get(id).ok_or_else(|| {
                    ApiError::bad_request("unknown_card", format!("Unknown card id '{id}'."))
                })?;
                let cat_id = card.mtgo_id.ok_or_else(|| {
                    ApiError::bad_request(
                        "missing_mtgo_id",
                        format!("Card '{}' has no mtgo_id in the local fixture.", card.name),
                    )
                })?;
                out.push_str(&format!(
                    "    <Card CatID=\"{}\" Quantity=\"{}\" Sideboard=\"false\" Name=\"{}\" />\n",
                    cat_id,
                    count,
                    escape_xml(&card.name)
                ));
            }
            for (color, basic, basic_id) in BASIC_LAND_NAMES {
                if let Some(count) = lands.get(color) {
                    if *count > 0 {
                        out.push_str(&format!(
                            "    <Card CatID=\"{}\" Quantity=\"{}\" Sideboard=\"false\" Name=\"{}\" />\n",
                            basic_id, count, basic
                        ));
                    }
                }
            }
            for (id, count) in group_in_order(&side_ids, &card_map) {
                let card = card_map.get(&id).ok_or_else(|| {
                    ApiError::bad_request("unknown_card", format!("Unknown card id '{id}'."))
                })?;
                let cat_id = card.mtgo_id.ok_or_else(|| {
                    ApiError::bad_request(
                        "missing_mtgo_id",
                        format!("Card '{}' has no mtgo_id in the local fixture.", card.name),
                    )
                })?;
                out.push_str(&format!(
                    "    <Card CatID=\"{}\" Quantity=\"{}\" Sideboard=\"true\" Name=\"{}\" />\n",
                    cat_id,
                    count,
                    escape_xml(&card.name)
                ));
            }
            if sideboard_basics > 0 {
                for (color, basic, basic_id) in BASIC_LAND_NAMES {
                    if lands.get(color).copied().unwrap_or(0) > 0 {
                        out.push_str(&format!(
                            "    <Card CatID=\"{}\" Quantity=\"{}\" Sideboard=\"true\" Name=\"{}\" />\n",
                            basic_id, sideboard_basics, basic
                        ));
                    }
                }
            }
            out.push_str("  </Cards>\n</Deck>\n");
            Ok((out, "application/xml".into()))
        }
        _ => Err(ApiError::bad_request(
            "invalid_format",
            "Invalid deck format. Use mtga or mtgo.",
        )),
    }
}

// ---------------------------------------------------------------------------
// MTGO log conversion
// ---------------------------------------------------------------------------

fn parse_time_ms(raw: &str) -> i64 {
    let s = raw.trim();
    if s.is_empty() {
        return 0;
    }
    if s.chars().all(|c| c.is_ascii_digit()) {
        if let Ok(v) = s.parse::<i64>() {
            return if v < 10_000_000_000 { v * 1000 } else { v };
        }
    }
    let parts: Vec<&str> = s.split_whitespace().collect();
    if parts.len() >= 2 {
        let date: Vec<i64> = parts[0].split('-').filter_map(|p| p.parse().ok()).collect();
        let time: Vec<i64> = parts[1].split(':').filter_map(|p| p.parse().ok()).collect();
        if date.len() == 3 && time.len() >= 2 {
            let (y, m, d) = (date[0], date[1], date[2]);
            let y0 = if m <= 2 { y - 1 } else { y };
            let era = if y0 >= 0 { y0 } else { y0 - 399 } / 400;
            let yoe = y0 - era * 400;
            let mp = (m + 9) % 12;
            let doy = (153 * mp + 2) / 5 + d - 1;
            let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
            let days = era * 146097 + doe - 719468;
            let secs = days * 86400 + time[0] * 3600 + time[1] * 60 + time.get(2).copied().unwrap_or(0);
            return secs * 1000;
        }
    }
    0
}

pub fn convert_mtgo_log(
    conn: &Connection,
    raw: &str,
    user_id: Option<&str>,
    user_name: Option<&str>,
) -> ApiResult<Value> {
    let cards = all_cards(conn)?;
    let by_name: HashMap<String, Card> = cards
        .into_iter()
        .map(|c| (c.name.to_lowercase(), c))
        .collect();
    let mut event = String::new();
    let mut time = 0i64;
    let mut players: Vec<String> = Vec::new();
    let mut in_players = false;
    let mut current_pack = 0i64;
    let mut current_pick = 0i64;
    let mut current_cards: Vec<String> = Vec::new();
    let mut picked_index: Option<usize> = None;
    let mut picks: Vec<Value> = Vec::new();
    let mut picked_card_ids: Vec<String> = Vec::new();
    let mut carddata: Map<String, Value> = Map::new();

    let flush_pick = |pack: i64,
                      pick: i64,
                      cards_list: &mut Vec<String>,
                      picked: &mut Option<usize>,
                      picks: &mut Vec<Value>,
                      picked_ids: &mut Vec<String>,
                      carddata: &mut Map<String, Value>|
     -> ApiResult<()> {
        if cards_list.is_empty() && picked.is_none() {
            return Ok(());
        }
        let mut booster_ids: Vec<String> = Vec::new();
        for name in cards_list.iter() {
            let card = by_name.get(&name.to_lowercase()).ok_or_else(|| {
                ApiError::bad_request(
                    "invalid_mtgo_log",
                    format!("Error parsing MTGO log: unknown card '{name}'."),
                )
            })?;
            booster_ids.push(card.id.clone());
            carddata.insert(card.id.clone(), card.to_json());
        }
        if let Some(idx) = *picked {
            if idx >= booster_ids.len() {
                return Err(ApiError::bad_request(
                    "invalid_mtgo_log",
                    "Error parsing MTGO log: picked card is not in pack.",
                ));
            }
            picked_ids.push(booster_ids[idx].clone());
            picks.push(json!({
                "packNum": (pack - 1).max(0),
                "pickNum": pick.max(1),
                "pick": [idx],
                "burn": [],
                "booster": booster_ids,
            }));
        }
        cards_list.clear();
        *picked = None;
        Ok(())
    };

    for raw_line in raw.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with("Event #:") {
            event = trimmed
                .trim_start_matches("Event #:")
                .trim()
                .to_string();
            continue;
        }
        if trimmed.starts_with("Time:") {
            time = parse_time_ms(trimmed.trim_start_matches("Time:"));
            continue;
        }
        if trimmed == "Players:" {
            in_players = true;
            continue;
        }
        if in_players {
            if trimmed.is_empty() {
                in_players = false;
                continue;
            }
            if trimmed.starts_with("------") || trimmed.starts_with("Pack ") {
                in_players = false;
            } else {
                let name = trimmed
                    .trim_start_matches("-->")
                    .trim_start_matches("    ")
                    .trim()
                    .to_string();
                if !name.is_empty() {
                    players.push(name);
                }
                continue;
            }
        }
        if trimmed.starts_with("------") && trimmed.contains("Pack") {
            flush_pick(
                current_pack,
                current_pick,
                &mut current_cards,
                &mut picked_index,
                &mut picks,
                &mut picked_card_ids,
                &mut carddata,
            )?;
            let digits: String = trimmed
                .trim_start_matches('-')
                .trim()
                .trim_start_matches("Pack")
                .trim()
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            current_pack = digits.parse().unwrap_or(current_pack + 1);
            continue;
        }
        if trimmed.starts_with("Pack ") && trimmed.contains(" pick ") {
            flush_pick(
                current_pack,
                current_pick,
                &mut current_cards,
                &mut picked_index,
                &mut picks,
                &mut picked_card_ids,
                &mut carddata,
            )?;
            let rest = trimmed.trim_start_matches("Pack ");
            let mut parts = rest.split_whitespace();
            let pack_num = parts.next().and_then(|s| s.trim_end_matches(':').parse::<i64>().ok()).unwrap_or(current_pack);
            let pick_num = parts
                .find(|p| p.starts_with("pick"))
                .and_then(|_| rest.split("pick").nth(1))
                .and_then(|s| s.trim().trim_end_matches(':').split_whitespace().next())
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(current_pick + 1);
            current_pack = pack_num;
            current_pick = pick_num;
            continue;
        }
        if trimmed.starts_with("-->") {
            let name = trimmed.trim_start_matches("-->").trim().to_string();
            if !name.is_empty() {
                picked_index = Some(current_cards.len());
                current_cards.push(name);
            }
            continue;
        }
        if !trimmed.is_empty() && current_pick > 0 && !trimmed.contains(":") && trimmed != "Sideboard" {
            current_cards.push(trimmed.to_string());
        }
    }
    flush_pick(
        current_pack,
        current_pick,
        &mut current_cards,
        &mut picked_index,
        &mut picks,
        &mut picked_card_ids,
        &mut carddata,
    )?;
    if picks.is_empty() {
        return Err(ApiError::bad_request(
            "invalid_mtgo_log",
            "Error parsing MTGO log.",
        ));
    }
    let uid = user_id.unwrap_or("mtgo-user").to_string();
    let uname = user_name
        .map(ToString::to_string)
        .or_else(|| players.first().cloned())
        .unwrap_or_else(|| "MTGO Player".into());
    let session = if event.is_empty() {
        "MTGO Log".to_string()
    } else {
        format!("MTGO {event}")
    };
    let mut users = Map::new();
    users.insert(
        uid.clone(),
        json!({
            "userID": uid,
            "userName": uname,
            "isBot": false,
            "picks": picks,
            "cards": picked_card_ids,
        }),
    );
    Ok(json!({
        "version": "2.1",
        "type": "Draft",
        "sessionID": session,
        "time": time,
        "lastUpdated": time,
        "users": Value::Object(users),
        "setRestriction": [],
        "useCustomBoosters": false,
        "customBoosters": [],
        "boosters": [],
        "carddata": Value::Object(carddata),
        "personalLogs": false,
        "delayed": false,
        "teamDraft": false,
    }))
}
