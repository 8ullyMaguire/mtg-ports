//! Draft rooms, formats, bots, timers, takeover and live state for P04 Draftmancer.

use crate::core::*;
use crate::logs;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};

pub const TOURNAMENT_TIMER: [u64; 15] = [
    0, 5, 5, 5, 5, 10, 10, 15, 20, 20, 25, 25, 30, 35, 40,
];

pub const BOT_REFUSED_MODES: [&str; 7] = [
    "winston",
    "winchester",
    "housman",
    "rochester",
    "rotisserie",
    "minesweeper",
    "solomon",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftMode {
    Booster,
    Sealed,
    Grid,
    Rochester,
    Rotisserie,
    Solomon,
    Winston,
    Winchester,
    Housman,
    Minesweeper,
    SilentAuction,
    TeamSealed,
    TeamDraft,
    Jumpstart,
}

impl DraftMode {
    pub fn parse(raw: &str) -> Option<DraftMode> {
        let normalized = raw.trim().to_lowercase().replace([' ', '-', '_'], "");
        Some(match normalized.as_str() {
            "booster" | "draft" | "boosterdraft" => DraftMode::Booster,
            "sealed" => DraftMode::Sealed,
            "grid" | "griddraft" => DraftMode::Grid,
            "rochester" | "rochesterdraft" => DraftMode::Rochester,
            "rotisserie" | "rotisseriedraft" => DraftMode::Rotisserie,
            "solomon" | "solomondraft" => DraftMode::Solomon,
            "winston" | "winstondraft" => DraftMode::Winston,
            "winchester" | "winchesterdraft" => DraftMode::Winchester,
            "housman" | "housmandraft" => DraftMode::Housman,
            "minesweeper" | "minesweeperdraft" => DraftMode::Minesweeper,
            "silentauction" | "silentauctiondraft" | "auction" => DraftMode::SilentAuction,
            "teamsealed" => DraftMode::TeamSealed,
            "teamdraft" => DraftMode::TeamDraft,
            "jumpstart" | "jumpin" => DraftMode::Jumpstart,
            _ => return None,
        })
    }
    pub fn key(self) -> &'static str {
        match self {
            DraftMode::Booster => "booster",
            DraftMode::Sealed => "sealed",
            DraftMode::Grid => "grid",
            DraftMode::Rochester => "rochester",
            DraftMode::Rotisserie => "rotisserie",
            DraftMode::Solomon => "solomon",
            DraftMode::Winston => "winston",
            DraftMode::Winchester => "winchester",
            DraftMode::Housman => "housman",
            DraftMode::Minesweeper => "minesweeper",
            DraftMode::SilentAuction => "silent_auction",
            DraftMode::TeamSealed => "team_sealed",
            DraftMode::TeamDraft => "team_draft",
            DraftMode::Jumpstart => "jumpstart",
        }
    }
    pub fn log_type(self) -> &'static str {
        match self {
            DraftMode::Booster | DraftMode::TeamDraft => "Draft",
            DraftMode::Sealed => "Sealed",
            DraftMode::Grid => "Grid Draft",
            DraftMode::Rochester => "Rochester Draft",
            DraftMode::Rotisserie => "Rotisserie Draft",
            DraftMode::Solomon => "Solomon Draft",
            DraftMode::Winston => "Winston Draft",
            DraftMode::Winchester => "Winchester Draft",
            DraftMode::Housman => "Housman Draft",
            DraftMode::Minesweeper => "Minesweeper Draft",
            DraftMode::SilentAuction => "Silent Auction Draft",
            DraftMode::TeamSealed => "Team Sealed",
            DraftMode::Jumpstart => "Jumpstart",
        }
    }
    pub fn bots_refused(self) -> bool {
        BOT_REFUSED_MODES.contains(&self.key())
    }
}

pub fn tournament_timer_for_remaining(remaining: usize) -> u64 {
    TOURNAMENT_TIMER[remaining.min(TOURNAMENT_TIMER.len() - 1)]
}

pub fn pick_timer_for_remaining(max_timer: i64, num_picks: usize, remaining: usize) -> u64 {
    if max_timer <= 0 {
        return 0;
    }
    let max_timer = max_timer as f64;
    let num_picks = num_picks.max(1) as f64;
    let dec = (0.9 * max_timer) / (num_picks - 1.0).max(1.0);
    let remaining = (remaining as f64).clamp(0.0, num_picks);
    let missing = (num_picks - remaining).clamp(0.0, (num_picks - 1.0).max(0.0));
    let value = (max_timer - missing * dec).floor();
    value.clamp(1.0, max_timer) as u64
}

pub fn local_bot_scores(cards: &[Card], picked_colors: &Value) -> (usize, Vec<f64>) {
    let scores: Vec<f64> = cards
        .iter()
        .map(|card| {
            let mut score = card.rating;
            for color in &card.colors {
                let picked = picked_colors
                    .get(color)
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                score += 0.35 * picked;
            }
            score
        })
        .collect();
    let mut best = 0usize;
    let mut best_score = f64::NEG_INFINITY;
    for (idx, score) in scores.iter().enumerate() {
        if *score > best_score {
            best_score = *score;
            best = idx;
        }
    }
    (best, scores)
}

fn flush_picked_colors(state_player: &mut Value, card: &Card) {
    for color in &card.colors {
        let current = state_player
            .get("picked_colors")
            .and_then(|v| v.get(color))
            .and_then(Value::as_i64)
            .unwrap_or(0);
        state_player["picked_colors"][color] = json!(current + 1);
    }
}

fn seat_ids(state: &Value) -> Vec<String> {
    state
        .get("seats")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(ToString::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn player_is_bot_or_replaced(state: &Value, uid: &str) -> bool {
    let p = &state["players"][uid];
    p.get("is_bot").and_then(Value::as_bool).unwrap_or(false)
        || p.get("replaced").and_then(Value::as_bool).unwrap_or(false)
}

fn ensure_player_state(state: &mut Value, uid: &str, name: &str, is_bot: bool) {
    if state["players"].get(uid).is_none() {
        state["players"][uid] = json!({
            "user_id": uid,
            "user_name": name,
            "is_bot": is_bot,
            "pack": Value::Null,
            "incoming": [],
            "queued": [],
            "pool": [],
            "picks": [],
            "picked_colors": {"W":0,"U":0,"B":0,"R":0,"G":0},
            "pick_number": 0,
            "timer": 0,
            "replaced": false,
        });
    }
}

pub fn room_info(conn: &Connection, room_id: &str, viewer: Option<&str>) -> ApiResult<Value> {
    let room = load_room(conn, room_id)?;
    let members = members(conn, room_id)?;
    let players: Vec<Member> = members
        .iter()
        .filter(|m| m.role == "player")
        .cloned()
        .collect();
    let specs: Vec<Value> = members
        .iter()
        .filter(|m| m.role == "spectator")
        .map(|m| json!({"userID": m.user_id, "userName": m.user_name}))
        .collect();
    let state: Option<Value> = room
        .state_json
        .as_ref()
        .and_then(|raw| serde_json::from_str(raw).ok());
    let mut virtual_players = Map::new();
    for p in &players {
        let booster_count = state
            .as_ref()
            .and_then(|s| s["players"].get(&p.user_id))
            .map(|ps| {
                let current = ps.get("pack").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0);
                let queued = ps.get("queued").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0);
                let incoming = ps.get("incoming").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0);
                current + queued + incoming
            })
            .unwrap_or(0);
        virtual_players.insert(
            p.user_id.clone(),
            json!({
                "userID": p.user_id,
                "userName": p.user_name,
                "isBot": p.is_bot,
                "isReplaced": p.is_replaced && p.is_disconnected,
                "isDisconnected": p.is_disconnected,
                "boosterCount": booster_count,
            }),
        );
    }
    let seats: Vec<Value> = players
        .iter()
        .map(|p| {
            json!({
                "userID": p.user_id,
                "userName": p.user_name,
                "seat": p.seat,
                "isBot": p.is_bot,
                "isReplaced": p.is_replaced && p.is_disconnected,
                "isDisconnected": p.is_disconnected,
                "connected": p.connected,
                "readyState": p.ready_state,
            })
        })
        .collect();
    let user_order: Vec<String> = match &state {
        Some(s) => seat_ids(s),
        None => players.iter().map(|p| p.user_id.clone()).collect(),
    };
    let state_view = match &state {
        Some(s) => state_for(conn, &room, s, viewer)?,
        None => Value::Null,
    };
    let active_timer = viewer
        .and_then(|uid| state.as_ref().map(|s| (uid, s)))
        .and_then(|(uid, s)| {
            let pack_len = s["players"][uid]
                .get("pack")
                .and_then(Value::as_array)
                .map(|a| a.len());
            let mode = s.get("mode").and_then(Value::as_str).unwrap_or("");
            if matches!(mode, "booster" | "sealed" | "team_draft") {
                pack_len.map(|remaining| {
                    if room.max_timer == 0 {
                        0
                    } else if room.tournament_timer {
                        tournament_timer_for_remaining(remaining)
                    } else {
                        pick_timer_for_remaining(
                            room.max_timer,
                            room.cards_per_booster as usize,
                            remaining,
                        )
                    }
                })
            } else {
                None
            }
        });
    Ok(json!({
        "id": room.id,
        "name": room.name,
        "owner": room.owner,
        "ownerIsPlayer": room.owner_is_player,
        "isPublic": room.is_public,
        "description": room.description,
        "drafting": room.drafting,
        "paused": room.paused,
        "mode": room.mode,
        "options": {
            "bots": room.bots,
            "maxPlayers": room.max_players,
            "boostersPerPlayer": room.boosters_per_player,
            "cardsPerBooster": room.cards_per_booster,
            "maxTimer": room.max_timer,
            "pickTimer": room.max_timer,
            "tournamentTimer": room.tournament_timer,
            "reviewTimer": room.review_timer,
            "hidePicks": room.hide_picks,
            "personalLogs": room.personal_logs,
            "allowSpectators": room.allow_spectators,
            "randomizeSeatingOrder": room.randomize_seating,
            "disableBotSuggestions": room.disable_bot_suggestions,
            "teamDraft": room.team_draft,
            "draftLogRecipients": room.draft_log_recipients,
            "draftLogUnlockTimer": room.draft_log_unlock_timer,
            "distributionMode": room.distribution_mode,
            "setRestriction": room.set_restriction,
            "customBoosters": room.custom_boosters,
            "useCustomCardList": room.use_custom_card_list,
            "customCardList": room.custom_card_list.as_ref().map(|c| json!({
                "name": c.get("name").cloned().unwrap_or(Value::Null),
                "sheets": c.get("sheets").and_then(Value::as_object).map(|o| o.keys().cloned().collect::<Vec<_>>()).unwrap_or_default(),
                "hasCustomCards": c.get("customCards").and_then(Value::as_object).map(|o| !o.is_empty()).unwrap_or(false),
            })),
        },
        "seats": seats,
        "spectators": specs,
        "userOrder": user_order,
        "virtualPlayersData": virtual_players,
        "timers": {
            "pickTimer": room.max_timer,
            "tournamentTimer": room.tournament_timer,
            "reviewTimer": room.review_timer,
            "active": active_timer,
        },
        "draftState": state_view,
    }))
}

fn redact_extra(extra: &Value) -> Value {
    if !extra.is_object() {
        return Value::Null;
    }
    json!({"redacted": true})
}

pub fn state_for(
    _conn: &Connection,
    room: &Room,
    state: &Value,
    viewer: Option<&str>,
) -> ApiResult<Value> {
    let viewer_member = match viewer {
        Some(uid) => member(_conn, &room.id, uid)?.filter(|m| m.role != "owner"),
        None => None,
    };
    let is_spectator = viewer_member
        .as_ref()
        .map(|m| m.role == "spectator")
        .unwrap_or(true);
    let mut players_out = Map::new();
    if let Some(players) = state.get("players").and_then(Value::as_object) {
        for (uid, p) in players {
            let pack = p.get("pack").and_then(Value::as_array);
            let pack_count = pack.map(|a| a.len()).unwrap_or(0);
            let pool = p.get("pool").and_then(Value::as_array);
            let pool_count = pool.map(|a| a.len()).unwrap_or(0);
            let picks = p.get("picks").and_then(Value::as_array);
            let picks_count = picks.map(|a| a.len()).unwrap_or(0);
            let incoming_count = p
                .get("incoming")
                .and_then(Value::as_array)
                .map(|a| a.len())
                .unwrap_or(0);
            let queued_count = p
                .get("queued")
                .and_then(Value::as_array)
                .map(|a| a.len())
                .unwrap_or(0);
            let own = viewer == Some(uid.as_str());
            let hide_others = room.hide_picks && room.drafting;
            let show_cards = !is_spectator && (own || !hide_others);
            let mut obj = json!({
                "userID": p.get("user_id").cloned().unwrap_or(json!(uid)),
                "userName": p.get("user_name").cloned().unwrap_or(json!(uid)),
                "isBot": p.get("is_bot").cloned().unwrap_or(json!(false)),
                "isReplaced": p.get("replaced").cloned().unwrap_or(json!(false)),
                "pack": if own && !is_spectator { p.get("pack").cloned().unwrap_or(Value::Null) } else { Value::Null },
                "packCount": pack_count,
                "incomingCount": incoming_count,
                "queuedCount": queued_count,
                "pool": if show_cards { p.get("pool").cloned().unwrap_or(json!([])) } else { json!([]) },
                "poolCount": pool_count,
                "picks": if show_cards { p.get("picks").cloned().unwrap_or(json!([])) } else { json!([]) },
                "picksCount": picks_count,
                "pickNumber": p.get("pick_number").cloned().unwrap_or(json!(0)),
            });
            if !show_cards {
                obj["redacted"] = json!(true);
            }
            players_out.insert(uid.clone(), obj);
        }
    }
    let extra = state.get("extra").cloned().unwrap_or(Value::Null);
    let extra_view = if is_spectator {
        redact_extra(&extra)
    } else if room.hide_picks && room.drafting {
        // Hide other seats' live contents, but keep turn/round structural fields.
        let mut safe = Map::new();
        for key in ["turn", "turnIndex", "round", "gridIndex", "packIndex", "organizerIndex"] {
            if let Some(v) = extra.get(key) {
                safe.insert(key.to_string(), v.clone());
            }
        }
        Value::Object(safe)
    } else {
        extra
    };
    Ok(json!({
        "mode": state.get("mode").cloned().unwrap_or(Value::Null),
        "type": state.get("type").cloned().unwrap_or(Value::Null),
        "round": state.get("round").cloned().unwrap_or(json!(0)),
        "turn": state.get("turn").cloned().unwrap_or(Value::Null),
        "seats": state.get("seats").cloned().unwrap_or(json!([])),
        "finished": state.get("finished").cloned().unwrap_or(json!(false)),
        "viewerRole": if is_spectator { "spectator" } else { "player" },
        "spectator": is_spectator,
        "players": players_out,
        "extra": extra_view,
    }))
}

fn save_state(conn: &Connection, room: &mut Room, state: &Value) -> ApiResult<()> {
    room.state_json = Some(state.to_string());
    room.mode = state.get("mode").and_then(Value::as_str).map(ToString::to_string);
    room.drafting = !state.get("finished").and_then(Value::as_bool).unwrap_or(false);
    save_room_options(conn, room)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Custom card lists and CubeCobra import
// ---------------------------------------------------------------------------

fn parse_arena_list(conn: &Connection, text: &str) -> ApiResult<Value> {
    let cards = all_cards(conn)?;
    let mut counts: Map<String, Value> = Map::new();
    for (line_no, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let count = parts
            .next()
            .and_then(|s| s.parse::<i64>().ok())
            .ok_or_else(|| {
                ApiError::bad_request(
                    "invalid_custom_card_list",
                    format!("Syntax error on line {}: '{}'", line_no + 1, line),
                )
            })?;
        if count <= 0 {
            return Err(ApiError::bad_request(
                "invalid_custom_card_list",
                format!("Count must be positive on line {}", line_no + 1),
            ));
        }
        let rest = line.splitn(2, char::is_whitespace).nth(1).unwrap_or("").trim();
        let mut name = rest.to_string();
        let mut set: Option<String> = None;
        let mut number: Option<String> = None;
        if let Some(open) = rest.rfind('(') {
            if let Some(close_rel) = rest[open..].find(')') {
                let close = open + close_rel;
                let inside = rest[open + 1..close].trim().to_string();
                let after = rest[close + 1..].trim();
                if !inside.is_empty() {
                    name = rest[..open].trim().to_string();
                    set = Some(inside.to_lowercase());
                    if !after.is_empty() {
                        number = Some(after.split_whitespace().next().unwrap_or("").to_string());
                    }
                }
            }
        }
        let matched = cards
            .iter()
            .find(|c| {
                c.name.eq_ignore_ascii_case(&name)
                    && set.as_ref().map(|s| c.set == *s).unwrap_or(true)
                    && number
                        .as_ref()
                        .map(|n| c.collector_number == *n)
                        .unwrap_or(true)
            })
            .or_else(|| cards.iter().find(|c| c.name.eq_ignore_ascii_case(&name)))
            .ok_or_else(|| {
                ApiError::bad_request(
                    "unknown_card",
                    format!("Card not found: '{}' on line {}", name, line_no + 1),
                )
            })?;
        let prev = counts
            .get(&matched.id)
            .and_then(Value::as_i64)
            .unwrap_or(0);
        counts.insert(matched.id.clone(), json!(prev + count));
    }
    if counts.is_empty() {
        return Err(ApiError::bad_request(
            "invalid_custom_card_list",
            "Custom card list is empty.",
        ));
    }
    Ok(json!({
        "name": "Imported list",
        "sheets": {"default": {"collation": "random", "cards": counts}},
        "layouts": false,
        "customCards": null,
    }))
}

pub fn normalize_custom_card_list(conn: &Connection, value: &Value) -> ApiResult<Value> {
    if let Some(text) = value.as_str() {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err(ApiError::bad_request(
                "invalid_custom_card_list",
                "No list supplied.",
            ));
        }
        if trimmed.starts_with('{') {
            let parsed: Value = serde_json::from_str(trimmed).map_err(|e| {
                ApiError::bad_request("invalid_custom_card_list", format!("Invalid JSON: {e}"))
            })?;
            return normalize_custom_card_list(conn, &parsed);
        }
        return parse_arena_list(conn, trimmed);
    }
    let obj = value.as_object().ok_or_else(|| {
        ApiError::bad_request("invalid_custom_card_list", "Custom card list must be an object or text.")
    })?;
    let sheets = obj
        .get("sheets")
        .and_then(Value::as_object)
        .ok_or_else(|| ApiError::bad_request("invalid_custom_card_list", "'sheets' must be an object."))?;
    if sheets.is_empty() {
        return Err(ApiError::bad_request(
            "invalid_custom_card_list",
            "'sheets' must define at least one sheet.",
        ));
    }
    let known: HashSet<String> = all_cards(conn)?.into_iter().map(|c| c.id).collect();
    let mut custom_cards: HashMap<String, Value> = HashMap::new();
    if let Some(customs) = obj.get("customCards").and_then(Value::as_object) {
        for (idx, (id, card)) in customs.iter().enumerate() {
            let mut card_obj = card
                .as_object()
                .cloned()
                .ok_or_else(|| ApiError::bad_request("invalid_custom_card_list", "Custom card must be an object."))?;
            let name = card_obj
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if name.is_empty() {
                return Err(ApiError::bad_request(
                    "invalid_custom_card_list",
                    format!("Custom card '{id}' is missing a name."),
                ));
            }
            card_obj.insert("id".into(), json!(id));
            card_obj
                .entry("oracle_id".to_string())
                .or_insert_with(|| json!(id));
            card_obj.entry("set".to_string()).or_insert_with(|| json!("custom"));
            card_obj
                .entry("collector_number".to_string())
                .or_insert_with(|| json!(format!("C{}", idx + 1)));
            card_obj.entry("rarity".to_string()).or_insert_with(|| json!("common"));
            card_obj.entry("colors".to_string()).or_insert_with(|| json!([]));
            card_obj.entry("type".to_string()).or_insert_with(|| json!(""));
            card_obj.entry("cmc".to_string()).or_insert_with(|| json!(0));
            card_obj.entry("rating".to_string()).or_insert_with(|| json!(0.0));
            card_obj.entry("is_custom".to_string()).or_insert_with(|| json!(true));
            custom_cards.insert(id.clone(), Value::Object(card_obj));
        }
    }
    let mut normalized_sheets = Map::new();
    for (name, sheet) in sheets {
        let so = sheet.as_object().ok_or_else(|| {
            ApiError::bad_request("invalid_custom_card_list", format!("Sheet '{name}' must be an object."))
        })?;
        let collation = so
            .get("collation")
            .and_then(Value::as_str)
            .ok_or_else(|| ApiError::bad_request("invalid_custom_card_list", format!("Sheet '{name}' missing collation.")))?;
        match collation {
            "random" => {
                let cards = so.get("cards").and_then(Value::as_object).ok_or_else(|| {
                    ApiError::bad_request(
                        "invalid_custom_card_list",
                        format!("Sheet '{name}' missing cards object."),
                    )
                })?;
                if cards.is_empty() {
                    return Err(ApiError::bad_request(
                        "invalid_custom_card_list",
                        format!("Sheet '{name}' has no cards."),
                    ));
                }
                for (cid, count) in cards {
                    if !known.contains(cid) && !custom_cards.contains_key(cid) {
                        return Err(ApiError::bad_request(
                            "unknown_card",
                            format!("Unknown card id '{cid}' in sheet '{name}'."),
                        ));
                    }
                    if count.as_i64().unwrap_or(0) <= 0 {
                        return Err(ApiError::bad_request(
                            "invalid_custom_card_list",
                            format!("Sheet '{name}' card '{cid}' must have a positive count."),
                        ));
                    }
                }
            }
            "printRun" => {
                let pr = so.get("printRun").and_then(Value::as_array).ok_or_else(|| {
                    ApiError::bad_request("invalid_custom_card_list", format!("Sheet '{name}' missing printRun."))
                })?;
                if pr.is_empty() {
                    return Err(ApiError::bad_request(
                        "invalid_custom_card_list",
                        format!("Sheet '{name}' printRun is empty."),
                    ));
                }
                for item in pr {
                    let cid = item.as_str().unwrap_or("");
                    if !known.contains(cid) && !custom_cards.contains_key(cid) {
                        return Err(ApiError::bad_request(
                            "unknown_card",
                            format!("Unknown card id '{cid}' in sheet '{name}'."),
                        ));
                    }
                }
            }
            "striped" => {
                let list = so.get("sheet").and_then(Value::as_array).ok_or_else(|| {
                    ApiError::bad_request("invalid_custom_card_list", format!("Sheet '{name}' missing sheet."))
                })?;
                let weights = so.get("weights").and_then(Value::as_array).ok_or_else(|| {
                    ApiError::bad_request("invalid_custom_card_list", format!("Sheet '{name}' missing weights."))
                })?;
                if list.is_empty() || list.len() != weights.len() {
                    return Err(ApiError::bad_request(
                        "invalid_custom_card_list",
                        format!("Sheet '{name}' striped sheet/weights length mismatch."),
                    ));
                }
                for item in list {
                    let cid = item.as_str().unwrap_or("");
                    if !known.contains(cid) && !custom_cards.contains_key(cid) {
                        return Err(ApiError::bad_request(
                            "unknown_card",
                            format!("Unknown card id '{cid}' in sheet '{name}'."),
                        ));
                    }
                }
            }
            _ => {
                return Err(ApiError::bad_request(
                    "invalid_custom_card_list",
                    format!("Sheet '{name}' has unsupported collation '{collation}'."),
                ))
            }
        }
        normalized_sheets.insert(name.clone(), sheet.clone());
    }
    let layouts = match obj.get("layouts") {
        None | Some(Value::Bool(false)) | Some(Value::Null) => json!(false),
        Some(Value::Object(layouts)) => {
            for (lname, layout) in layouts {
                let lo = layout.as_object().ok_or_else(|| {
                    ApiError::bad_request("invalid_custom_card_list", format!("Layout '{lname}' must be an object."))
                })?;
                let weight = lo.get("weight").and_then(Value::as_i64).unwrap_or(1);
                if weight <= 0 {
                    return Err(ApiError::bad_request(
                        "invalid_custom_card_list",
                        format!("Layout '{lname}' weight must be positive."),
                    ));
                }
                let slots = lo.get("slots").and_then(Value::as_array).ok_or_else(|| {
                    ApiError::bad_request("invalid_custom_card_list", format!("Layout '{lname}' missing slots."))
                })?;
                if slots.is_empty() {
                    return Err(ApiError::bad_request(
                        "invalid_custom_card_list",
                        format!("Layout '{lname}' has no slots."),
                    ));
                }
                for slot in slots {
                    let sname = slot.get("name").and_then(Value::as_str).unwrap_or("");
                    let count = slot.get("count").and_then(Value::as_i64).unwrap_or(0);
                    if count <= 0 {
                        return Err(ApiError::bad_request(
                            "invalid_custom_card_list",
                            format!("Layout '{lname}' slot '{sname}' count must be positive."),
                        ));
                    }
                    if let Some(sheet_refs) = slot.get("sheets").and_then(Value::as_array) {
                        for sref in sheet_refs {
                            let sheet_name = sref
                                .as_str()
                                .or_else(|| sref.get("name").and_then(Value::as_str))
                                .unwrap_or("");
                            if !normalized_sheets.contains_key(sheet_name) {
                                return Err(ApiError::bad_request(
                                    "invalid_custom_card_list",
                                    format!("Layout '{lname}' slot '{sname}' references unknown sheet '{sheet_name}'."),
                                ));
                            }
                        }
                    } else if !normalized_sheets.contains_key(sname) {
                        return Err(ApiError::bad_request(
                            "invalid_custom_card_list",
                            format!("Layout '{lname}' slot '{sname}' references unknown sheet."),
                        ));
                    }
                }
            }
            json!(layouts)
        }
        Some(other) => other.clone(),
    };
    let mut out = Map::new();
    if let Some(name) = obj.get("name") {
        out.insert("name".into(), name.clone());
    }
    if let Some(id) = obj.get("cubeCobraID") {
        out.insert("cubeCobraID".into(), id.clone());
    }
    out.insert("sheets".into(), Value::Object(normalized_sheets));
    out.insert("layouts".into(), layouts);
    out.insert(
        "customCards".into(),
        if custom_cards.is_empty() {
            Value::Null
        } else {
            Value::Object(custom_cards.into_iter().collect())
        },
    );
    if let Some(settings) = obj.get("settings") {
        out.insert("settings".into(), settings.clone());
    }
    Ok(Value::Object(out))
}

pub fn set_custom_card_list(
    conn: &Connection,
    room_id: &str,
    actor: &str,
    input: &Value,
) -> ApiResult<Value> {
    let mut room = load_room(conn, room_id)?;
    require_owner(&room, actor)?;
    if room.drafting {
        return Err(ApiError::bad_request(
            "already_drafting",
            "Custom card list cannot be changed while drafting.",
        ));
    }
    let raw = input.get("list").or_else(|| input.get("customCardList")).unwrap_or(input);
    let normalized = normalize_custom_card_list(conn, raw)?;
    room.custom_card_list = Some(normalized);
    room.use_custom_card_list = true;
    save_room_options(conn, &room)?;
    log_event(
        conn,
        room_id,
        "custom_card_list",
        Some(actor),
        &json!({"name": room.custom_card_list.as_ref().and_then(|c| c.get("name")).cloned().unwrap_or(Value::Null)}),
    );
    room_info(conn, room_id, Some(actor))
}

pub fn import_cube(conn: &Connection, room_id: &str, actor: &str, input: &Value) -> ApiResult<Value> {
    let mut room = load_room(conn, room_id)?;
    require_owner(&room, actor)?;
    if room.drafting {
        return Err(ApiError::bad_request(
            "already_drafting",
            "Cube import cannot run while drafting.",
        ));
    }
    let service = input.get("service").and_then(Value::as_str).unwrap_or("");
    if service != "Cube Cobra" {
        return Err(ApiError::bad_request(
            "invalid_service",
            "Invalid service: only 'Cube Cobra' is supported.",
        ));
    }
    let cube_id = input
        .get("cubeID")
        .or_else(|| input.get("cube_id"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if cube_id.is_empty() {
        return Err(ApiError::bad_request("bad_request", "Missing cubeID."));
    }
    let cube = input.get("cube").unwrap_or(input);
    let name = cube
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("Imported Cube")
        .to_string();
    let cards_obj = cube
        .get("cards")
        .and_then(Value::as_object)
        .ok_or_else(|| ApiError::bad_request("invalid_cube", "Invalid or missing cards object."))?;
    let mainboard = cards_obj
        .get("mainboard")
        .and_then(Value::as_array)
        .ok_or_else(|| ApiError::bad_request("invalid_cube", "Invalid or missing mainboard object."))?;
    if mainboard.is_empty() {
        return Err(ApiError::bad_request(
            "empty_cube",
            format!("Cube '{cube_id}' on Cube Cobra seems empty."),
        ));
    }
    let known = card_lookup(conn, None)?;
    let mut sheets: Map<String, Value> = Map::new();
    let mut total = 0usize;
    for (board_name, board) in cards_obj {
        let arr = board
            .as_array()
            .ok_or_else(|| ApiError::bad_request("invalid_cube", format!("Board '{board_name}' must be an array.")))?;
        let sheet_name = if board_name == "mainboard" {
            "default".to_string()
        } else {
            board_name.to_string()
        };
        let mut cards_map = Map::new();
        for entry in arr {
            let card_id = entry
                .get("cardID")
                .or_else(|| entry.get("id"))
                .and_then(Value::as_str)
                .ok_or_else(|| ApiError::bad_request("invalid_cube", "Missing cardID."))?;
            let resolved = if known.contains_key(card_id) {
                card_id.to_string()
            } else if let Some(details) = entry.get("details") {
                let name = details.get("name").and_then(Value::as_str).unwrap_or("");
                let set = details.get("set").and_then(Value::as_str).map(|s| s.to_lowercase());
                known
                    .values()
                    .find(|c| {
                        c.name.eq_ignore_ascii_case(name)
                            && set.as_ref().map(|s| &c.set == s).unwrap_or(true)
                    })
                    .map(|c| c.id.clone())
                    .ok_or_else(|| {
                        ApiError::bad_request("unknown_card", format!("Unknown card id '{card_id}' in cube."))
                    })?
            } else {
                return Err(ApiError::bad_request(
                    "unknown_card",
                    format!("Unknown card id '{card_id}' in cube."),
                ));
            };
            let prev = cards_map.get(&resolved).and_then(Value::as_i64).unwrap_or(0);
            cards_map.insert(resolved, json!(prev + 1));
            total += 1;
        }
        sheets.insert(
            sheet_name,
            json!({"collation": "random", "cards": cards_map}),
        );
    }
    let mut imported = json!({
        "name": name,
        "cubeCobraID": cube_id,
        "sheets": sheets,
        "layouts": false,
        "customCards": null,
    });
    if input.get("matchVersions").and_then(Value::as_bool).unwrap_or(false) {
        imported["matchVersions"] = json!(true);
    }
    imported = normalize_custom_card_list(conn, &imported)?;
    room.custom_card_list = Some(imported);
    room.use_custom_card_list = true;
    save_room_options(conn, &room)?;
    log_event(
        conn,
        room_id,
        "cube_imported",
        Some(actor),
        &json!({"service": service, "cubeID": cube_id, "cards": total}),
    );
    let mut info = room_info(conn, room_id, Some(actor))?;
    info["imported"] = json!({"service": service, "cubeID": cube_id, "cards": total});
    Ok(info)
}

// ---------------------------------------------------------------------------
// Room social controls
// ---------------------------------------------------------------------------

pub fn pause_draft(conn: &Connection, room_id: &str, actor: &str) -> ApiResult<Value> {
    let mut room = load_room(conn, room_id)?;
    require_owner(&room, actor)?;
    if !room.drafting {
        return Err(ApiError::bad_request("not_drafting", "Not drafting."));
    }
    room.paused = true;
    if let Some(raw) = &room.state_json {
        if let Ok(mut state) = serde_json::from_str::<Value>(raw) {
            state["paused"] = json!(true);
            room.state_json = Some(state.to_string());
        }
    }
    save_room_options(conn, &room)?;
    log_event(conn, room_id, "pause_draft", Some(actor), &json!({}));
    room_info(conn, room_id, Some(actor))
}

pub fn resume_draft(conn: &Connection, room_id: &str, actor: &str) -> ApiResult<Value> {
    let mut room = load_room(conn, room_id)?;
    require_owner(&room, actor)?;
    if !room.drafting || !room.paused {
        return Err(ApiError::bad_request("not_paused", "Draft is not paused."));
    }
    room.paused = false;
    if let Some(raw) = &room.state_json {
        if let Ok(mut state) = serde_json::from_str::<Value>(raw) {
            state["paused"] = json!(false);
            room.state_json = Some(state.to_string());
        }
    }
    save_room_options(conn, &room)?;
    log_event(conn, room_id, "resume_draft", Some(actor), &json!({}));
    room_info(conn, room_id, Some(actor))
}

pub fn reconnect_user(conn: &Connection, room_id: &str, user: &str) -> ApiResult<Value> {
    let mut room = load_room(conn, room_id)?;
    let m = require_member(conn, room_id, user)?;
    if m.is_disconnected {
        conn.execute(
            "UPDATE room_users SET is_disconnected=0, connected=1, replace_at=NULL WHERE room_id=?1 AND user_id=?2",
            params![room_id, user],
        )
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
        if let Some(raw) = &room.state_json {
            if let Ok(mut state) = serde_json::from_str::<Value>(raw) {
                if state["players"].get(user).is_some() {
                    let still_replaced = m.is_replaced;
                    state["players"][user]["replaced"] = json!(still_replaced);
                    room.state_json = Some(state.to_string());
                    save_room_options(conn, &room)?;
                }
            }
        }
        log_event(conn, room_id, "user_reconnected", Some(user), &json!({"user": user}));
    }
    let mut info = room_info(conn, room_id, Some(user))?;
    let log = logs::log_for_user(conn, &room, Some(user)).ok();
    info["rejoined"] = json!(true);
    if let Some(log) = log {
        info["draftLog"] = log;
    }
    Ok(info)
}

pub fn disconnect_user(
    conn: &Connection,
    room_id: &str,
    user: &str,
    grace_seconds: i64,
) -> ApiResult<Value> {
    let room = load_room(conn, room_id)?;
    let m = require_member(conn, room_id, user)?;
    if m.role != "player" {
        conn.execute(
            "DELETE FROM room_users WHERE room_id=?1 AND user_id=?2",
            params![room_id, user],
        )
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
        return Ok(json!({"room": room_id, "disconnected": user, "role": m.role}));
    }
    if !room.drafting {
        return leave_room(conn, room_id, user);
    }
    let replace_at = now_ms() + grace_seconds.max(0) * 1000;
    conn.execute(
        "UPDATE room_users SET is_disconnected=1, is_replaced=0, connected=0, replace_at=?3
         WHERE room_id=?1 AND user_id=?2",
        params![room_id, user, replace_at],
    )
    .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    if let Some(raw) = &room.state_json {
        if let Ok(mut state) = serde_json::from_str::<Value>(raw) {
            if state["players"].get(user).is_some() {
                state["players"][user]["replaced"] = json!(false);
                conn.execute(
                    "UPDATE rooms SET state_json=?2 WHERE id=?1",
                    params![room_id, state.to_string()],
                )
                .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
            }
        }
    }
    let mut disconnected_users = Map::new();
    disconnected_users.insert(user.to_string(), json!({"userName": m.user_name}));
    log_event(
        conn,
        room_id,
        "user_disconnected",
        Some(user),
        &json!({
            "owner": room.owner,
            "user": user,
            "disconnectedUsers": Value::Object(disconnected_users),
            "graceSeconds": grace_seconds,
            "replaceAt": replace_at,
        }),
    );
    let mut info = room_info(conn, room_id, Some(user))?;
    info["disconnectGraceSeconds"] = json!(grace_seconds);
    info["replaceAt"] = json!(replace_at);
    Ok(info)
}

fn replace_user_internal(conn: &Connection, room_id: &str, user: &str) -> ApiResult<bool> {
    let mut room = load_room(conn, room_id)?;
    let m = require_member(conn, room_id, user)?;
    if !m.is_disconnected {
        return Ok(false);
    }
    if m.is_replaced {
        return Ok(false);
    }
    conn.execute(
        "UPDATE room_users SET is_replaced=1, replace_at=NULL WHERE room_id=?1 AND user_id=?2",
        params![room_id, user],
    )
    .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    if let Some(raw) = &room.state_json {
        if let Ok(mut state) = serde_json::from_str::<Value>(raw) {
            if state["players"].get(user).is_some() {
                state["players"][user]["replaced"] = json!(true);
                room.state_json = Some(state.to_string());
                save_room_options(conn, &room)?;
            }
        }
    }
    log_event(
        conn,
        room_id,
        "seat_taken_over",
        None,
        &json!({"user": user, "replaced": true, "owner": room.owner}),
    );
    log_event(
        conn,
        room_id,
        "session_options",
        None,
        &json!({"virtualPlayersData": room_info(conn, room_id, None)?["virtualPlayersData"]}),
    );
    run_bot_chains_for_room(conn, room_id)?;
    Ok(true)
}

pub fn replace_disconnected(
    conn: &Connection,
    room_id: &str,
    actor: &str,
    user: &str,
) -> ApiResult<Value> {
    let room = load_room(conn, room_id)?;
    require_owner(&room, actor)?;
    if !room.drafting {
        return Err(ApiError::bad_request("not_drafting", "Not drafting."));
    }
    let m = require_member(conn, room_id, user)?;
    if !m.is_disconnected {
        return Err(ApiError::bad_request(
            "not_disconnected",
            format!("User '{user}' is not disconnected."),
        ));
    }
    if m.is_replaced {
        return Err(ApiError::bad_request(
            "already_replaced",
            format!("User '{user}' is already replaced."),
        ));
    }
    replace_user_internal(conn, room_id, user)?;
    room_info(conn, room_id, Some(actor))
}

pub fn sweep_disconnected(conn: &Connection, room_id: &str) -> ApiResult<Value> {
    let _room = load_room(conn, room_id)?;
    let now = now_ms();
    let rows = members(conn, room_id)?
        .into_iter()
        .filter(|m| {
            m.role == "player"
                && m.is_disconnected
                && !m.is_replaced
                && m.replace_at.map(|t| t <= now).unwrap_or(false)
        })
        .map(|m| m.user_id)
        .collect::<Vec<_>>();
    let mut replaced = Vec::new();
    for uid in rows {
        if replace_user_internal(conn, room_id, &uid)? {
            replaced.push(uid);
        }
    }
    Ok(json!({"room": room_id, "replaced": replaced, "graceSeconds": 30}))
}

pub fn request_takeover(
    conn: &Connection,
    room_id: &str,
    actor: &str,
    votes: Option<&str>,
) -> ApiResult<Value> {
    let mut room = load_room(conn, room_id)?;
    if !room.owner_is_player && room.owner.is_empty() {
        return Err(ApiError::bad_request("invalid_request", "Invalid request."));
    }
    if room.owner.is_empty() {
        return Err(ApiError::bad_request("invalid_request", "Invalid request."));
    }
    if room.drafting {
        return Err(ApiError::bad_request(
            "already_drafting",
            "Can't request a takeover during drafting.",
        ));
    }
    if actor == room.owner {
        return Err(ApiError::bad_request(
            "invalid_user",
            "You're already the owner.",
        ));
    }
    let players = players(conn, room_id)?;
    let human_ids: Vec<String> = players
        .iter()
        .filter(|p| !p.is_bot)
        .map(|p| p.user_id.clone())
        .collect();
    if human_ids.len() < 5 {
        return Err(ApiError::bad_request(
            "not_enough_players",
            "Takeover request are only available for 5 players and more.",
        ));
    }
    if !human_ids.contains(&actor.to_string()) {
        return Err(ApiError::bad_request("invalid_user", "Invalid UserID."));
    }
    let now = now_ms();
    let cooldown_ms = 2 * 60 * 1000;
    if now - room.last_takeover_request < cooldown_ms {
        let wait = (cooldown_ms - (now - room.last_takeover_request) + 999) / 1000;
        return Err(ApiError::bad_request(
            "takeover_cooldown",
            format!(
                "You can request a takeover at most every 2 minutes. Please wait {wait} seconds."
            ),
        ));
    }
    let voters: Vec<String> = human_ids
        .iter()
        .filter(|uid| **uid != actor && **uid != room.owner)
        .cloned()
        .collect();
    let vote_list: Vec<bool> = match votes {
        Some(raw) => raw
            .split(',')
            .filter(|s| !s.trim().is_empty())
            .map(|s| !matches!(s.trim().to_lowercase().as_str(), "false" | "no" | "0"))
            .collect(),
        None => vec![true; voters.len()],
    };
    for (idx, voter) in voters.iter().enumerate() {
        let approve = vote_list.get(idx).copied().unwrap_or(true);
        conn.execute(
            "INSERT OR REPLACE INTO votes(room_id,voter,candidate,approve) VALUES (?1,?2,?3,?4)",
            params![room_id, voter, actor, approve as i64],
        )
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    }
    let refused = voters
        .iter()
        .enumerate()
        .filter(|(idx, _)| !vote_list.get(*idx).copied().unwrap_or(true))
        .count();
    if refused > 0 {
        room.last_takeover_request = now;
        save_room_options(conn, &room)?;
        return Err(ApiError::new(
            403,
            "takeover_refused",
            format!("Takeover request refused ({}/{}) .", voters.len() - refused, voters.len()),
        ));
    }
    let previous_owner = room.owner.clone();
    room.last_takeover_request = now;
    let target = require_member(conn, room_id, actor)?;
    if !room.owner_is_player {
        conn.execute(
            "DELETE FROM room_users WHERE room_id=?1 AND user_id=?2",
            params![room_id, actor],
        )
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
        let seat = next_seat(conn, room_id)?;
        conn.execute(
            "INSERT OR REPLACE INTO room_users(room_id,user_id,user_name,role,is_bot,connected,seat)
             VALUES (?1,?2,?3,'player',0,1,?4)",
            params![room_id, previous_owner, previous_owner, seat],
        )
        .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
        resequence_seats(conn, room_id)?;
    }
    room.owner = actor.to_string();
    conn.execute(
        "UPDATE rooms SET owner=?2 WHERE id=?1",
        params![room_id, actor],
    )
    .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    save_room_options(conn, &room)?;
    log_event(
        conn,
        room_id,
        "session_owner",
        Some(actor),
        &json!({"owner": actor, "userName": target.user_name, "votes": voters.len()}),
    );
    room_info(conn, room_id, Some(actor))
}

// ---------------------------------------------------------------------------
// Booster generation
// ---------------------------------------------------------------------------

fn choose_weighted(weights: &[(String, f64)], rng: &mut Rng) -> Option<String> {
    let total: f64 = weights.iter().map(|(_, w)| w.max(0.0)).sum();
    if total <= 0.0 {
        return None;
    }
    let mut roll = (rng.below(1_000_000) as f64 / 1_000_000.0) * total;
    for (id, weight) in weights {
        roll -= weight.max(0.0);
        if roll < 0.0 {
            return Some(id.clone());
        }
    }
    weights.last().map(|(id, _)| id.clone())
}

fn generate_set_pack(
    cards: &[Card],
    sets: &[String],
    pack_size: usize,
    rng: &mut Rng,
    mythic_rate: f64,
) -> Vec<String> {
    let pool: Vec<&Card> = cards
        .iter()
        .filter(|c| sets.contains(&c.set))
        .collect();
    if pool.is_empty() {
        return Vec::new();
    }
    let pack_size = pack_size.max(1);
    let common_target = ((pack_size as f64) * 2.0 / 3.0).round().max(1.0) as usize;
    let uncommon_target = ((pack_size as f64) / 5.0).round() as usize;
    let rare_target = 1usize.min(pack_size);
    let bonus_target = pack_size.saturating_sub(common_target + uncommon_target + rare_target);
    let mut picked: Vec<String> = Vec::new();
    let mut remaining_by_rarity: HashMap<&str, Vec<&Card>> = HashMap::new();
    for r in ["common", "uncommon", "rare", "mythic"] {
        remaining_by_rarity.insert(r, pool.iter().filter(|c| c.rarity == r).copied().collect());
    }
    let mut take = |rarity: Option<&str>, picked: &mut Vec<String>, rng: &mut Rng| {
        let candidates: Vec<&Card> = match rarity {
            Some(r) => remaining_by_rarity
                .get(r)
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|c| !picked.contains(&c.id))
                .collect(),
            None => pool
                .iter()
                .filter(|c| !picked.contains(&c.id) && !c.type_line.contains("Basic Land"))
                .copied()
                .collect(),
        };
        let candidates = if candidates.is_empty() {
            match rarity {
                Some(r) => remaining_by_rarity.get(r).cloned().unwrap_or_default(),
                None => pool.to_vec(),
            }
        } else {
            candidates
        };
        if candidates.is_empty() {
            return;
        }
        let idx = rng.below(candidates.len());
        picked.push(candidates[idx].id.clone());
    };
    for _ in 0..common_target {
        take(Some("common"), &mut picked, rng);
    }
    for _ in 0..uncommon_target {
        take(Some("uncommon"), &mut picked, rng);
    }
    for _ in 0..rare_target {
        let use_mythic = !remaining_by_rarity
            .get("mythic")
            .map(|v| v.is_empty())
            .unwrap_or(true)
            && (rng.below(1000) as f64 / 1000.0) < mythic_rate;
        if use_mythic {
            take(Some("mythic"), &mut picked, rng);
        } else {
            take(Some("rare"), &mut picked, rng);
        }
    }
    for _ in 0..bonus_target {
        take(None, &mut picked, rng);
    }
    while picked.len() < pack_size {
        let idx = rng.below(pool.len());
        picked.push(pool[idx].id.clone());
    }
    picked.truncate(pack_size);
    picked
}

fn pick_from_sheet(
    sheet: &Value,
    card_map: &HashMap<String, Card>,
    rng: &mut Rng,
    with_replacement: bool,
    duplicate_protection: bool,
    picked: &[String],
) -> ApiResult<String> {
    let collation = sheet.get("collation").and_then(Value::as_str).unwrap_or("random");
    match collation {
        "random" => {
            let cards = sheet
                .get("cards")
                .and_then(Value::as_object)
                .ok_or_else(|| ApiError::bad_request("invalid_custom_card_list", "sheet cards missing"))?;
            let mut weights: Vec<(String, f64)> = Vec::new();
            for (cid, count) in cards {
                let count = count.as_f64().unwrap_or(0.0);
                if count <= 0.0 {
                    continue;
                }
                if !card_map.contains_key(cid) {
                    return Err(ApiError::bad_request(
                        "unknown_card",
                        format!("Unknown card id '{cid}'."),
                    ));
                }
                if duplicate_protection && picked.contains(cid) && !with_replacement {
                    continue;
                }
                weights.push((cid.clone(), count));
            }
            if weights.is_empty() {
                for (cid, count) in cards {
                    if count.as_f64().unwrap_or(0.0) > 0.0 {
                        weights.push((cid.clone(), count.as_f64().unwrap_or(1.0)));
                    }
                }
            }
            choose_weighted(&weights, rng)
                .ok_or_else(|| ApiError::bad_request("invalid_custom_card_list", "empty sheet"))
        }
        "printRun" => {
            let pr = sheet
                .get("printRun")
                .and_then(Value::as_array)
                .ok_or_else(|| ApiError::bad_request("invalid_custom_card_list", "printRun missing"))?;
            let group = sheet.get("groupSize").and_then(Value::as_i64).unwrap_or(pr.len() as i64).max(1) as usize;
            let groups = (pr.len() / group).max(1);
            let offset = group * rng.below(groups);
            let idx = (offset + rng.below(group)) % pr.len();
            pr[idx]
                .as_str()
                .map(ToString::to_string)
                .ok_or_else(|| ApiError::bad_request("invalid_custom_card_list", "bad printRun entry"))
        }
        "striped" => {
            let list = sheet
                .get("sheet")
                .and_then(Value::as_array)
                .ok_or_else(|| ApiError::bad_request("invalid_custom_card_list", "sheet missing"))?;
            let weights = sheet
                .get("weights")
                .and_then(Value::as_array)
                .ok_or_else(|| ApiError::bad_request("invalid_custom_card_list", "weights missing"))?;
            let weighted: Vec<(String, f64)> = list
                .iter()
                .enumerate()
                .filter_map(|(i, cid)| {
                    Some((
                        cid.as_str()?.to_string(),
                        weights.get(i).and_then(Value::as_f64).unwrap_or(1.0),
                    ))
                })
                .collect();
            choose_weighted(&weighted, rng)
                .ok_or_else(|| ApiError::bad_request("invalid_custom_card_list", "empty striped sheet"))
        }
        _ => Err(ApiError::bad_request(
            "invalid_custom_card_list",
            format!("Unsupported collation '{collation}'."),
        )),
    }
}

fn generate_custom_pack(
    list: &Value,
    card_map: &HashMap<String, Card>,
    default_size: usize,
    with_replacement: bool,
    duplicate_protection: bool,
    rng: &mut Rng,
) -> ApiResult<Vec<String>> {
    let sheets = list
        .get("sheets")
        .and_then(Value::as_object)
        .ok_or_else(|| ApiError::bad_request("invalid_custom_card_list", "sheets missing"))?;
    let mut picked: Vec<String> = Vec::new();
    let layouts = list.get("layouts").and_then(Value::as_object);
    if let Some(layouts) = layouts.filter(|l| !l.is_empty()) {
        let entries: Vec<(String, i64)> = layouts
            .iter()
            .map(|(name, l)| {
                (
                    name.clone(),
                    l.get("weight").and_then(Value::as_i64).unwrap_or(1).max(1),
                )
            })
            .collect();
        let mut bag = Vec::new();
        for (name, weight) in entries {
            for _ in 0..weight {
                bag.push(name.clone());
            }
        }
        let chosen_layout = &layouts[&bag[rng.below(bag.len())]];
        let slots = chosen_layout
            .get("slots")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for slot in slots {
            let count = slot.get("count").and_then(Value::as_i64).unwrap_or(1).max(1) as usize;
            let sheet_refs: Vec<(String, f64)> = match slot.get("sheets").and_then(Value::as_array) {
                Some(list) => list
                    .iter()
                    .filter_map(|s| {
                        let name = s
                            .as_str()
                            .or_else(|| s.get("name").and_then(Value::as_str))?
                            .to_string();
                        let weight = s
                            .get("weight")
                            .and_then(Value::as_f64)
                            .unwrap_or(1.0);
                        Some((name, weight))
                    })
                    .collect(),
                None => {
                    let name = slot.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                    vec![(name, 1.0)]
                }
            };
            for _ in 0..count {
                let sheet_name = choose_weighted(&sheet_refs, rng)
                    .ok_or_else(|| ApiError::bad_request("invalid_custom_card_list", "slot has no sheets"))?;
                let sheet = sheets.get(&sheet_name).ok_or_else(|| {
                    ApiError::bad_request(
                        "invalid_custom_card_list",
                        format!("Unknown sheet '{sheet_name}'."),
                    )
                })?;
                let cid = pick_from_sheet(
                    sheet,
                    card_map,
                    rng,
                    with_replacement,
                    duplicate_protection,
                    &picked,
                )?;
                picked.push(cid);
            }
        }
    } else {
        let sheet_name = if sheets.contains_key("default") {
            "default".to_string()
        } else {
            sheets.keys().next().cloned().unwrap_or_else(|| "default".into())
        };
        let sheet = sheets.get(&sheet_name).ok_or_else(|| {
            ApiError::bad_request("invalid_custom_card_list", "No sheet available.")
        })?;
        for _ in 0..default_size.max(1) {
            let cid = pick_from_sheet(
                sheet,
                card_map,
                rng,
                with_replacement,
                duplicate_protection,
                &picked,
            )?;
            picked.push(cid);
        }
    }
    Ok(picked)
}

fn pack_generator<'a>(
    conn: &'a Connection,
    room: &'a Room,
    state_cards: &'a HashMap<String, Card>,
) -> Box<dyn FnMut(usize, Option<&str>, usize, &mut Rng) -> ApiResult<Vec<String>> + 'a> {
    let custom_list = if room.use_custom_card_list {
        room.custom_card_list.clone()
    } else {
        None
    };
    let cards: Vec<Card> = state_cards.values().cloned().collect();
    let allowed_sets = if room.set_restriction.is_empty() {
        vec!["m21".to_string()]
    } else {
        room.set_restriction.clone()
    };
    let custom_boosters = room.custom_boosters.clone();
    let with_replacement = custom_list
        .as_ref()
        .and_then(|l| l.get("settings"))
        .and_then(|s| s.get("withReplacement"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let duplicate_protection = custom_list
        .as_ref()
        .and_then(|l| l.get("settings"))
        .and_then(|s| s.get("duplicateProtection"))
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let _ = conn;
    Box::new(move |booster_index: usize, explicit_set: Option<&str>, size: usize, rng: &mut Rng| {
        if let Some(list) = &custom_list {
            return generate_custom_pack(
                list,
                state_cards,
                if size > 0 { size } else { room.cards_per_booster as usize },
                with_replacement,
                duplicate_protection,
                rng,
            );
        }
        let set = if let Some(explicit) = explicit_set {
            vec![explicit.to_string()]
        } else if let Some(entry) = custom_boosters.get(booster_index % custom_boosters.len().max(1)) {
            if entry.is_empty() {
                if allowed_sets.len() == 1 {
                    allowed_sets.clone()
                } else {
                    vec![allowed_sets[rng.below(allowed_sets.len())].clone()]
                }
            } else {
                vec![entry.clone()]
            }
        } else {
            allowed_sets.clone()
        };
        let pack_size = if size > 0 {
            size
        } else {
            room.cards_per_booster as usize
        };
        let mythic_rate = 1.0 / 8.0;
        Ok(generate_set_pack(&cards, &set, pack_size, rng, mythic_rate))
    })
}

// ---------------------------------------------------------------------------
// Draft start
// ---------------------------------------------------------------------------

pub fn start_draft(conn: &Connection, room_id: &str, input: &Value) -> ApiResult<Value> {
    let mut room = load_room(conn, room_id)?;
    let actor = input
        .get("actor")
        .and_then(Value::as_str)
        .unwrap_or(&room.owner)
        .to_string();
    require_owner(&room, &actor)?;
    if room.drafting {
        return Err(ApiError::bad_request("already_drafting", "Already drafting."));
    }
    let mode_raw = input.get("mode").and_then(Value::as_str).unwrap_or("booster");
    let mode = DraftMode::parse(mode_raw)
        .ok_or_else(|| ApiError::bad_request("invalid_mode", format!("Unknown draft mode '{mode_raw}'.")))?;
    let members_list = players(conn, room_id)?;
    let bots_present = members_list.iter().any(|m| m.is_bot);
    if bots_present && (mode.bots_refused() || matches!(mode, DraftMode::TeamSealed | DraftMode::TeamDraft | DraftMode::SilentAuction)) {
        return Err(ApiError::bad_request(
            "bots_not_supported",
            format!("Bots are not supported for {}.", mode.log_type()),
        ));
    }
    if members_list.len() < 2 {
        return Err(ApiError::bad_request(
            "not_enough_players",
            "Can't start draft: Not enough players (min. 2 including bots).",
        ));
    }
    let custom_boosters_nonempty = room.custom_boosters.iter().any(|s| !s.is_empty());
    if custom_boosters_nonempty
        && room.custom_boosters.len() != room.boosters_per_player.max(1) as usize
    {
        return Err(ApiError::bad_request(
            "invalid_custom_boosters",
            "Invalid 'customBoosters' parameter.",
        ));
    }
    let seed = input.get("seed").and_then(Value::as_u64).unwrap_or_else(|| now_ms() as u64);
    let mut rng = Rng::new(seed ^ (room_id.bytes().map(|b| b as u64).sum::<u64>()));
    let card_map: HashMap<String, Card> = card_lookup(
        conn,
        if room.use_custom_card_list {
            room.custom_card_list.as_ref()
        } else {
            None
        },
    )?;
    let initial_boosters_per_player = input
        .get("boosters")
        .and_then(Value::as_u64)
        .map(|v| v as i64)
        .unwrap_or(room.boosters_per_player);
    let mut gen = pack_generator(conn, &room, &card_map);

    let mut seats: Vec<Value> = Vec::new();
    let mut players_state = Map::new();
    let mut seat_meta: Vec<(String, String, bool)> = Vec::new();
    for m in &members_list {
        seat_meta.push((m.user_id.clone(), m.user_name.clone(), m.is_bot));
        seats.push(json!(m.user_id));
        players_state.insert(
            m.user_id.clone(),
            json!({
                "user_id": m.user_id,
                "user_name": m.user_name,
                "is_bot": m.is_bot,
                "pack": Value::Null,
                "incoming": [],
                "queued": [],
                "pool": [],
                "picks": [],
                "picked_colors": {"W":0,"U":0,"B":0,"R":0,"G":0},
                "pick_number": 0,
                "timer": room.max_timer,
                "replaced": false,
            }),
        );
    }
    let seats_n = seat_meta.len();
    let mut state = json!({
        "mode": mode.key(),
        "type": mode.log_type(),
        "finished": false,
        "paused": false,
        "round": 0,
        "turn": if seats_n > 0 { json!(seat_meta[0].0.clone()) } else { Value::Null },
        "seats": seats,
        "players": players_state,
        "seed": seed,
        "initial_boosters": [],
        "extra": {},
    });
    let mut finish_immediately = false;

    match mode {
        DraftMode::Jumpstart => {
            let fixture: Value = serde_json::from_str(FIXTURE_JUMPSTART)
                .map_err(|e| ApiError::new(500, "fixture_error", e.to_string()))?;
            let packets = fixture
                .get("packets")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if packets.is_empty() {
                return Err(ApiError::bad_request("invalid_set", "Invalid Jumpstart set."));
            }
            let packets_per_player = input
                .get("packets")
                .and_then(Value::as_u64)
                .unwrap_or(2) as usize;
            let mut order: Vec<usize> = (0..packets.len()).collect();
            rng.shuffle(&mut order);
            let mut cursor = 0usize;
            for (idx, (uid, _, _)) in seat_meta.iter().enumerate() {
                let mut cards_got: Vec<String> = Vec::new();
                let mut packet_names: Vec<String> = Vec::new();
                for _ in 0..packets_per_player {
                    let packet = &packets[order[cursor % order.len()]];
                    cursor += 1;
                    if let Some(name) = packet.get("name").and_then(Value::as_str) {
                        packet_names.push(name.to_string());
                    }
                    if let Some(ids) = packet.get("cards").and_then(Value::as_array) {
                        for id in ids {
                            if let Some(cid) = id.as_str() {
                                cards_got.push(cid.to_string());
                            }
                        }
                    }
                }
                state["players"][uid]["pool"] = json!(cards_got);
                let _ = idx;
                state["extra"]["packets"][uid] = json!(packet_names);
            }
            state["extra"]["jumpstartSet"] = fixture.get("set").cloned().unwrap_or(json!("fixture-jumpstart"));
            state["finished"] = json!(true);
            finish_immediately = true;
        }
        DraftMode::Booster | DraftMode::Sealed | DraftMode::TeamDraft => {
            let bpp = initial_boosters_per_player.max(1) as usize;
            let mut packs: Vec<Vec<String>> = Vec::new();
            for round in 0..bpp {
                for _ in 0..seats_n {
                    let pack = gen(round, None, 0, &mut rng)?;
                    if pack.is_empty() {
                        return Err(ApiError::bad_request(
                            "no_cards",
                            "No cards available to generate a booster.",
                        ));
                    }
                    packs.push(pack);
                }
            }
            state["initial_boosters"] = json!(packs);
            state["round"] = json!(0);
            state["extra"]["numRounds"] = json!(bpp);
            state["extra"]["direction"] = json!(1);
            if mode == DraftMode::TeamDraft {
                state["teamDraft"] = json!(true);
                let mut teams: Map<String, Value> = Map::new();
                let mut team_of: Map<String, Value> = Map::new();
                for (i, (uid, _, _)) in seat_meta.iter().enumerate() {
                    let team = (i / 2).to_string();
                    team_of.insert(uid.clone(), json!(team));
                    teams.entry(team.clone()).or_insert_with(|| json!([]));
                    if let Some(arr) = teams.get_mut(&team).and_then(Value::as_array_mut) {
                        arr.push(json!(uid));
                    }
                }
                state["extra"]["teamPools"] = json!({});
                state["extra"]["teamOf"] = Value::Object(team_of);
            }
            for (r, pack) in packs.iter().enumerate() {
                let seat_idx = r % seats_n;
                let uid = &seat_meta[seat_idx].0;
                if let Some(q) = state["players"][uid]["queued"].as_array_mut() {
                    q.push(json!(pack));
                }
            }
            // Deal first pack per seat into pack slot.
            for (uid, _, _) in &seat_meta {
                let queued = state["players"][uid]["queued"].as_array_mut().unwrap();
                if !queued.is_empty() {
                    let first = queued.remove(0);
                    state["players"][uid]["pack"] = first;
                }
            }
        }
        DraftMode::Grid => {
            let grid_count = input.get("boosters").and_then(Value::as_u64).unwrap_or(9) as usize;
            let mut grids = Vec::new();
            for i in 0..grid_count.max(1) {
                let pack = gen(i, None, 9, &mut rng)?;
                grids.push(pack);
            }
            let first = grids.first().cloned().unwrap_or_default();
            state["extra"] = json!({
                "grids": grids,
                "gridIndex": 0,
                "currentGrid": first,
                "turnIndex": 0,
                "twoPicksPerGrid": input.get("twoPicksPerGrid").and_then(Value::as_bool).unwrap_or(false),
            });
            state["extra"]["turn"] = json!(seat_meta[0].0.clone());
        }
        DraftMode::Rochester => {
            let pack_count = input.get("boosters").and_then(Value::as_u64).unwrap_or(room.boosters_per_player.max(1) as u64) as usize;
            let mut packs = Vec::new();
            for i in 0..pack_count.max(1) {
                packs.push(gen(i, None, 0, &mut rng)?);
            }
            let first = packs.first().cloned().unwrap_or_default();
            state["extra"] = json!({
                "packs": packs,
                "packIndex": 0,
                "currentPack": first,
                "turnIndex": 0,
                "turn": seat_meta[0].0,
            });
        }
        DraftMode::Rotisserie => {
            let pack_count = (seats_n * room.boosters_per_player.max(1) as usize).max(1);
            let mut pool = Vec::new();
            for i in 0..pack_count {
                pool.extend(gen(i, None, 0, &mut rng)?);
            }
            state["extra"] = json!({
                "pool": pool,
                "turnIndex": 0,
                "direction": 1,
                "turn": seat_meta[0].0,
            });
        }
        DraftMode::Solomon => {
            let pack_count = input
                .get("boosters")
                .and_then(Value::as_u64)
                .unwrap_or(room.boosters_per_player.max(1) as u64) as usize;
            let mut packs = Vec::new();
            for i in 0..pack_count.max(1) {
                packs.push(gen(i, None, 0, &mut rng)?);
            }
            let first = packs.first().cloned().unwrap_or_default();
            state["extra"] = json!({
                "packs": packs,
                "packIndex": 0,
                "currentPack": first,
                "organizerIndex": 0,
                "piles": Value::Null,
                "choosing": false,
                "turn": seat_meta[0].0,
            });
        }
        DraftMode::Winston => {
            let pack_count = input.get("boosters").and_then(Value::as_u64).unwrap_or((seats_n * 3) as u64) as usize;
            let mut deck = Vec::new();
            for i in 0..pack_count.max(1) {
                deck.extend(gen(i, None, 0, &mut rng)?);
            }
            rng.shuffle(&mut deck);
            state["extra"] = json!({
                "deck": deck,
                "piles": [[], [], []],
                "turnIndex": 0,
                "turn": seat_meta[0].0,
            });
        }
        DraftMode::Winchester => {
            let pack_count = input.get("boosters").and_then(Value::as_u64).unwrap_or(3) as usize;
            let mut deck = Vec::new();
            for i in 0..pack_count.max(1) {
                deck.extend(gen(i, None, 9, &mut rng)?);
            }
            let mut piles: Vec<Vec<String>> = Vec::new();
            let per_pile = (deck.len() + 2) / 3;
            for chunk in deck.chunks(per_pile.max(1)).take(3) {
                piles.push(chunk.to_vec());
            }
            while piles.len() < 3 {
                piles.push(Vec::new());
            }
            state["extra"] = json!({
                "piles": piles,
                "turnIndex": 0,
                "turn": seat_meta[0].0,
            });
        }
        DraftMode::Housman => {
            let pack_count = input.get("boosters").and_then(Value::as_u64).unwrap_or((seats_n * 2) as u64) as usize;
            let mut deck = Vec::new();
            for i in 0..pack_count.max(1) {
                deck.extend(gen(i, None, 0, &mut rng)?);
            }
            rng.shuffle(&mut deck);
            let mut hands: Map<String, Value> = Map::new();
            for (uid, _, _) in &seat_meta {
                let mut hand = Vec::new();
                for _ in 0..4 {
                    if let Some(card) = deck.pop() {
                        hand.push(card);
                    }
                }
                hands.insert(uid.clone(), json!(hand));
            }
            let mut revealed = Vec::new();
            for _ in 0..4 {
                if let Some(card) = deck.pop() {
                    revealed.push(card);
                }
            }
            state["extra"] = json!({
                "deck": deck,
                "hands": hands,
                "revealed": revealed,
                "turnIndex": 0,
                "turn": seat_meta[0].0,
            });
        }
        DraftMode::Minesweeper => {
            let pack_count = input.get("boosters").and_then(Value::as_u64).unwrap_or(2) as usize;
            let mut deck = Vec::new();
            for i in 0..pack_count.max(1) {
                deck.extend(gen(i, None, 12, &mut rng)?);
            }
            let mut cells = Vec::new();
            for (i, cid) in deck.into_iter().take(16).enumerate() {
                cells.push(json!({
                    "card": cid,
                    "mine": (i % 5 == 4),
                    "revealed": false,
                    "taken": false,
                }));
            }
            state["extra"] = json!({
                "rows": 4,
                "cols": 4,
                "cells": cells,
                "turnIndex": 0,
                "minesHit": 0,
                "turn": seat_meta[0].0,
            });
        }
        DraftMode::SilentAuction => {
            let pack_count = input.get("boosters").and_then(Value::as_u64).unwrap_or((seats_n * room.boosters_per_player.max(1) as usize) as u64) as usize;
            let mut packs = Vec::new();
            for i in 0..pack_count.max(1) {
                packs.push(gen(i, None, 0, &mut rng)?);
            }
            let starting_funds = input.get("startingFunds").and_then(Value::as_u64).unwrap_or(100) as i64;
            let mut funds: Map<String, Value> = Map::new();
            for (uid, _, _) in &seat_meta {
                funds.insert(uid.clone(), json!(starting_funds));
            }
            let first = packs.first().cloned().unwrap_or_default();
            state["extra"] = json!({
                "packs": packs,
                "packIndex": 0,
                "currentPack": first,
                "funds": funds,
                "bids": {},
                "tiebreakOrder": seat_meta.iter().map(|(u, _, _)| json!(u)).collect::<Vec<_>>(),
                "startingFunds": starting_funds,
                "reservePrice": input.get("reservePrice").and_then(Value::as_u64).unwrap_or(0),
            });
        }
        DraftMode::TeamSealed => {
            let teams_arg = input
                .get("teams")
                .and_then(Value::as_str)
                .map(ToString::to_string);
            let mut teams: Vec<Vec<String>> = Vec::new();
            if let Some(raw) = teams_arg {
                for part in raw.split(';') {
                    let members: Vec<String> = part
                        .split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                    if !members.is_empty() {
                        teams.push(members);
                    }
                }
            } else {
                let mut iter = seat_meta.iter().map(|(u, _, _)| u.clone());
                while let Some(a) = iter.next() {
                    if let Some(b) = iter.next() {
                        teams.push(vec![a, b]);
                    } else {
                        teams.push(vec![a]);
                    }
                }
            }
            let mut seen = HashSet::new();
            for team in &teams {
                for uid in team {
                    if !seat_meta.iter().any(|(u, _, _)| u == uid) || !seen.insert(uid.clone()) {
                        return Err(ApiError::bad_request(
                            "invalid_teams",
                            "Teams must partition the room's players exactly once.",
                        ));
                    }
                }
            }
            if seen.len() != seat_meta.len() {
                return Err(ApiError::bad_request(
                    "invalid_teams",
                    "Teams must include every player exactly once.",
                ));
            }
            let packs_per_team = (room.boosters_per_player.max(1) as usize);
            let mut team_packs: Map<String, Value> = Map::new();
            let mut team_current: Map<String, Value> = Map::new();
            let mut team_pool: Map<String, Value> = Map::new();
            let mut pack_cursor = 0usize;
            for (ti, _) in teams.iter().enumerate() {
                let mut list = Vec::new();
                for _ in 0..packs_per_team {
                    list.push(json!(gen(pack_cursor, None, 0, &mut rng)?));
                    pack_cursor += 1;
                }
                let first = list.first().cloned().unwrap_or(Value::Null);
                team_packs.insert(ti.to_string(), json!(list));
                team_current.insert(ti.to_string(), first);
                team_pool.insert(ti.to_string(), json!([]));
            }
            state["extra"] = json!({
                "teams": teams,
                "teamPacks": team_packs,
                "teamCurrent": team_current,
                "teamPool": team_pool,
            });
        }
    }
    drop(gen);
    room.state_json = Some(state.to_string());
    room.mode = Some(mode.key().to_string());
    room.drafting = !finish_immediately;
    room.paused = false;
    room.draft_time = Some(now_ms());
    if mode == DraftMode::TeamDraft {
        room.team_draft = true;
    }
    save_room_options(conn, &room)?;
    logs::sync_room_log(conn, &room, &state)?;
    log_event(
        conn,
        room_id,
        "start_draft",
        Some(&actor),
        &json!({"mode": mode.key(), "type": mode.log_type(), "seatCount": seats_n}),
    );
    if finish_immediately {
        logs::finalize_room_log(conn, &room)?;
    } else {
        run_bot_chains_for_room(conn, room_id)?;
        if mode == DraftMode::Jumpstart {
            // already finished above
        }
        let room_after = load_room(conn, room_id)?;
        if room_after.drafting && matches!(mode, DraftMode::Booster | DraftMode::Sealed | DraftMode::TeamDraft) {
            let state_after: Value = serde_json::from_str(room_after.state_json.as_deref().unwrap_or("{}"))
                .unwrap_or(Value::Null);
            logs::sync_room_log(conn, &room_after, &state_after)?;
        }
    }
    let mut info = room_info(conn, room_id, Some(&actor))?;
    info["started"] = json!({"mode": mode.key(), "type": mode.log_type()});
    Ok(info)
}

// ---------------------------------------------------------------------------
// Picking and bot chain
// ---------------------------------------------------------------------------

fn next_turn_index(state: &Value, key: &str, step: i64, total: usize) -> usize {
    let current = state["extra"]
        .get(key)
        .or_else(|| state.get(key))
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let mut next = current + step;
    let total = total as i64;
    if next < 0 {
        next = (next % total + total) % total;
    } else if next >= total {
        next %= total;
    }
    next as usize
}

fn finish_draft_inner(conn: &Connection, room: &mut Room, state: &mut Value) -> ApiResult<()> {
    state["finished"] = json!(true);
    state["paused"] = json!(false);
    save_state(conn, room, state)?;
    logs::sync_room_log(conn, room, state)?;
    logs::finalize_room_log(conn, room)?;
    log_event(conn, &room.id, "draft_finished", None, &json!({"mode": room.mode}));
    Ok(())
}

fn advance_rounds(
    conn: &Connection,
    room: &mut Room,
    state: &mut Value,
    seat_ids: &[String],
) -> ApiResult<bool> {
    let done = |state: &Value| -> bool {
        seat_ids.iter().all(|uid| {
            let p = &state["players"][uid];
            let pack_empty = p.get("pack").map(|v| v.is_null()).unwrap_or(true);
            let incoming_empty = p
                .get("incoming")
                .and_then(Value::as_array)
                .map(|a| a.is_empty())
                .unwrap_or(true);
            pack_empty && incoming_empty
        })
    };
    if !done(state) {
        return Ok(false);
    }
    let has_queued = seat_ids.iter().any(|uid| {
        state["players"][uid]
            .get("queued")
            .and_then(Value::as_array)
            .map(|a| !a.is_empty())
            .unwrap_or(false)
    });
    if has_queued {
        let next_round = state.get("round").and_then(Value::as_i64).unwrap_or(0) + 1;
        state["round"] = json!(next_round);
        let direction = if next_round % 2 == 0 { 1 } else { -1 };
        if state["extra"].is_object() {
            state["extra"]["direction"] = json!(direction);
        }
        for uid in seat_ids {
            let queued = state["players"][uid]["queued"].as_array_mut().unwrap();
            if !queued.is_empty() {
                let first = queued.remove(0);
                state["players"][uid]["pack"] = first;
            }
            state["players"][uid]["pick_number"] = json!(0);
        }
        Ok(true)
    } else {
        finish_draft_inner(conn, room, state)?;
        Ok(true)
    }
}

fn apply_standard_pick(
    conn: &Connection,
    room: &mut Room,
    state: &mut Value,
    uid: &str,
    picked_indices: &[usize],
    burn_indices: &[usize],
    automatic: bool,
    card_map: &HashMap<String, Card>,
) -> ApiResult<()> {
    let seats = seat_ids(state);
    let seat_idx = seats
        .iter()
        .position(|s| s == uid)
        .ok_or_else(|| ApiError::bad_request("not_a_player", "User is not drafting in this room."))?;
    let mode = state["mode"].as_str().unwrap_or("booster").to_string();
    let pack_snapshot: Vec<String> = state["players"][uid]["pack"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).map(ToString::to_string).collect())
        .unwrap_or_default();
    if pack_snapshot.is_empty() {
        return Err(ApiError::bad_request("no_booster", "No booster available for this player."));
    }
    if picked_indices.is_empty() {
        return Err(ApiError::bad_request("bad_request", "No card index supplied."));
    }
    let mut unique: HashSet<usize> = HashSet::new();
    for idx in picked_indices {
        if *idx >= pack_snapshot.len() {
            return Err(ApiError::bad_request(
                "invalid_pick",
                format!("Pick index {idx} is out of range for pack of {}.", pack_snapshot.len()),
            ));
        }
        if !unique.insert(*idx) {
            return Err(ApiError::bad_request("invalid_pick", "Duplicate pick index."));
        }
    }
    let mut burned: Vec<usize> = Vec::new();
    for idx in burn_indices {
        if *idx >= pack_snapshot.len() {
            return Err(ApiError::bad_request("invalid_pick", "Burn index out of range."));
        }
        if !unique.insert(*idx) {
            return Err(ApiError::bad_request("invalid_pick", "Burn overlaps pick."));
        }
        burned.push(*idx);
    }
    let picked_cards: Vec<String> = picked_indices
        .iter()
        .map(|i| pack_snapshot[*i].clone())
        .collect();
    let mut remaining = pack_snapshot.clone();
    let mut remove_all: Vec<usize> = picked_indices.iter().chain(burned.iter()).copied().collect();
    remove_all.sort_unstable();
    remove_all.dedup();
    for idx in remove_all.into_iter().rev() {
        remaining.remove(idx);
    }
    let pick_number = state["players"][uid]["pick_number"].as_i64().unwrap_or(0) + 1;
    state["players"][uid]["pick_number"] = json!(pick_number);
    if let Some(pool) = state["players"][uid]["pool"].as_array_mut() {
        for cid in &picked_cards {
            pool.push(json!(cid));
        }
    }
    let card_for_color = picked_cards
        .first()
        .and_then(|cid| card_map.get(cid));
    if let Some(card) = card_for_color {
        flush_picked_colors(&mut state["players"][uid], card);
    }
    let pick_record = json!({
        "packNum": state["round"].as_i64().unwrap_or(0),
        "pickNum": pick_number,
        "pick": picked_indices,
        "burn": burned,
        "booster": pack_snapshot,
        "auto": automatic,
    });
    if let Some(picks) = state["players"][uid]["picks"].as_array_mut() {
        picks.push(pick_record);
    }
    if mode == "team_draft" {
        if let Some(team) = state["extra"]["teamOf"][uid].as_str().map(ToString::to_string) {
            let entry = &mut state["extra"]["teamPools"][&team];
            if entry.is_null() {
                *entry = json!([]);
            }
            if let Some(arr) = entry.as_array_mut() {
                for cid in &picked_cards {
                    arr.push(json!(cid));
                }
            }
        }
    }
    let keep_pack = mode == "sealed";
    if mode == "sealed" {
        if remaining.is_empty() {
            let queued = state["players"][uid]["queued"].as_array_mut().unwrap();
            if !queued.is_empty() {
                let next = queued.remove(0);
                state["players"][uid]["pack"] = next;
            } else {
                state["players"][uid]["pack"] = Value::Null;
            }
        } else {
            state["players"][uid]["pack"] = json!(remaining);
        }
    } else if keep_pack {
        state["players"][uid]["pack"] = json!(remaining);
    } else if remaining.is_empty() {
        state["players"][uid]["pack"] = Value::Null;
    } else {
        let direction = state["extra"]
            .get("direction")
            .and_then(Value::as_i64)
            .unwrap_or(if state["round"].as_i64().unwrap_or(0) % 2 == 0 { 1 } else { -1 });
        let next_idx = ((seat_idx as i64 + direction).rem_euclid(seats.len() as i64)) as usize;
        let recipient = &seats[next_idx];
        if let Some(incoming) = state["players"][recipient]["incoming"].as_array_mut() {
            incoming.push(json!(remaining));
        }
        state["players"][uid]["pack"] = Value::Null;
    }
    // Refill packs from incoming queues for the picker and any seat waiting.
    for sid in &seats {
        let pack_null = state["players"][sid]["pack"].is_null();
        if pack_null {
            let has_incoming = state["players"][sid]["incoming"]
                .as_array()
                .map(|a| !a.is_empty())
                .unwrap_or(false);
            if has_incoming {
                let first = state["players"][sid]["incoming"]
                    .as_array_mut()
                    .unwrap()
                    .remove(0);
                state["players"][sid]["pack"] = first;
            }
        }
    }
    let _ = conn;
    let _ = room;
    advance_rounds(conn, room, state, &seats)?;
    Ok(())
}

fn bot_auto_pick(
    conn: &Connection,
    room: &mut Room,
    state: &mut Value,
    uid: &str,
    card_map: &HashMap<String, Card>,
) -> ApiResult<bool> {
    let mode = state["mode"].as_str().unwrap_or("booster").to_string();
    if !matches!(mode.as_str(), "booster" | "sealed" | "team_draft") {
        return Ok(false);
    }
    let pack = state["players"][uid]["pack"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if pack.is_empty() {
        return Ok(false);
    }
    let cards: Vec<Card> = pack
        .iter()
        .filter_map(Value::as_str)
        .map(|cid| {
            card_map.get(cid).cloned().unwrap_or_else(|| Card {
                id: cid.to_string(),
                oracle_id: cid.to_string(),
                name: cid.to_string(),
                set: "unknown".into(),
                collector_number: "0".into(),
                rarity: "common".into(),
                mana_cost: String::new(),
                cmc: 0.0,
                colors: vec![],
                type_line: String::new(),
                subtypes: vec![],
                power: None,
                toughness: None,
                oracle_text: String::new(),
                rating: 0.0,
                mtgo_id: None,
                arena_id: None,
                is_custom: false,
            })
        })
        .collect();
    let picked_colors = state["players"][uid]["picked_colors"].clone();
    let (chosen, _scores) = local_bot_scores(&cards, &picked_colors);
    apply_standard_pick(conn, room, state, uid, &[chosen], &[], true, card_map)?;
    Ok(true)
}

pub fn run_bot_chains_for_room(conn: &Connection, room_id: &str) -> ApiResult<()> {
    let mut room = load_room(conn, room_id)?;
    let raw = match &room.state_json {
        Some(raw) => raw.clone(),
        None => return Ok(()),
    };
    let mut state: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
    if !state.is_object()
        || state.get("finished").and_then(Value::as_bool).unwrap_or(false)
        || !matches!(
            state.get("mode").and_then(Value::as_str).unwrap_or(""),
            "booster" | "sealed" | "team_draft"
        )
    {
        return Ok(());
    }
    let card_map: HashMap<String, Card> = card_lookup(
        conn,
        if room.use_custom_card_list {
            room.custom_card_list.as_ref()
        } else {
            None
        },
    )?;
    let seats = seat_ids(&state);
    let mut iterations = 0usize;
    let max_iterations = 20000usize;
    loop {
        iterations += 1;
        if iterations > max_iterations {
            break;
        }
        let mut progress = false;
        for uid in &seats {
            let is_bot = state["players"][uid]
                .get("is_bot")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let replaced = state["players"][uid]
                .get("replaced")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let active_bot = is_bot || replaced;
            if !active_bot {
                continue;
            }
            let has_pack = state["players"][uid]
                .get("pack")
                .and_then(Value::as_array)
                .map(|a| !a.is_empty())
                .unwrap_or(false);
            let finished = state.get("finished").and_then(Value::as_bool).unwrap_or(false);
            if has_pack && !finished {
                if bot_auto_pick(conn, &mut room, &mut state, uid, &card_map)? {
                    progress = true;
                    break;
                }
            }
        }
        if !progress {
            // If finished or no more bot work, also advance rounds for empty rounds.
            let finished = state.get("finished").and_then(Value::as_bool).unwrap_or(false);
            if !finished && seats.iter().all(|uid| state["players"][uid]["pack"].is_null()) {
                if advance_rounds(conn, &mut room, &mut state, &seats)? {
                    continue;
                }
            }
            break;
        }
    }
    let finished = state.get("finished").and_then(Value::as_bool).unwrap_or(false);
    room.state_json = Some(state.to_string());
    room.drafting = !finished;
    save_room_options(conn, &room)?;
    logs::sync_room_log(conn, &room, &state)?;
    if finished {
        logs::finalize_room_log(conn, &room)?;
    }
    Ok(())
}

pub fn pick_card(conn: &Connection, room_id: &str, input: &Value) -> ApiResult<Value> {
    let mut room = load_room(conn, room_id)?;
    let user = input
        .get("user")
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::bad_request("bad_request", "'user' is required."))?;
    if !room.drafting {
        return Err(ApiError::bad_request("not_drafting", "Not drafting."));
    }
    if room.paused {
        return Err(ApiError::bad_request("draft_paused", "Draft is paused."));
    }
    let member = require_member(conn, room_id, user)?;
    if member.role != "player" {
        return Err(ApiError::forbidden("Spectators cannot pick cards."));
    }
    if member.is_bot {
        return Err(ApiError::bad_request("bad_request", "Bots pick automatically."));
    }
    let raw = room.state_json.clone().unwrap_or_default();
    let mut state: Value = serde_json::from_str(&raw)
        .map_err(|e| ApiError::new(500, "state_error", e.to_string()))?;
    let mode = state["mode"].as_str().unwrap_or("booster").to_string();
    let card_map: HashMap<String, Card> = card_lookup(
        conn,
        if room.use_custom_card_list {
            room.custom_card_list.as_ref()
        } else {
            None
        },
    )?;
    let mut picked_indices: Vec<usize> = Vec::new();
    if let Some(arr) = input.get("pick").and_then(Value::as_array) {
        for v in arr {
            if let Some(i) = v.as_u64() {
                picked_indices.push(i as usize);
            }
        }
    } else if let Some(i) = input.get("index").and_then(Value::as_u64) {
        picked_indices.push(i as usize);
    }
    let mut burn_indices: Vec<usize> = Vec::new();
    if let Some(arr) = input.get("burn").and_then(Value::as_array) {
        for v in arr {
            if let Some(i) = v.as_u64() {
                burn_indices.push(i as usize);
            }
        }
    }
    if matches!(mode.as_str(), "booster" | "sealed" | "team_draft") {
        apply_standard_pick(
            conn,
            &mut room,
            &mut state,
            user,
            &picked_indices,
            &burn_indices,
            false,
            &card_map,
        )?;
    } else {
        apply_mode_pick(&mut room, &mut state, user, &picked_indices, &burn_indices, &card_map)?;
        if !state.get("finished").and_then(Value::as_bool).unwrap_or(false) {
            save_state(conn, &mut room, &state)?;
        }
    }
    let finished = state.get("finished").and_then(Value::as_bool).unwrap_or(false);
    if !finished && matches!(mode.as_str(), "booster" | "sealed" | "team_draft") {
        save_state(conn, &mut room, &state)?;
        logs::sync_room_log(conn, &room, &state)?;
        run_bot_chains_for_room(conn, room_id)?;
    } else if !finished {
        logs::sync_room_log(conn, &room, &state)?;
    } else {
        let mut room_after = load_room(conn, room_id)?;
        save_state(conn, &mut room_after, &state)?;
        logs::sync_room_log(conn, &room_after, &state)?;
        logs::finalize_room_log(conn, &room_after)?;
    }
    log_event(
        conn,
        room_id,
        "pick",
        Some(user),
        &json!({"pick": picked_indices, "burn": burn_indices}),
    );
    let mut info = room_info(conn, room_id, Some(user))?;
    info["picked"] = json!(picked_indices);
    Ok(info)
}

fn apply_mode_pick(
    room: &mut Room,
    state: &mut Value,
    uid: &str,
    picked_indices: &[usize],
    _burn_indices: &[usize],
    card_map: &HashMap<String, Card>,
) -> ApiResult<()> {
    let mode = state["mode"].as_str().unwrap_or("").to_string();
    let seats = seat_ids(state);
    let idx = picked_indices.first().copied().unwrap_or(0);
    match mode.as_str() {
        "grid" => {
            let turn = state["extra"]["turn"].as_str().unwrap_or("");
            if turn != uid {
                return Err(ApiError::bad_request("not_your_turn", "Not your turn."));
            }
            let grid = state["extra"]["currentGrid"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            if grid.is_empty() {
                return Err(ApiError::bad_request("no_booster", "No grid available."));
            }
            let two = state["extra"]["twoPicksPerGrid"].as_bool().unwrap_or(false);
            let take_count = if two { 2.min(grid.len()) } else { 1 };
            let mut chosen = Vec::new();
            for offset in 0..take_count {
                let index = (idx + offset) % grid.len();
                chosen.push(grid[index].as_str().unwrap_or("").to_string());
            }
            let remaining: Vec<String> = grid
                .iter()
                .enumerate()
                .filter(|(i, _)| !(0..take_count).any(|o| *i == (idx + o) % grid.len()))
                .filter_map(|(_, v)| v.as_str().map(ToString::to_string))
                .collect();
            let pick_number = state["players"][uid]["pick_number"].as_i64().unwrap_or(0) + 1;
            state["players"][uid]["pick_number"] = json!(pick_number);
            for cid in &chosen {
                state["players"][uid]["pool"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!(cid));
                if let Some(card) = card_map.get(cid) {
                    flush_picked_colors(&mut state["players"][uid], card);
                }
            }
            let pack_num = state["extra"]["gridIndex"].as_i64().unwrap_or(0);
            state["players"][uid]["picks"]
                .as_array_mut()
                .unwrap()
                .push(json!({
                    "packNum": pack_num,
                    "pickNum": pick_number,
                    "pick": picked_indices,
                    "burn": [],
                    "booster": grid,
                    "auto": false,
                }));
            if remaining.is_empty() {
                let gi = state["extra"]["gridIndex"].as_i64().unwrap_or(0) + 1;
                let grids = state["extra"]["grids"].as_array().cloned().unwrap_or_default();
                if (gi as usize) >= grids.len() {
                    state["finished"] = json!(true);
                } else {
                    state["extra"]["gridIndex"] = json!(gi);
                    state["extra"]["currentGrid"] = grids[gi as usize].clone();
                    state["players"][uid]["pick_number"] = json!(0);
                }
            } else {
                state["extra"]["currentGrid"] = json!(remaining);
            }
            let next = (state["extra"]["turnIndex"].as_i64().unwrap_or(0) + 1) as usize % seats.len();
            state["extra"]["turnIndex"] = json!(next);
            state["extra"]["turn"] = json!(seats[next]);
            state["turn"] = json!(seats[next]);
        }
        "rochester" => {
            let turn = state["extra"]["turn"].as_str().unwrap_or("");
            if turn != uid {
                return Err(ApiError::bad_request("not_your_turn", "Not your turn."));
            }
            let pack = state["extra"]["currentPack"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            if idx >= pack.len() {
                return Err(ApiError::bad_request("invalid_pick", "Pick index out of range."));
            }
            let cid = pack[idx].as_str().unwrap_or("").to_string();
            let mut remaining = pack.clone();
            remaining.remove(idx);
            let pick_number = state["players"][uid]["pick_number"].as_i64().unwrap_or(0) + 1;
            state["players"][uid]["pick_number"] = json!(pick_number);
            state["players"][uid]["pool"]
                .as_array_mut()
                .unwrap()
                .push(json!(cid));
            if let Some(card) = card_map.get(&cid) {
                flush_picked_colors(&mut state["players"][uid], card);
            }
            let pack_num = state["extra"]["packIndex"].as_i64().unwrap_or(0);
            state["players"][uid]["picks"]
                .as_array_mut()
                .unwrap()
                .push(json!({
                    "packNum": pack_num,
                    "pickNum": pick_number,
                    "pick": [idx],
                    "burn": [],
                    "booster": pack,
                    "auto": false,
                }));
            if remaining.is_empty() {
                let pi = state["extra"]["packIndex"].as_i64().unwrap_or(0) + 1;
                let packs = state["extra"]["packs"].as_array().cloned().unwrap_or_default();
                if (pi as usize) >= packs.len() {
                    state["finished"] = json!(true);
                } else {
                    state["extra"]["packIndex"] = json!(pi);
                    state["extra"]["currentPack"] = packs[pi as usize].clone();
                    for s in &seats {
                        state["players"][s]["pick_number"] = json!(0);
                    }
                }
            } else {
                state["extra"]["currentPack"] = json!(remaining);
            }
            let next = (state["extra"]["turnIndex"].as_i64().unwrap_or(0) + 1) as usize % seats.len();
            state["extra"]["turnIndex"] = json!(next);
            state["extra"]["turn"] = json!(seats[next]);
            state["turn"] = json!(seats[next]);
        }
        "rotisserie" => {
            let turn = state["extra"]["turn"].as_str().unwrap_or("");
            if turn != uid {
                return Err(ApiError::bad_request("not_your_turn", "Not your turn."));
            }
            let pool = state["extra"]["pool"].as_array().cloned().unwrap_or_default();
            if idx >= pool.len() {
                return Err(ApiError::bad_request("invalid_pick", "Pick index out of range."));
            }
            let cid = pool[idx].as_str().unwrap_or("").to_string();
            let mut remaining = pool.clone();
            remaining.remove(idx);
            let pick_number = state["players"][uid]["pick_number"].as_i64().unwrap_or(0) + 1;
            state["players"][uid]["pick_number"] = json!(pick_number);
            state["players"][uid]["pool"]
                .as_array_mut()
                .unwrap()
                .push(json!(cid));
            if let Some(card) = card_map.get(&cid) {
                flush_picked_colors(&mut state["players"][uid], card);
            }
            state["players"][uid]["picks"]
                .as_array_mut()
                .unwrap()
                .push(json!({
                    "packNum": 0,
                    "pickNum": pick_number,
                    "pick": [idx],
                    "burn": [],
                    "booster": pool,
                    "auto": false,
                }));
            state["extra"]["pool"] = json!(remaining);
            if remaining.is_empty() {
                state["finished"] = json!(true);
            } else {
                let total = seats.len() as i64;
                let cur = state["extra"]["turnIndex"].as_i64().unwrap_or(0);
                let dir = state["extra"]["direction"].as_i64().unwrap_or(1);
                let mut next = cur + dir;
                if next >= total {
                    next = total - 1;
                    state["extra"]["direction"] = json!(-1);
                } else if next < 0 {
                    next = 0;
                    state["extra"]["direction"] = json!(1);
                }
                state["extra"]["turnIndex"] = json!(next);
                state["extra"]["turn"] = json!(seats[next as usize]);
                state["turn"] = json!(seats[next as usize]);
            }
        }
        _ => {
            let _ = room;
            return Err(ApiError::bad_request(
                "unsupported_action",
                format!("Mode '{mode}' requires a draft-action."),
            ));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Generic action endpoint for non-standard formats
// ---------------------------------------------------------------------------

pub fn draft_action(conn: &Connection, room_id: &str, input: &Value) -> ApiResult<Value> {
    let mut room = load_room(conn, room_id)?;
    let user = input
        .get("user")
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::bad_request("bad_request", "'user' is required."))?;
    let action = input.get("action").and_then(Value::as_str).unwrap_or("");
    let args = input.get("args").cloned().unwrap_or_else(|| json!({}));
    if !room.drafting {
        return Err(ApiError::bad_request("not_drafting", "Not drafting."));
    }
    if room.paused {
        return Err(ApiError::bad_request("draft_paused", "Draft is paused."));
    }
    let m = require_member(conn, room_id, user)?;
    if m.role != "player" {
        return Err(ApiError::forbidden("Spectators cannot perform draft actions."));
    }
    let mut state: Value = serde_json::from_str(room.state_json.as_deref().unwrap_or("{}"))
        .map_err(|e| ApiError::new(500, "state_error", e.to_string()))?;
    let mode = state["mode"].as_str().unwrap_or("").to_string();
    let seats = seat_ids(&state);
    let card_map: HashMap<String, Card> = card_lookup(conn, None)?;
    let mut finished = false;
    match (mode.as_str(), action) {
        ("solomon", "organize") => {
            let turn = state["extra"]["turn"].as_str().unwrap_or("");
            if turn != user {
                return Err(ApiError::bad_request("not_your_turn", "Not your turn."));
            }
            let pack = state["extra"]["currentPack"].as_array().cloned().unwrap_or_default();
            let piles = args.get("piles").ok_or_else(|| ApiError::bad_request("bad_request", "piles required."))?;
            let p0 = piles.get(0).and_then(Value::as_array).ok_or_else(|| ApiError::bad_request("invalid_piles", "Invalid piles."))?;
            let p1 = piles.get(1).and_then(Value::as_array).ok_or_else(|| ApiError::bad_request("invalid_piles", "Invalid piles."))?;
            let mut all = Vec::new();
            for v in p0.iter().chain(p1.iter()) {
                all.push(v.as_str().unwrap_or("").to_string());
            }
            let pack_ids: Vec<String> = pack.iter().filter_map(Value::as_str).map(ToString::to_string).collect();
            let mut sorted_all = all.clone();
            let mut sorted_pack = pack_ids.clone();
            sorted_all.sort();
            sorted_pack.sort();
            if sorted_all != sorted_pack {
                return Err(ApiError::bad_request("invalid_piles", "Piles must partition the pack."));
            }
            state["extra"]["piles"] = json!([p0, p1]);
            state["extra"]["choosing"] = json!(true);
            let next = (state["extra"]["organizerIndex"].as_i64().unwrap_or(0) + 1) as usize % seats.len();
            state["extra"]["chooserIndex"] = json!(next);
            state["extra"]["turn"] = json!(seats[next]);
        }
        ("solomon", "pick") => {
            if !state["extra"]["choosing"].as_bool().unwrap_or(false) {
                return Err(ApiError::bad_request("bad_request", "No piles to choose from."));
            }
            let chooser_idx = state["extra"]["chooserIndex"].as_i64().unwrap_or(0) as usize;
            if seats.get(chooser_idx) != Some(&user.to_string()) {
                return Err(ApiError::bad_request("not_your_turn", "Not your turn."));
            }
            let pile_idx = args.get("pile").and_then(Value::as_u64).unwrap_or(0) as usize;
            if pile_idx > 1 {
                return Err(ApiError::bad_request("invalid_pile", "Invalid pile index."));
            }
            let piles = state["extra"]["piles"].as_array().cloned().unwrap_or_default();
            let chosen = piles[pile_idx].as_array().cloned().unwrap_or_default();
            let other = piles[1 - pile_idx].as_array().cloned().unwrap_or_default();
            let organizer = seats[state["extra"]["organizerIndex"].as_i64().unwrap_or(0) as usize].clone();
            for v in chosen {
                state["players"][user]["pool"].as_array_mut().unwrap().push(v);
            }
            for v in other {
                state["players"][&organizer]["pool"].as_array_mut().unwrap().push(v);
            }
            state["extra"]["choosing"] = json!(false);
            state["extra"]["piles"] = Value::Null;
            let pi = state["extra"]["packIndex"].as_i64().unwrap_or(0) + 1;
            let packs = state["extra"]["packs"].as_array().cloned().unwrap_or_default();
            if (pi as usize) >= packs.len() {
                finished = true;
            } else {
                state["extra"]["packIndex"] = json!(pi);
                state["extra"]["currentPack"] = packs[pi as usize].clone();
                let next_org = (state["extra"]["organizerIndex"].as_i64().unwrap_or(0) + 1) as usize % seats.len();
                state["extra"]["organizerIndex"] = json!(next_org);
                state["extra"]["turn"] = json!(seats[next_org]);
            }
        }
        ("winston", "take") | ("winston", "skip") => {
            let turn = state["extra"]["turn"].as_str().unwrap_or("");
            if turn != user {
                return Err(ApiError::bad_request("not_your_turn", "Not your turn."));
            }
            let pile_idx = args.get("pile").and_then(Value::as_u64).unwrap_or(0) as usize;
            if pile_idx > 2 {
                return Err(ApiError::bad_request("invalid_pile", "Pile must be 0, 1 or 2."));
            }
            let deck_empty = state["extra"]["deck"].as_array().map(|a| a.is_empty()).unwrap_or(true);
            if action == "take" {
                let pile = state["extra"]["piles"][pile_idx].as_array_mut().unwrap();
                if pile.is_empty() {
                    return Err(ApiError::bad_request("empty_pile", "Pile is empty."));
                }
                let cid = pile.pop().unwrap();
                state["players"][user]["pool"].as_array_mut().unwrap().push(cid);
            } else {
                if deck_empty {
                    return Err(ApiError::bad_request("empty_deck", "Deck is empty."));
                }
                let cid = state["extra"]["deck"].as_array_mut().unwrap().pop().unwrap();
                state["extra"]["piles"][pile_idx].as_array_mut().unwrap().push(cid);
            }
            let deck_empty_now = state["extra"]["deck"].as_array().map(|a| a.is_empty()).unwrap_or(true);
            let piles_empty = state["extra"]["piles"]
                .as_array()
                .map(|a| a.iter().all(|p| p.as_array().map(|x| x.is_empty()).unwrap_or(true)))
                .unwrap_or(true);
            if deck_empty_now && piles_empty {
                finished = true;
            } else {
                let next = (state["extra"]["turnIndex"].as_i64().unwrap_or(0) + 1) as usize % seats.len();
                state["extra"]["turnIndex"] = json!(next);
                state["extra"]["turn"] = json!(seats[next]);
                state["turn"] = json!(seats[next]);
            }
        }
        ("winchester", "pick") => {
            let turn = state["extra"]["turn"].as_str().unwrap_or("");
            if turn != user {
                return Err(ApiError::bad_request("not_your_turn", "Not your turn."));
            }
            let pile_idx = args.get("pile").and_then(Value::as_u64).unwrap_or(0) as usize;
            let piles = state["extra"]["piles"].as_array().cloned().unwrap_or_default();
            if pile_idx >= piles.len() || piles[pile_idx].as_array().map(|a| a.is_empty()).unwrap_or(true) {
                return Err(ApiError::bad_request("empty_pile", "Invalid or empty pile."));
            }
            let chosen = piles[pile_idx].as_array().cloned().unwrap_or_default();
            for cid in &chosen {
                state["players"][user]["pool"].as_array_mut().unwrap().push(cid.clone());
            }
            let remaining_piles: Vec<Value> = piles
                .into_iter()
                .enumerate()
                .filter(|(i, _)| *i != pile_idx)
                .map(|(_, p)| p)
                .collect();
            let non_empty: Vec<Value> = remaining_piles
                .into_iter()
                .filter(|p| p.as_array().map(|a| !a.is_empty()).unwrap_or(false))
                .collect();
            if non_empty.is_empty() {
                finished = true;
            } else if non_empty.len() == 1 {
                // Last pile is taken by the next player.
                let next = (state["extra"]["turnIndex"].as_i64().unwrap_or(0) + 1) as usize % seats.len();
                let last = non_empty[0].as_array().cloned().unwrap_or_default();
                for cid in last {
                    let next_user = seats[next].clone();
                    state["players"][&next_user]["pool"]
                        .as_array_mut()
                        .unwrap()
                        .push(cid);
                }
                state["extra"]["piles"] = json!([[], [], []]);
                finished = true;
            } else {
                let mut combined = Vec::new();
                for p in non_empty {
                    if let Some(arr) = p.as_array() {
                        combined.extend(arr.clone());
                    }
                }
                state["extra"]["piles"] = json!([combined, [], []]);
                let next = (state["extra"]["turnIndex"].as_i64().unwrap_or(0) + 1) as usize % seats.len();
                state["extra"]["turnIndex"] = json!(next);
                state["extra"]["turn"] = json!(seats[next]);
                state["turn"] = json!(seats[next]);
            }
        }
        ("housman", "pick") => {
            let turn = state["extra"]["turn"].as_str().unwrap_or("");
            if turn != user {
                return Err(ApiError::bad_request("not_your_turn", "Not your turn."));
            }
            let hand_idx = args.get("handIndex").and_then(Value::as_u64).unwrap_or(0) as usize;
            let rev_idx = args.get("revealedIndex").and_then(Value::as_u64).unwrap_or(0) as usize;
            let hand_len = state["extra"]["hands"][user].as_array().map(|a| a.len()).unwrap_or(0);
            let rev_len = state["extra"]["revealed"].as_array().map(|a| a.len()).unwrap_or(0);
            if hand_idx >= hand_len || rev_idx >= rev_len {
                return Err(ApiError::bad_request("invalid_pick", "Hand or revealed index out of range."));
            }
            let revealed_card = state["extra"]["revealed"][rev_idx].clone();
            let hand_card = state["extra"]["hands"][user][hand_idx].clone();
            state["extra"]["revealed"][rev_idx] = hand_card;
            state["extra"]["hands"][user][hand_idx] = Value::Null;
            state["players"][user]["pool"]
                .as_array_mut()
                .unwrap()
                .push(revealed_card);
            if let Some(deck) = state["extra"]["deck"].as_array_mut() {
                if !deck.is_empty() {
                    let new_card = deck.pop().unwrap();
                    state["extra"]["hands"][user][hand_idx] = new_card;
                } else {
                    state["extra"]["hands"][user].as_array_mut().unwrap().remove(hand_idx);
                }
            }
            let deck_empty = state["extra"]["deck"].as_array().map(|a| a.is_empty()).unwrap_or(true);
            let hands_empty = state["extra"]["hands"]
                .as_object()
                .map(|o| o.values().all(|h| h.as_array().map(|a| a.is_empty()).unwrap_or(true)))
                .unwrap_or(true);
            if deck_empty && hands_empty {
                finished = true;
            } else {
                let next = (state["extra"]["turnIndex"].as_i64().unwrap_or(0) + 1) as usize % seats.len();
                state["extra"]["turnIndex"] = json!(next);
                state["extra"]["turn"] = json!(seats[next]);
                state["turn"] = json!(seats[next]);
            }
        }
        ("minesweeper", "pick") => {
            let turn = state["extra"]["turn"].as_str().unwrap_or("");
            if turn != user {
                return Err(ApiError::bad_request("not_your_turn", "Not your turn."));
            }
            let row = args.get("row").and_then(Value::as_u64).unwrap_or(0) as usize;
            let col = args.get("col").and_then(Value::as_u64).unwrap_or(0) as usize;
            let rows = state["extra"]["rows"].as_u64().unwrap_or(4) as usize;
            let cols = state["extra"]["cols"].as_u64().unwrap_or(4) as usize;
            if row >= rows || col >= cols {
                return Err(ApiError::bad_request("invalid_cell", "Cell out of range."));
            }
            let cell_idx = row * cols + col;
            if state["extra"]["cells"][cell_idx]["revealed"].as_bool().unwrap_or(false) {
                return Err(ApiError::bad_request("cell_revealed", "Cell already revealed."));
            }
            state["extra"]["cells"][cell_idx]["revealed"] = json!(true);
            if state["extra"]["cells"][cell_idx]["mine"].as_bool().unwrap_or(false) {
                state["extra"]["cells"][cell_idx]["taken"] = json!(false);
                let hits = state["extra"]["minesHit"].as_i64().unwrap_or(0) + 1;
                state["extra"]["minesHit"] = json!(hits);
            } else {
                state["extra"]["cells"][cell_idx]["taken"] = json!(true);
                let cid_opt = state["extra"]["cells"][cell_idx]["card"]
                    .as_str()
                    .map(ToString::to_string);
                if let Some(cid) = cid_opt {
                    state["players"][user]["pool"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!(cid));
                    if let Some(card) = card_map.get(&cid) {
                        flush_picked_colors(&mut state["players"][user], card);
                    }
                }
            }
            let all_revealed = state["extra"]["cells"]
                .as_array()
                .map(|a| a.iter().all(|c| c["revealed"].as_bool().unwrap_or(false)))
                .unwrap_or(true);
            if all_revealed {
                finished = true;
            } else {
                let next = (state["extra"]["turnIndex"].as_i64().unwrap_or(0) + 1) as usize % seats.len();
                state["extra"]["turnIndex"] = json!(next);
                state["extra"]["turn"] = json!(seats[next]);
                state["turn"] = json!(seats[next]);
            }
        }
        ("silent_auction", "bid") => {
            let bids = args
                .get("bids")
                .and_then(Value::as_object)
                .ok_or_else(|| ApiError::bad_request("bad_request", "bids object required."))?;
            let pack = state["extra"]["currentPack"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            let funds = state["extra"]["funds"][user].as_i64().unwrap_or(0);
            let mut total_bid = 0i64;
            for (card_id, amount) in bids {
                let amount = amount.as_i64().unwrap_or(0);
                if amount < 0 {
                    return Err(ApiError::bad_request("invalid_bid", "Bid must be non-negative."));
                }
                if !pack.iter().any(|v| v.as_str() == Some(card_id.as_str())) {
                    return Err(ApiError::bad_request(
                        "invalid_bid",
                        format!("Card '{card_id}' is not in the current pack."),
                    ));
                }
                total_bid += amount;
            }
            if total_bid > funds {
                return Err(ApiError::bad_request(
                    "insufficient_funds",
                    "Total bids exceed remaining funds.",
                ));
            }
            state["extra"]["bids"][user] = json!(bids);
            let all_bid = seats.iter().all(|s| !state["extra"]["bids"].get(s).map(Value::is_null).unwrap_or(true));
            if all_bid {
                let reserve = state["extra"]["reservePrice"].as_i64().unwrap_or(0);
                let tiebreak: Vec<String> = state["extra"]["tiebreakOrder"]
                    .as_array()
                    .map(|a| a.iter().filter_map(Value::as_str).map(ToString::to_string).collect())
                    .unwrap_or_else(|| seats.clone());
                let mut winners: Vec<(String, String, i64)> = Vec::new();
                for card in &pack {
                    let cid = card.as_str().unwrap_or("");
                    let mut best: Option<(String, i64, usize)> = None;
                    for (rank, bidder) in tiebreak.iter().enumerate() {
                        if let Some(amount) = state["extra"]["bids"][bidder].get(cid).and_then(Value::as_i64) {
                            if amount >= reserve {
                                match &best {
                                    Some((_, best_amt, best_rank)) => {
                                        if amount > *best_amt || (amount == *best_amt && rank < *best_rank) {
                                            best = Some((bidder.clone(), amount, rank));
                                        }
                                    }
                                    None => best = Some((bidder.clone(), amount, rank)),
                                }
                            }
                        }
                    }
                    if let Some((bidder, amount, _)) = best {
                        if amount > 0 {
                            winners.push((cid.to_string(), bidder, amount));
                        }
                    }
                }
                for (cid, bidder, amount) in winners {
                    let f = state["extra"]["funds"][&bidder].as_i64().unwrap_or(0);
                    state["extra"]["funds"][&bidder] = json!(f - amount);
                    state["players"][&bidder]["pool"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!(cid));
                }
                state["extra"]["bids"] = json!({});
                let pi = state["extra"]["packIndex"].as_i64().unwrap_or(0) + 1;
                let packs = state["extra"]["packs"].as_array().cloned().unwrap_or_default();
                if (pi as usize) >= packs.len() {
                    finished = true;
                } else {
                    state["extra"]["packIndex"] = json!(pi);
                    state["extra"]["currentPack"] = packs[pi as usize].clone();
                }
            }
        }
        ("team_sealed", "pick") => {
            let teams = state["extra"]["teams"].as_array().cloned().unwrap_or_default();
            let mut team_idx: Option<usize> = None;
            for (i, team) in teams.iter().enumerate() {
                if team.as_array().map(|a| a.iter().any(|v| v.as_str() == Some(user))).unwrap_or(false) {
                    team_idx = Some(i);
                    break;
                }
            }
            let team_idx = team_idx.ok_or_else(|| ApiError::bad_request("not_a_player", "User is not on a team."))?;
            let key = team_idx.to_string();
            let picked_indices: Vec<usize> = args
                .get("index")
                .and_then(Value::as_u64)
                .map(|v| vec![v as usize])
                .unwrap_or_default();
            let pack = state["extra"]["teamCurrent"][&key]
                .as_array()
                .cloned()
                .unwrap_or_default();
            if pack.is_empty() {
                finished = true;
            } else {
                let idx = picked_indices.first().copied().unwrap_or(0);
                if idx >= pack.len() {
                    return Err(ApiError::bad_request("invalid_pick", "Pick index out of range."));
                }
                let cid = pack[idx].as_str().unwrap_or("").to_string();
                let mut remaining = pack.clone();
                remaining.remove(idx);
                state["players"][user]["pool"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!(cid));
                state["extra"]["teamPool"][&key]
                    .as_array_mut()
                    .unwrap()
                    .push(json!(cid));
                if remaining.is_empty() {
                    let list = state["extra"]["teamPacks"][&key].as_array_mut().unwrap();
                    if !list.is_empty() {
                        list.remove(0);
                    }
                    if list.is_empty() {
                        state["extra"]["teamCurrent"][&key] = Value::Null;
                    } else {
                        state["extra"]["teamCurrent"][&key] = list[0].clone();
                    }
                } else {
                    state["extra"]["teamCurrent"][&key] = json!(remaining);
                }
                let all_done = teams.iter().enumerate().all(|(i, _)| {
                    state["extra"]["teamPacks"][&i.to_string()]
                        .as_array()
                        .map(|a| a.is_empty())
                        .unwrap_or(true)
                });
                if all_done {
                    finished = true;
                }
            }
        }
        _ => {
            return Err(ApiError::bad_request(
                "unsupported_action",
                format!("Unknown action '{action}' for mode '{mode}'."),
            ))
        }
    }
    if finished {
        state["finished"] = json!(true);
        save_state(conn, &mut room, &state)?;
        logs::sync_room_log(conn, &room, &state)?;
        logs::finalize_room_log(conn, &room)?;
    } else {
        save_state(conn, &mut room, &state)?;
        logs::sync_room_log(conn, &room, &state)?;
    }
    log_event(conn, room_id, "draft_action", Some(user), &json!({"action": action}));
    let mut info = room_info(conn, room_id, Some(user))?;
    info["action"] = json!(action);
    Ok(info)
}

pub fn suggest(conn: &Connection, room_id: &str, user: &str) -> ApiResult<Value> {
    let room = load_room(conn, room_id)?;
    if room.disable_bot_suggestions {
        return Err(ApiError::forbidden("Bot suggestions are disabled for this room."));
    }
    if !room.drafting {
        return Err(ApiError::bad_request("not_drafting", "Not drafting."));
    }
    let state: Value = serde_json::from_str(room.state_json.as_deref().unwrap_or("{}"))
        .map_err(|e| ApiError::new(500, "state_error", e.to_string()))?;
    let member = require_member(conn, room_id, user)?;
    if member.role != "player" || member.is_bot {
        return Err(ApiError::forbidden("Only human player seats can receive suggestions."));
    }
    let pack_ids: Vec<String> = state["players"][user]["pack"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).map(ToString::to_string).collect())
        .unwrap_or_default();
    if pack_ids.is_empty() {
        return Err(ApiError::bad_request("no_booster", "No booster available."));
    }
    let card_map = card_lookup(conn, if room.use_custom_card_list { room.custom_card_list.as_ref() } else { None })?;
    let cards: Vec<Card> = pack_ids
        .iter()
        .map(|id| card_map.get(id).cloned().unwrap_or_else(|| Card {
            id: id.clone(),
            oracle_id: id.clone(),
            name: id.clone(),
            set: "unknown".into(),
            collector_number: "0".into(),
            rarity: "common".into(),
            mana_cost: String::new(),
            cmc: 0.0,
            colors: vec![],
            type_line: String::new(),
            subtypes: vec![],
            power: None,
            toughness: None,
            oracle_text: String::new(),
            rating: 0.0,
            mtgo_id: None,
            arena_id: None,
            is_custom: false,
        }))
        .collect();
    let picked_colors = state["players"][user]["picked_colors"].clone();
    let (chosen, scores) = local_bot_scores(&cards, &picked_colors);
    Ok(json!({
        "room": room_id,
        "user": user,
        "recipient": user,
        "pickNumber": state["players"][user]["pick_number"].as_i64().unwrap_or(0) + 1,
        "cards": pack_ids,
        "chosenOption": chosen,
        "scores": scores,
        "botSource": "local_simple_bot",
        "externalServices": false,
    }))
}

// ---------------------------------------------------------------------------
// Request takeover / social helpers used from HTTP/CLI
// ---------------------------------------------------------------------------
pub fn room_log_state(conn: &Connection, room_id: &str) -> ApiResult<(Room, Value)> {
    let room = load_room(conn, room_id)?;
    let state: Value = room
        .state_json
        .as_ref()
        .map(|raw| serde_json::from_str(raw).unwrap_or(Value::Null))
        .unwrap_or(Value::Null);
    Ok((room, state))
}

pub fn mentions_user_in_room(conn: &Connection, room_id: &str, user: &str) -> ApiResult<bool> {
    Ok(member(conn, room_id, user)?.is_some())
}

pub fn load_existing_log_time(conn: &Connection, session_id: &str) -> ApiResult<Option<i64>> {
    conn.query_row(
        "SELECT time FROM draft_logs WHERE session_id=?1",
        [session_id],
        |r| r.get(0),
    )
    .optional()
    .map_err(|e| ApiError::new(500, "db_error", e.to_string()))
}

pub fn set_decklist(conn: &Connection, room_id: &str, input: &Value) -> ApiResult<Value> {
    let room = load_room(conn, room_id)?;
    let user = input
        .get("user")
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::bad_request("bad_request", "'user' is required."))?;
    let m = require_member(conn, room_id, user)?;
    if m.role != "player" {
        return Err(ApiError::forbidden("Only players have decklists."));
    }
    let main: Vec<String> = input
        .get("main")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(ToString::to_string).collect())
        .unwrap_or_default();
    let side: Vec<String> = input
        .get("side")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(ToString::to_string).collect())
        .unwrap_or_default();
    let lands = input.get("lands").cloned().unwrap_or(json!({"W":0,"U":0,"B":0,"R":0,"G":0}));
    let card_map = card_lookup(conn, room.custom_card_list.as_ref())?;
    for cid in main.iter().chain(side.iter()) {
        if !card_map.contains_key(cid) {
            return Err(ApiError::bad_request(
                "unknown_card",
                format!("Unknown card id '{cid}'."),
            ));
        }
    }
    let decklist = json!({"main": main, "side": side, "lands": lands});
    conn.execute(
        "UPDATE room_users SET decklist=?3 WHERE room_id=?1 AND user_id=?2",
        params![room_id, user, decklist.to_string()],
    )
    .map_err(|e| ApiError::new(500, "db_error", e.to_string()))?;
    log_event(conn, room_id, "decklist", Some(user), &decklist);
    let mut info = room_info(conn, room_id, Some(user))?;
    info["decklist"] = decklist;
    Ok(info)
}
