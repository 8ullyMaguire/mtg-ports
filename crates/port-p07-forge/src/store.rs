//! SQLite storage, progression and fixture-driven game-mode state for P07.

use crate::fixtures::{self, find_card, find_in_array};
use crate::rules::pack_card_ids;
use anyhow::Error as AnyError;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use port_core::{open_db, record_provenance, sha256_hex};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::Path;

pub const PORT_ID: &str = "p07-forge";
pub const MIGRATION: (&str, &str) = (
    "0001_init",
    include_str!("../migrations/0001_init.sql"),
);

pub type ApiResult<T> = Result<T, ApiError>;

#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: u16,
    pub code: String,
    pub message: String,
}

impl ApiError {
    pub fn new(status: u16, code: &str, message: impl Into<String>) -> Self {
        Self {
            status,
            code: code.to_string(),
            message: message.into(),
        }
    }
    pub fn bad(message: impl Into<String>) -> Self {
        Self::new(400, "bad_request", message)
    }
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(404, "not_found", message)
    }
    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(409, "conflict", message)
    }
    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(403, "forbidden", message)
    }
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(500, "internal_error", message)
    }
    #[allow(dead_code)]
    pub fn from_anyhow(context: &str, err: AnyError) -> Self {
        Self::internal(format!("{context}: {err:#}"))
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for ApiError {}

impl From<rusqlite::Error> for ApiError {
    fn from(err: rusqlite::Error) -> Self {
        ApiError::internal(format!("sqlite: {err}"))
    }
}
impl From<serde_json::Error> for ApiError {
    fn from(err: serde_json::Error) -> Self {
        ApiError::internal(format!("json: {err}"))
    }
}
impl From<std::io::Error> for ApiError {
    fn from(err: std::io::Error) -> Self {
        ApiError::internal(format!("io: {err}"))
    }
}
impl From<AnyError> for ApiError {
    fn from(err: AnyError) -> Self {
        ApiError::internal(format!("{err:#}"))
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = StatusCode::from_u16(self.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        (
            status,
            Json(json!({
                "object": "error",
                "status": self.status,
                "error": self.code,
                "code": self.code,
                "message": self.message,
            })),
        )
            .into_response()
    }
}

pub fn open_and_seed(data_dir: &Path) -> ApiResult<Connection> {
    let conn = open_db(data_dir, &[MIGRATION]).map_err(ApiError::from)?;
    seed_fixtures(&conn, data_dir)?;
    Ok(conn)
}

fn seed_fixtures(conn: &Connection, data_dir: &Path) -> ApiResult<()> {
    let cards_count: i64 = conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))?;
    if cards_count == 0 {
        for (idx, card) in fixtures::cards().iter().enumerate() {
            let line = fixtures::card_lines()
                .get(idx)
                .copied()
                .unwrap_or_else(|| fixtures::CARDS_JSONL.lines().next().unwrap_or("{}"));
            conn.execute(
                "INSERT OR IGNORE INTO cards(id, name, data) VALUES (?1, ?2, ?3)",
                params![card.id, card.name, line.trim()],
            )?;
        }
    }
    let profile_count: i64 = conn.query_row("SELECT COUNT(*) FROM profile", [], |r| r.get(0))?;
    if profile_count == 0 {
        let quest = fixtures::quest();
        let gold = quest.get("starting_gold").and_then(|v| v.as_i64()).unwrap_or(100);
        conn.execute(
            "INSERT INTO profile(id, gold, seed) VALUES (1, ?1, 1)",
            params![gold],
        )?;
        if let Some(start) = quest.get("starting_collection").and_then(|v| v.as_array()) {
            for item in start {
                if let Some(name) = item.as_str() {
                    if let Some(card) = find_card(name) {
                        conn.execute(
                            "INSERT OR IGNORE INTO collection(card_id, qty) VALUES (?1, 1)",
                            params![card.id],
                        )?;
                    }
                }
            }
        }
    }
    for key in [
        "duels_won",
        "boosters_opened",
        "puzzles_solved",
        "tutorials_completed",
        "gauntlet_trophies",
        "quest_events_won",
        "quests_completed",
    ] {
        conn.execute(
            "INSERT OR IGNORE INTO stats(key, value) VALUES (?1, 0)",
            params![key],
        )?;
    }
    let ach = fixtures::achievements();
    if let Some(list) = ach.get("achievements").and_then(|v| v.as_array()) {
        for a in list {
            if let Some(id) = a.get("id").and_then(|v| v.as_str()) {
                conn.execute(
                    "INSERT OR IGNORE INTO achievements(id, unlocked, progress) VALUES (?1, 0, 0)",
                    params![id],
                )?;
            }
        }
    }
    let quest = fixtures::quest();
    if let Some(chapters) = quest.get("chapters").and_then(|v| v.as_array()) {
        for ch in chapters {
            let ch_id = ch.get("id").and_then(|v| v.as_str()).unwrap_or("");
            if let Some(nodes) = ch.get("nodes").and_then(|v| v.as_array()) {
                for node in nodes {
                    let node_id = node.get("id").and_then(|v| v.as_str()).unwrap_or("");
                    conn.execute(
                        "INSERT OR IGNORE INTO quest_nodes(node_id, chapter_id, completed) VALUES (?1, ?2, 0)",
                        params![node_id, ch_id],
                    )?;
                }
            }
        }
    }
    if let Some(events) = quest.get("events").and_then(|v| v.as_array()) {
        for ev in events {
            let ev_id = ev.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let node_id = quest_node_for_event(&quest, ev_id).unwrap_or_default();
            conn.execute(
                "INSERT OR IGNORE INTO quest_events(event_id, node_id) VALUES (?1, ?2)",
                params![ev_id, node_id],
            )?;
        }
    }
    let seeded: Option<String> = conn
        .query_row("SELECT value FROM meta WHERE key = 'fixture_provenance'", [], |r| r.get(0))
        .optional()?;
    if seeded.is_none() {
        for (name, bytes) in [
            ("cards.jsonl", fixtures::CARDS_JSONL),
            ("boosters.json", fixtures::BOOSTERS_JSON),
            ("achievements.json", fixtures::ACHIEVEMENTS_JSON),
            ("quest.json", fixtures::QUEST_JSON),
            ("puzzles.json", fixtures::PUZZLES_JSON),
            ("tutorials.json", fixtures::TUTORIALS_JSON),
            ("gauntlets.json", fixtures::GAUNTLETS_JSON),
            ("planes.json", fixtures::PLANES_JSON),
            ("variants.json", fixtures::VARIANTS_JSON),
            ("ai.json", fixtures::AI_JSON),
            ("scenarios.json", fixtures::SCENARIOS_JSON),
        ] {
            record_provenance(
                data_dir,
                &format!("fixture:{name}"),
                &sha256_hex(bytes.as_bytes()),
                bytes.len(),
            )
            .map_err(ApiError::from)?;
        }
        conn.execute(
            "INSERT OR REPLACE INTO meta(key, value) VALUES ('fixture_provenance', 'recorded')",
            [],
        )?;
    }
    Ok(())
}

pub(crate) fn next_id(conn: &Connection, table: &str, prefix: &str) -> ApiResult<String> {
    let mut stmt = conn.prepare(&format!("SELECT id FROM {table}"))?;
    let existing: HashSet<String> = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .collect();
    let mut n = 1usize;
    loop {
        let candidate = format!("{prefix}-{n}");
        if !existing.contains(&candidate) {
            return Ok(candidate);
        }
        n += 1;
    }
}

pub(crate) fn get_gold(conn: &Connection) -> ApiResult<i64> {
    Ok(conn.query_row("SELECT gold FROM profile WHERE id = 1", [], |r| r.get(0))?)
}

pub(crate) fn add_gold(conn: &Connection, delta: i64) -> ApiResult<i64> {
    let gold = get_gold(conn)? + delta;
    if gold < 0 {
        return Err(ApiError::bad("insufficient gold"));
    }
    conn.execute(
        "UPDATE profile SET gold = ?1, updated_at = datetime('now') WHERE id = 1",
        params![gold],
    )?;
    Ok(gold)
}

pub(crate) fn profile_seed(conn: &Connection) -> ApiResult<i64> {
    Ok(conn.query_row("SELECT seed FROM profile WHERE id = 1", [], |r| r.get(0))?)
}

pub(crate) fn stat_get(conn: &Connection, key: &str) -> ApiResult<i64> {
    let value: Option<i64> = conn
        .query_row("SELECT value FROM stats WHERE key = ?1", params![key], |r| r.get(0))
        .optional()?;
    Ok(value.unwrap_or(0))
}

pub(crate) fn stat_add(conn: &Connection, key: &str, delta: i64) -> ApiResult<i64> {
    let next = stat_get(conn, key)? + delta;
    conn.execute(
        "INSERT INTO stats(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, next],
    )?;
    Ok(next)
}

pub(crate) fn add_collection(conn: &Connection, card_id: &str, qty: i64) -> ApiResult<()> {
    conn.execute(
        "INSERT INTO collection(card_id, qty) VALUES (?1, ?2)
         ON CONFLICT(card_id) DO UPDATE SET qty = qty + excluded.qty",
        params![card_id, qty],
    )?;
    Ok(())
}

pub(crate) fn resolve_card_id(conn: &Connection, key: &str) -> ApiResult<String> {
    if let Some(card) = find_card(key) {
        return Ok(card.id.clone());
    }
    let lower = key.to_lowercase();
    let id: Option<String> = conn
        .query_row(
            "SELECT id FROM cards WHERE lower(id) = ?1 OR lower(name) = ?1",
            params![lower],
            |r| r.get(0),
        )
        .optional()?;
    id.ok_or_else(|| ApiError::not_found(format!("card {key} not found")))
}

pub(crate) fn card_summary(conn: &Connection, id: &str) -> ApiResult<Value> {
    if let Some(card) = fixtures::card_by_id(id) {
        return Ok(card.summary());
    }
    let data: Option<String> = conn
        .query_row("SELECT data FROM cards WHERE id = ?1", params![id], |r| r.get(0))
        .optional()?;
    match data {
        Some(text) => Ok(serde_json::from_str(&text)?),
        None => Err(ApiError::not_found(format!("card {id} not found"))),
    }
}

pub(crate) fn log_game(
    conn: &Connection,
    session_kind: &str,
    session_id: &str,
    kind: &str,
    actor: Option<&str>,
    payload: &Value,
) -> ApiResult<i64> {
    conn.execute(
        "INSERT INTO game_logs(session_kind, session_id, kind, actor, payload) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![session_kind, session_id, kind, actor, payload.to_string()],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn quest_node_for_event(quest: &Value, event_id: &str) -> Option<String> {
    quest.get("chapters")?.as_array()?.iter().find_map(|ch| {
        ch.get("nodes")?.as_array()?.iter().find_map(|node| {
            if node.get("event").and_then(|v| v.as_str()) == Some(event_id) {
                node.get("id").and_then(|v| v.as_str()).map(|s| s.to_string())
            } else {
                None
            }
        })
    })
}

pub fn quest_node_info<'a>(quest: &'a Value, node_id: &str) -> Option<(&'a Value, &'a str)> {
    let chapters = quest.get("chapters")?.as_array()?;
    for ch in chapters {
        let ch_id = ch.get("id").and_then(|v| v.as_str()).unwrap_or("");
        if let Some(nodes) = ch.get("nodes").and_then(|v| v.as_array()) {
            for node in nodes {
                if node.get("id").and_then(|v| v.as_str()) == Some(node_id) {
                    return Some((node, ch_id));
                }
            }
        }
    }
    None
}

pub fn quest_event<'a>(quest: &'a Value, event_id: &str) -> Option<&'a Value> {
    find_in_array(quest, "events", "id", event_id)
}

pub(crate) fn quest_node_completed(conn: &Connection, node_id: &str) -> ApiResult<bool> {
    let row: Option<i64> = conn
        .query_row(
            "SELECT completed FROM quest_nodes WHERE node_id = ?1",
            params![node_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(row.unwrap_or(0) != 0)
}

pub fn quest_node_unlocked(conn: &Connection, _quest: &Value, node: &Value) -> ApiResult<bool> {
    let Some(reqs) = node.get("requires").and_then(|v| v.as_array()) else {
        return Ok(true);
    };
    for req in reqs {
        let Some(req_id) = req.as_str() else { continue };
        if !quest_node_completed(conn, req_id)? {
            return Ok(false);
        }
    }
    Ok(true)
}

pub fn quest_chapter_complete(conn: &Connection, quest: &Value, chapter_id: &str) -> ApiResult<bool> {
    let Some(chapters) = quest.get("chapters").and_then(|v| v.as_array()) else {
        return Ok(false);
    };
    for ch in chapters {
        if ch.get("id").and_then(|v| v.as_str()) == Some(chapter_id) {
            let nodes = ch
                .get("nodes")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            if nodes.is_empty() {
                return Ok(false);
            }
            for node in nodes {
                let node_id = node.get("id").and_then(|v| v.as_str()).unwrap_or("");
                if !quest_node_completed(conn, node_id)? {
                    return Ok(false);
                }
            }
            return Ok(true);
        }
    }
    Ok(false)
}

pub fn refresh_unlocks(conn: &Connection) -> ApiResult<Vec<String>> {
    let boosters = fixtures::boosters();
    let quest = fixtures::quest();
    if let Some(list) = boosters.get("boosters").and_then(|v| v.as_array()) {
        for b in list {
            let kind = b.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let unlock = b.get("unlock").cloned().unwrap_or(json!({"type": "always"}));
            let ty = unlock.get("type").and_then(|v| v.as_str()).unwrap_or("always");
            let ok = match ty {
                "always" => true,
                "achievement" => {
                    let aid = unlock.get("id").and_then(|v| v.as_str()).unwrap_or("");
                    let u: Option<i64> = conn
                        .query_row(
                            "SELECT unlocked FROM achievements WHERE id = ?1",
                            params![aid],
                            |r| r.get(0),
                        )
                        .optional()?;
                    u.unwrap_or(0) != 0
                }
                "quest_chapter" => {
                    let cid = unlock.get("id").and_then(|v| v.as_str()).unwrap_or("");
                    quest_chapter_complete(conn, &quest, cid)?
                }
                _ => false,
            };
            if ok {
                conn.execute(
                    "INSERT OR IGNORE INTO unlocks(kind) VALUES (?1)",
                    params![kind],
                )?;
            }
        }
    }
    let mut stmt = conn.prepare("SELECT kind FROM unlocks ORDER BY kind")?;
    let rows = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn evaluate_achievements(conn: &Connection) -> ApiResult<Vec<Value>> {
    let ach = fixtures::achievements();
    let mut newly = Vec::new();
    if let Some(list) = ach.get("achievements").and_then(|v| v.as_array()) {
        for a in list {
            let id = a.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let unlocked: Option<i64> = conn
                .query_row(
                    "SELECT unlocked FROM achievements WHERE id = ?1",
                    params![id],
                    |r| r.get(0),
                )
                .optional()?;
            if unlocked.unwrap_or(0) != 0 {
                continue;
            }
            let cond = a.get("condition").cloned().unwrap_or(json!({}));
            let ctype = cond.get("type").and_then(|v| v.as_str()).unwrap_or("");
            let gte = cond.get("gte").and_then(|v| v.as_i64()).unwrap_or(1);
            let current = stat_get(conn, ctype)?;
            if current >= gte {
                conn.execute(
                    "UPDATE achievements SET unlocked = 1, unlocked_at = datetime('now'), progress = ?1 WHERE id = ?2",
                    params![current, id],
                )?;
                let reward = a.get("reward_gold").and_then(|v| v.as_i64()).unwrap_or(0);
                if reward > 0 {
                    add_gold(conn, reward)?;
                }
                log_game(
                    conn,
                    "profile",
                    "profile",
                    "achievement_unlocked",
                    None,
                    &json!({"id": id, "reward_gold": reward}),
                )?;
                newly.push(json!({
                    "id": id,
                    "name": a.get("name").cloned().unwrap_or(json!(id)),
                    "description": a.get("description").cloned().unwrap_or(json!("")),
                    "reward_gold": reward,
                }));
            } else {
                conn.execute(
                    "UPDATE achievements SET progress = ?1 WHERE id = ?2",
                    params![current, id],
                )?;
            }
        }
    }
    if !newly.is_empty() {
        refresh_unlocks(conn)?;
    }
    Ok(newly)
}

pub fn shop_list(conn: &Connection) -> ApiResult<Value> {
    refresh_unlocks(conn)?;
    let gold = get_gold(conn)?;
    let boosters = fixtures::boosters();
    let unlocked = unlocked_set(conn)?;
    let mut out = Vec::new();
    if let Some(list) = boosters.get("boosters").and_then(|v| v.as_array()) {
        for b in list {
            let kind = b.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let owned: Option<i64> = conn
                .query_row("SELECT qty FROM packs WHERE kind = ?1", params![kind], |r| r.get(0))
                .optional()?;
            out.push(json!({
                "id": kind,
                "name": b.get("name"),
                "price": b.get("price"),
                "slots": b.get("slots"),
                "description": b.get("description"),
                "unlock": b.get("unlock"),
                "unlocked": unlocked.contains(kind),
                "owned": owned.unwrap_or(0),
            }));
        }
    }
    Ok(json!({"gold": gold, "boosters": out}))
}

fn unlocked_set(conn: &Connection) -> ApiResult<HashSet<String>> {
    let mut stmt = conn.prepare("SELECT kind FROM unlocks")?;
    let rows = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows.into_iter().collect())
}

fn booster_def(kind: &str) -> Option<Value> {
    find_in_array(&fixtures::boosters(), "boosters", "id", kind).cloned()
}

pub fn shop_buy(conn: &Connection, kind: &str) -> ApiResult<Value> {
    let booster = booster_def(kind)
        .ok_or_else(|| ApiError::not_found(format!("booster {kind} not found")))?;
    refresh_unlocks(conn)?;
    if !unlocked_set(conn)?.contains(kind) {
        return Err(ApiError::forbidden(format!("booster {kind} is locked")));
    }
    let price = booster.get("price").and_then(|v| v.as_i64()).unwrap_or(0);
    let gold = get_gold(conn)?;
    if gold < price {
        return Err(ApiError::bad(format!(
            "insufficient gold: need {price}, have {gold}"
        )));
    }
    let new_gold = add_gold(conn, -price)?;
    conn.execute(
        "INSERT INTO packs(kind, qty) VALUES (?1, 1)
         ON CONFLICT(kind) DO UPDATE SET qty = qty + 1",
        params![kind],
    )?;
    let owned: i64 = conn.query_row("SELECT qty FROM packs WHERE kind = ?1", params![kind], |r| r.get(0))?;
    log_game(
        conn,
        "profile",
        "profile",
        "booster_buy",
        None,
        &json!({"kind": kind, "price": price, "gold": new_gold}),
    )?;
    Ok(json!({
        "kind": kind,
        "name": booster.get("name"),
        "price": price,
        "gold": new_gold,
        "owned": owned,
    }))
}

pub fn shop_open(conn: &Connection, kind: &str) -> ApiResult<Value> {
    let booster = booster_def(kind)
        .ok_or_else(|| ApiError::not_found(format!("booster {kind} not found")))?;
    refresh_unlocks(conn)?;
    if !unlocked_set(conn)?.contains(kind) {
        return Err(ApiError::forbidden(format!("booster {kind} is locked")));
    }
    let owned: Option<i64> = conn
        .query_row("SELECT qty FROM packs WHERE kind = ?1", params![kind], |r| r.get(0))
        .optional()?;
    if owned.unwrap_or(0) <= 0 {
        return Err(ApiError::bad(format!("no unopened {kind} booster owned")));
    }
    conn.execute(
        "UPDATE packs SET qty = qty - 1 WHERE kind = ?1",
        params![kind],
    )?;
    let opened_before = stat_get(conn, "boosters_opened")?;
    let seed = (profile_seed(conn)? as u64)
        .wrapping_mul(1_000_003)
        .wrapping_add((opened_before as u64).wrapping_mul(7919))
        .wrapping_add(kind.bytes().fold(0u64, |acc, b| acc.wrapping_mul(131).wrapping_add(b as u64)));
    let ids = pack_card_ids(kind, seed)?;
    let mut cards_out = Vec::new();
    let mut counts: BTreeMap<String, i64> = BTreeMap::new();
    for id in &ids {
        add_collection(conn, id, 1)?;
        *counts.entry(id.clone()).or_insert(0) += 1;
        cards_out.push(card_summary(conn, id)?);
    }
    stat_add(conn, "boosters_opened", 1)?;
    log_game(
        conn,
        "profile",
        "profile",
        "booster_open",
        None,
        &json!({"kind": kind, "seed": seed, "cards": ids}),
    )?;
    let unlocked = evaluate_achievements(conn)?;
    let gold = get_gold(conn)?;
    let owned_after: i64 = conn
        .query_row("SELECT qty FROM packs WHERE kind = ?1", params![kind], |r| r.get(0))
        .unwrap_or(0);
    Ok(json!({
        "kind": kind,
        "name": booster.get("name"),
        "seed": seed,
        "cards": cards_out,
        "counts": counts,
        "cards_added": ids.len(),
        "owned": owned_after,
        "boosters_opened": stat_get(conn, "boosters_opened")?,
        "gold": gold,
        "achievements_unlocked": unlocked,
    }))
}

pub fn quest_status(conn: &Connection) -> ApiResult<Value> {
    let quest = fixtures::quest();
    let mut chapters_out = Vec::new();
    let mut total_nodes = 0usize;
    let mut completed_nodes = 0usize;
    if let Some(chapters) = quest.get("chapters").and_then(|v| v.as_array()) {
        for ch in chapters {
            let ch_id = ch.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let mut nodes_out = Vec::new();
            let mut chapter_done = true;
            if let Some(nodes) = ch.get("nodes").and_then(|v| v.as_array()) {
                for node in nodes {
                    let node_id = node.get("id").and_then(|v| v.as_str()).unwrap_or("");
                    let completed = quest_node_completed(conn, node_id)?;
                    let unlocked = quest_node_unlocked(conn, &quest, node)?;
                    let event_id = node.get("event").and_then(|v| v.as_str()).unwrap_or("");
                    total_nodes += 1;
                    if completed {
                        completed_nodes += 1;
                    } else {
                        chapter_done = false;
                    }
                    nodes_out.push(json!({
                        "id": node_id,
                        "title": node.get("title"),
                        "event": event_id,
                        "requires": node.get("requires").cloned().unwrap_or(json!([])),
                        "unlocked": unlocked,
                        "completed": completed,
                    }));
                }
            }
            chapters_out.push(json!({
                "id": ch_id,
                "title": ch.get("title"),
                "nodes": nodes_out,
                "completed": chapter_done,
            }));
        }
    }
    let mut events_out = Vec::new();
    if let Some(events) = quest.get("events").and_then(|v| v.as_array()) {
        for ev in events {
            let ev_id = ev.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let row = conn
                .query_row(
                    "SELECT wins, losses, last_result FROM quest_events WHERE event_id = ?1",
                    params![ev_id],
                    |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<String>>(2)?)),
                )
                .optional()?;
            let (wins, losses, last) = row.unwrap_or((0, 0, None));
            events_out.push(json!({
                "id": ev_id,
                "title": ev.get("title"),
                "opponent": ev.get("opponent"),
                "life": ev.get("life"),
                "reward_gold": ev.get("reward_gold"),
                "reward_cards": ev.get("reward_cards"),
                "deck": ev.get("deck"),
                "wins": wins,
                "losses": losses,
                "last_result": last,
            }));
        }
    }
    Ok(json!({
        "id": quest.get("id"),
        "title": quest.get("title"),
        "chapters": chapters_out,
        "events": events_out,
        "completed_nodes": completed_nodes,
        "total_nodes": total_nodes,
        "quest_complete": total_nodes > 0 && completed_nodes == total_nodes,
    }))
}

pub fn quest_complete_event(conn: &Connection, event_id: &str, result: &str) -> ApiResult<Value> {
    let result = result.to_lowercase();
    if result != "win" && result != "loss" {
        return Err(ApiError::bad("result must be win or loss"));
    }
    let quest = fixtures::quest();
    let event = quest_event(&quest, event_id)
        .ok_or_else(|| ApiError::not_found(format!("quest event {event_id} not found")))?
        .clone();
    let node_id = quest_node_for_event(&quest, event_id)
        .ok_or_else(|| ApiError::internal("quest event has no node"))?;
    let node = quest_node_info(&quest, &node_id)
        .map(|(n, _)| n.clone())
        .ok_or_else(|| ApiError::internal("quest node missing"))?;
    if !quest_node_unlocked(conn, &quest, &node)? {
        return Err(ApiError::conflict(format!("event {event_id} is locked")));
    }
    if quest_node_completed(conn, &node_id)? {
        return Err(ApiError::conflict(format!("node {node_id} already completed")));
    }
    conn.execute(
        "UPDATE quest_events SET wins = wins + ?1, losses = losses + ?2, last_result = ?3, updated_at = datetime('now') WHERE event_id = ?4",
        params![
            if result == "win" { 1 } else { 0 },
            if result == "loss" { 1 } else { 0 },
            result,
            event_id
        ],
    )?;
    if result == "loss" {
        log_game(
            conn,
            "quest",
            event_id,
            "event_loss",
            None,
            &json!({"event": event_id, "node": node_id}),
        )?;
        return Ok(json!({
            "event_id": event_id,
            "node_id": node_id,
            "result": "loss",
            "node_completed": false,
            "completed": false,
            "gold": get_gold(conn)?,
            "achievements_unlocked": [],
            "unlocked_boosters": refresh_unlocks(conn)?,
        }));
    }
    conn.execute(
        "UPDATE quest_nodes SET completed = 1, completed_at = datetime('now') WHERE node_id = ?1",
        params![node_id],
    )?;
    let reward_gold = event.get("reward_gold").and_then(|v| v.as_i64()).unwrap_or(0);
    let mut gold = add_gold(conn, reward_gold)?;
    let mut reward_cards = Vec::new();
    if let Some(cards_arr) = event.get("reward_cards").and_then(|v| v.as_array()) {
        for item in cards_arr {
            if let Some(name) = item.as_str() {
                let cid = resolve_card_id(conn, name)?;
                add_collection(conn, &cid, 1)?;
                reward_cards.push(card_summary(conn, &cid)?);
            }
        }
    }
    stat_add(conn, "quest_events_won", 1)?;
    let chapter_id = quest_node_info(&quest, &node_id)
        .map(|(_, cid)| cid.to_string())
        .unwrap_or_default();
    let chapter_completed = quest_chapter_complete(conn, &quest, &chapter_id)?;
    let status = quest_status(conn)?;
    let quest_complete = status.get("quest_complete").and_then(|v| v.as_bool()).unwrap_or(false);
    if quest_complete {
        let already = stat_get(conn, "quests_completed")?;
        if already == 0 {
            stat_add(conn, "quests_completed", 1)?;
        }
    }
    log_game(
        conn,
        "quest",
        event_id,
        "event_win",
        None,
        &json!({"event": event_id, "node": node_id, "reward_gold": reward_gold}),
    )?;
    let achievements = evaluate_achievements(conn)?;
    let unlocked_boosters = refresh_unlocks(conn)?;
    if let Some(g) = achievements.iter().find_map(|a| a.get("reward_gold").and_then(|v| v.as_i64())) {
        if g > 0 {
            gold = get_gold(conn)?;
        }
    }
    Ok(json!({
        "event_id": event_id,
        "node_id": node_id,
        "result": "win",
        "node_completed": true,
        "completed": true,
        "reward_gold": reward_gold,
        "reward_cards": reward_cards,
        "gold": gold,
        "chapter_id": chapter_id,
        "chapter_completed": chapter_completed,
        "quest_complete": quest_complete,
        "achievements_unlocked": achievements,
        "unlocked_boosters": unlocked_boosters,
    }))
}

pub fn profile_show(conn: &Connection) -> ApiResult<Value> {
    let (gold, seed): (i64, i64) = conn.query_row(
        "SELECT gold, seed FROM profile WHERE id = 1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let mut stats = Map::new();
    {
        let mut stmt = conn.prepare("SELECT key, value FROM stats ORDER BY key")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
        for row in rows {
            let (k, v) = row?;
            stats.insert(k, json!(v));
        }
    }
    let mut collection = Vec::new();
    {
        let mut stmt = conn.prepare("SELECT card_id, qty FROM collection ORDER BY card_id")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
        for row in rows {
            let (cid, qty) = row?;
            let mut summary = card_summary(conn, &cid).unwrap_or(json!({"id": cid}));
            if let Some(obj) = summary.as_object_mut() {
                obj.insert("qty".into(), json!(qty));
            }
            collection.push(summary);
        }
    }
    let mut packs = Map::new();
    {
        let mut stmt = conn.prepare("SELECT kind, qty FROM packs ORDER BY kind")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
        for row in rows {
            let (k, v) = row?;
            packs.insert(k, json!(v));
        }
    }
    let unlocks = refresh_unlocks(conn)?;
    let ach = fixtures::achievements();
    let mut achievements = Vec::new();
    if let Some(list) = ach.get("achievements").and_then(|v| v.as_array()) {
        for a in list {
            let id = a.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let row = conn
                .query_row(
                    "SELECT unlocked, unlocked_at, progress FROM achievements WHERE id = ?1",
                    params![id],
                    |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, Option<String>>(1)?,
                            r.get::<_, i64>(2)?,
                        ))
                    },
                )
                .optional()?;
            let (unlocked, at, progress) = row.unwrap_or((0, None, 0));
            achievements.push(json!({
                "id": id,
                "name": a.get("name"),
                "description": a.get("description"),
                "condition": a.get("condition"),
                "reward_gold": a.get("reward_gold"),
                "unlocked": unlocked != 0,
                "unlocked_at": at,
                "progress": progress,
            }));
        }
    }
    let quest = quest_status(conn)?;
    let mut tutorial = Vec::new();
    if let Some(lessons) = fixtures::tutorials().get("lessons").and_then(|v| v.as_array()) {
        for lesson in lessons {
            let id = lesson.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let row = conn
                .query_row(
                    "SELECT step, completed FROM tutorial_progress WHERE lesson_id = ?1",
                    params![id],
                    |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
                )
                .optional()?;
            let (step, completed) = row.unwrap_or((0, 0));
            tutorial.push(json!({"lesson_id": id, "step": step, "completed": completed != 0}));
        }
    }
    let trophies: Vec<Value> = {
        let mut stmt = conn.prepare("SELECT name, source, earned_at FROM trophies ORDER BY id")?;
        let rows = stmt.query_map([], |r| {
            Ok(json!({
                "name": r.get::<_, String>(0)?,
                "source": r.get::<_, String>(1)?,
                "earned_at": r.get::<_, String>(2)?,
            }))
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    let gauntlet_history: Vec<Value> = {
        let mut stmt = conn.prepare(
            "SELECT run_id, gauntlet_id, wins, losses, trophy, created_at FROM gauntlet_history ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(json!({
                "run_id": r.get::<_, String>(0)?,
                "gauntlet_id": r.get::<_, String>(1)?,
                "wins": r.get::<_, i64>(2)?,
                "losses": r.get::<_, i64>(3)?,
                "trophy": r.get::<_, i64>(4)? != 0,
                "created_at": r.get::<_, String>(5)?,
            }))
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    Ok(json!({
        "schema": "p07-profile-v1",
        "gold": gold,
        "seed": seed,
        "stats": stats,
        "collection": collection,
        "packs": packs,
        "unlocks": unlocks,
        "achievements": achievements,
        "quest": quest,
        "tutorial": tutorial,
        "trophies": trophies,
        "gauntlet_history": gauntlet_history,
    }))
}

pub fn profile_export(conn: &Connection, data_dir: &Path, output: &Path) -> ApiResult<Value> {
    let (gold, seed): (i64, i64) =
        conn.query_row("SELECT gold, seed FROM profile WHERE id = 1", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    let mut stats = Map::new();
    {
        let mut stmt = conn.prepare("SELECT key, value FROM stats ORDER BY key")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
        for row in rows {
            let (k, v) = row?;
            stats.insert(k, json!(v));
        }
    }
    let mut collection = Map::new();
    {
        let mut stmt = conn.prepare("SELECT card_id, qty FROM collection ORDER BY card_id")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
        for row in rows {
            let (k, v) = row?;
            collection.insert(k, json!(v));
        }
    }
    let mut packs = Map::new();
    {
        let mut stmt = conn.prepare("SELECT kind, qty FROM packs ORDER BY kind")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
        for row in rows {
            let (k, v) = row?;
            packs.insert(k, json!(v));
        }
    }
    let unlocks = refresh_unlocks(conn)?;
    let mut achievements = Map::new();
    {
        let mut stmt = conn.prepare(
            "SELECT id, unlocked, unlocked_at, progress FROM achievements ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, i64>(3)?,
            ))
        })?;
        for row in rows {
            let (id, unlocked, at, progress) = row?;
            achievements.insert(
                id,
                json!({"unlocked": unlocked != 0, "unlocked_at": at, "progress": progress}),
            );
        }
    }
    let mut quest_nodes = Map::new();
    {
        let mut stmt =
            conn.prepare("SELECT node_id, chapter_id, completed, completed_at FROM quest_nodes ORDER BY node_id")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, Option<String>>(3)?,
            ))
        })?;
        for row in rows {
            let (id, ch, completed, at) = row?;
            quest_nodes.insert(
                id,
                json!({"chapter_id": ch, "completed": completed != 0, "completed_at": at}),
            );
        }
    }
    let mut quest_events = Map::new();
    {
        let mut stmt = conn.prepare(
            "SELECT event_id, node_id, wins, losses, last_result, updated_at FROM quest_events ORDER BY event_id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                json!({
                    "node_id": r.get::<_, String>(1)?,
                    "wins": r.get::<_, i64>(2)?,
                    "losses": r.get::<_, i64>(3)?,
                    "last_result": r.get::<_, Option<String>>(4)?,
                    "updated_at": r.get::<_, String>(5)?,
                }),
            ))
        })?;
        for row in rows {
            let (id, v) = row?;
            quest_events.insert(id, v);
        }
    }
    let mut tutorial_progress = Map::new();
    {
        let mut stmt =
            conn.prepare("SELECT lesson_id, step, completed, started_at, updated_at FROM tutorial_progress ORDER BY lesson_id")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                json!({
                    "step": r.get::<_, i64>(1)?,
                    "completed": r.get::<_, i64>(2)? != 0,
                    "started_at": r.get::<_, String>(3)?,
                    "updated_at": r.get::<_, String>(4)?,
                }),
            ))
        })?;
        for row in rows {
            let (id, v) = row?;
            tutorial_progress.insert(id, v);
        }
    }
    let puzzle_attempts: Vec<Value> = {
        let mut stmt = conn.prepare(
            "SELECT puzzle_id, solved, actions, result, created_at FROM puzzle_attempts ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(json!({
                "puzzle_id": r.get::<_, String>(0)?,
                "solved": r.get::<_, i64>(1)? != 0,
                "actions": r.get::<_, String>(2)?,
                "result": r.get::<_, String>(3)?,
                "created_at": r.get::<_, String>(4)?,
            }))
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    let gauntlet_history: Vec<Value> = {
        let mut stmt = conn.prepare(
            "SELECT run_id, gauntlet_id, wins, losses, trophy, created_at FROM gauntlet_history ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(json!({
                "run_id": r.get::<_, String>(0)?,
                "gauntlet_id": r.get::<_, String>(1)?,
                "wins": r.get::<_, i64>(2)?,
                "losses": r.get::<_, i64>(3)?,
                "trophy": r.get::<_, i64>(4)? != 0,
                "created_at": r.get::<_, String>(5)?,
            }))
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    let trophies: Vec<Value> = {
        let mut stmt = conn.prepare("SELECT name, source, earned_at FROM trophies ORDER BY id")?;
        let rows = stmt.query_map([], |r| {
            Ok(json!({
                "name": r.get::<_, String>(0)?,
                "source": r.get::<_, String>(1)?,
                "earned_at": r.get::<_, String>(2)?,
            }))
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    let planar_runs: Vec<Value> = {
        let mut stmt = conn.prepare(
            "SELECT id, campaign_id, current_plane, conquered, moves, status, seed, created_at, updated_at FROM planar_runs ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "campaign_id": r.get::<_, String>(1)?,
                "current_plane": r.get::<_, String>(2)?,
                "conquered": r.get::<_, String>(3)?,
                "moves": r.get::<_, i64>(4)?,
                "status": r.get::<_, String>(5)?,
                "seed": r.get::<_, i64>(6)?,
                "created_at": r.get::<_, String>(7)?,
                "updated_at": r.get::<_, String>(8)?,
            }))
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    let snapshot = json!({
        "schema": "p07-profile-v1",
        "profile": {"gold": gold, "seed": seed},
        "stats": stats,
        "collection": collection,
        "packs": packs,
        "unlocks": unlocks,
        "achievements": achievements,
        "quest_nodes": quest_nodes,
        "quest_events": quest_events,
        "tutorial_progress": tutorial_progress,
        "puzzle_attempts": puzzle_attempts,
        "gauntlet_history": gauntlet_history,
        "trophies": trophies,
        "planar_runs": planar_runs,
    });
    let text = serde_json::to_string_pretty(&snapshot)?;
    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(output, text.as_bytes())?;
    let sha = sha256_hex(text.as_bytes());
    record_provenance(
        data_dir,
        &format!("profile_export:{}", output.display()),
        &sha,
        text.len(),
    )
    .map_err(ApiError::from)?;
    Ok(json!({
        "exported": true,
        "path": output.display().to_string(),
        "sha256": sha,
        "bytes": text.len(),
        "schema": "p07-profile-v1",
    }))
}

pub fn profile_import(conn: &Connection, data_dir: &Path, file: &Path) -> ApiResult<Value> {
    let bytes = fs::read(file)?;
    let sha = sha256_hex(&bytes);
    let value: Value = serde_json::from_slice(&bytes)?;
    if value.get("schema").and_then(|v| v.as_str()) != Some("p07-profile-v1") {
        return Err(ApiError::bad("unsupported profile schema; expected p07-profile-v1"));
    }
    let profile = value.get("profile").cloned().unwrap_or(json!({}));
    let gold = profile.get("gold").and_then(|v| v.as_i64()).unwrap_or(0);
    let seed = profile.get("seed").and_then(|v| v.as_i64()).unwrap_or(1);
    if gold < 0 {
        return Err(ApiError::bad("profile gold must be non-negative"));
    }
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM stats", [])?;
    tx.execute("DELETE FROM collection", [])?;
    tx.execute("DELETE FROM packs", [])?;
    tx.execute("DELETE FROM unlocks", [])?;
    tx.execute("DELETE FROM achievements", [])?;
    tx.execute("DELETE FROM quest_nodes", [])?;
    tx.execute("DELETE FROM quest_events", [])?;
    tx.execute("DELETE FROM tutorial_progress", [])?;
    tx.execute("DELETE FROM puzzle_attempts", [])?;
    tx.execute("DELETE FROM gauntlet_history", [])?;
    tx.execute("DELETE FROM trophies", [])?;
    tx.execute("DELETE FROM planar_runs", [])?;
    tx.execute("DELETE FROM profile", [])?;
    tx.execute(
        "INSERT INTO profile(id, gold, seed) VALUES (1, ?1, ?2)",
        params![gold, seed],
    )?;
    if let Some(map) = value.get("stats").and_then(|v| v.as_object()) {
        for (k, v) in map {
            tx.execute(
                "INSERT INTO stats(key, value) VALUES (?1, ?2)",
                params![k, v.as_i64().unwrap_or(0)],
            )?;
        }
    }
    if let Some(map) = value.get("collection").and_then(|v| v.as_object()) {
        for (k, v) in map {
            tx.execute(
                "INSERT INTO collection(card_id, qty) VALUES (?1, ?2)",
                params![k, v.as_i64().unwrap_or(0)],
            )?;
        }
    }
    if let Some(map) = value.get("packs").and_then(|v| v.as_object()) {
        for (k, v) in map {
            tx.execute(
                "INSERT INTO packs(kind, qty) VALUES (?1, ?2)",
                params![k, v.as_i64().unwrap_or(0)],
            )?;
        }
    }
    if let Some(arr) = value.get("unlocks").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(k) = item.as_str() {
                tx.execute("INSERT OR IGNORE INTO unlocks(kind) VALUES (?1)", params![k])?;
            }
        }
    }
    if let Some(map) = value.get("achievements").and_then(|v| v.as_object()) {
        for (k, v) in map {
            tx.execute(
                "INSERT OR REPLACE INTO achievements(id, unlocked, unlocked_at, progress) VALUES (?1, ?2, ?3, ?4)",
                params![
                    k,
                    if v.get("unlocked").and_then(|x| x.as_bool()).unwrap_or(false) { 1 } else { 0 },
                    v.get("unlocked_at").and_then(|x| x.as_str()),
                    v.get("progress").and_then(|x| x.as_i64()).unwrap_or(0)
                ],
            )?;
        }
    }
    if let Some(map) = value.get("quest_nodes").and_then(|v| v.as_object()) {
        for (k, v) in map {
            tx.execute(
                "INSERT INTO quest_nodes(node_id, chapter_id, completed, completed_at) VALUES (?1, ?2, ?3, ?4)",
                params![
                    k,
                    v.get("chapter_id").and_then(|x| x.as_str()).unwrap_or(""),
                    if v.get("completed").and_then(|x| x.as_bool()).unwrap_or(false) { 1 } else { 0 },
                    v.get("completed_at").and_then(|x| x.as_str())
                ],
            )?;
        }
    }
    if let Some(map) = value.get("quest_events").and_then(|v| v.as_object()) {
        for (k, v) in map {
            tx.execute(
                "INSERT INTO quest_events(event_id, node_id, wins, losses, last_result, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, COALESCE(?6, datetime('now')))",
                params![
                    k,
                    v.get("node_id").and_then(|x| x.as_str()).unwrap_or(""),
                    v.get("wins").and_then(|x| x.as_i64()).unwrap_or(0),
                    v.get("losses").and_then(|x| x.as_i64()).unwrap_or(0),
                    v.get("last_result").and_then(|x| x.as_str()),
                    v.get("updated_at").and_then(|x| x.as_str())
                ],
            )?;
        }
    }
    if let Some(map) = value.get("tutorial_progress").and_then(|v| v.as_object()) {
        for (k, v) in map {
            tx.execute(
                "INSERT INTO tutorial_progress(lesson_id, step, completed, started_at, updated_at) VALUES (?1, ?2, ?3, COALESCE(?4, datetime('now')), COALESCE(?5, datetime('now')))",
                params![
                    k,
                    v.get("step").and_then(|x| x.as_i64()).unwrap_or(0),
                    if v.get("completed").and_then(|x| x.as_bool()).unwrap_or(false) { 1 } else { 0 },
                    v.get("started_at").and_then(|x| x.as_str()),
                    v.get("updated_at").and_then(|x| x.as_str())
                ],
            )?;
        }
    }
    if let Some(arr) = value.get("puzzle_attempts").and_then(|v| v.as_array()) {
        for item in arr {
            tx.execute(
                "INSERT INTO puzzle_attempts(puzzle_id, solved, actions, result, created_at) VALUES (?1, ?2, ?3, ?4, COALESCE(?5, datetime('now')))",
                params![
                    item.get("puzzle_id").and_then(|x| x.as_str()).unwrap_or(""),
                    if item.get("solved").and_then(|x| x.as_bool()).unwrap_or(false) { 1 } else { 0 },
                    item.get("actions").and_then(|x| x.as_str()).unwrap_or("[]"),
                    item.get("result").and_then(|x| x.as_str()).unwrap_or("{}"),
                    item.get("created_at").and_then(|x| x.as_str())
                ],
            )?;
        }
    }
    if let Some(arr) = value.get("gauntlet_history").and_then(|v| v.as_array()) {
        for item in arr {
            tx.execute(
                "INSERT INTO gauntlet_history(run_id, gauntlet_id, wins, losses, trophy, created_at) VALUES (?1, ?2, ?3, ?4, ?5, COALESCE(?6, datetime('now')))",
                params![
                    item.get("run_id").and_then(|x| x.as_str()).unwrap_or(""),
                    item.get("gauntlet_id").and_then(|x| x.as_str()).unwrap_or(""),
                    item.get("wins").and_then(|x| x.as_i64()).unwrap_or(0),
                    item.get("losses").and_then(|x| x.as_i64()).unwrap_or(0),
                    if item.get("trophy").and_then(|x| x.as_bool()).unwrap_or(false) { 1 } else { 0 },
                    item.get("created_at").and_then(|x| x.as_str())
                ],
            )?;
        }
    }
    if let Some(arr) = value.get("trophies").and_then(|v| v.as_array()) {
        for item in arr {
            tx.execute(
                "INSERT INTO trophies(name, source, earned_at) VALUES (?1, ?2, COALESCE(?3, datetime('now')))",
                params![
                    item.get("name").and_then(|x| x.as_str()).unwrap_or(""),
                    item.get("source").and_then(|x| x.as_str()).unwrap_or(""),
                    item.get("earned_at").and_then(|x| x.as_str())
                ],
            )?;
        }
    }
    if let Some(arr) = value.get("planar_runs").and_then(|v| v.as_array()) {
        for item in arr {
            tx.execute(
                "INSERT INTO planar_runs(id, campaign_id, current_plane, conquered, moves, status, seed, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, COALESCE(?8, datetime('now')), COALESCE(?9, datetime('now')))",
                params![
                    item.get("id").and_then(|x| x.as_str()).unwrap_or(""),
                    item.get("campaign_id").and_then(|x| x.as_str()).unwrap_or(""),
                    item.get("current_plane").and_then(|x| x.as_str()).unwrap_or(""),
                    item.get("conquered").and_then(|x| x.as_str()).unwrap_or("[]"),
                    item.get("moves").and_then(|x| x.as_i64()).unwrap_or(0),
                    item.get("status").and_then(|x| x.as_str()).unwrap_or("in_progress"),
                    item.get("seed").and_then(|x| x.as_i64()).unwrap_or(1),
                    item.get("created_at").and_then(|x| x.as_str()),
                    item.get("updated_at").and_then(|x| x.as_str())
                ],
            )?;
        }
    }
    tx.commit()?;
    record_provenance(
        data_dir,
        &format!("profile_import:{}", file.display()),
        &sha,
        bytes.len(),
    )
    .map_err(ApiError::from)?;
    Ok(json!({
        "imported": true,
        "sha256": sha,
        "bytes": bytes.len(),
        "schema": "p07-profile-v1",
        "profile": profile_show(conn)?,
    }))
}

pub fn cards_search(
    conn: &Connection,
    q: Option<&str>,
    color: Option<&str>,
    card_type: Option<&str>,
    rarity: Option<&str>,
    limit: Option<usize>,
) -> ApiResult<Value> {
    let mut stmt = conn.prepare("SELECT id, name, data FROM cards ORDER BY id")?;
    let rows = stmt.query_map([], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
    })?;
    let q = q.map(|s| s.to_lowercase());
    let color = color.map(|s| s.to_uppercase());
    let card_type = card_type.map(|s| s.to_lowercase());
    let rarity = rarity.map(|s| s.to_lowercase());
    let mut all = Vec::new();
    for row in rows {
        let (id, name, data) = row?;
        let v: Value = serde_json::from_str(&data).unwrap_or(json!({"id": id, "name": name}));
        let summary = match fixtures::card_by_id(&id) {
            Some(card) => card.summary(),
            None => v.clone(),
        };
        if let Some(q) = &q {
            let hay = format!(
                "{} {} {} {}",
                name,
                summary.get("oracle_text").and_then(|x| x.as_str()).unwrap_or(""),
                summary.get("type_line").and_then(|x| x.as_str()).unwrap_or(""),
                summary.get("subtypes").cloned().unwrap_or(json!([]))
            )
            .to_lowercase();
            if !hay.contains(q) {
                continue;
            }
        }
        if let Some(color) = &color {
            let has = summary
                .get("colors")
                .and_then(|x| x.as_array())
                .map(|a| a.iter().any(|c| c.as_str().map(|s| s.to_uppercase()) == Some(color.clone().to_string())))
                .unwrap_or(false)
                || summary
                    .get("produces")
                    .and_then(|x| x.as_array())
                    .map(|a| a.iter().any(|c| c.as_str().map(|s| s.to_uppercase()) == Some(color.clone().to_string())))
                    .unwrap_or(false);
            if !has {
                continue;
            }
        }
        if let Some(t) = &card_type {
            let hay = summary
                .get("type_line")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_lowercase();
            if !hay.contains(t) {
                continue;
            }
        }
        if let Some(r) = &rarity {
            if summary.get("rarity").and_then(|x| x.as_str()).unwrap_or("").to_lowercase() != *r {
                continue;
            }
        }
        all.push(summary);
    }
    let total = all.len();
    let limited: Vec<Value> = all.into_iter().take(limit.unwrap_or(100).min(500)).collect();
    Ok(json!({"object": "list", "total_cards": total, "count": limited.len(), "cards": limited}))
}

pub fn card_get(conn: &Connection, key: &str) -> ApiResult<Value> {
    if let Some(card) = find_card(key) {
        return Ok(card.summary());
    }
    let lower = key.to_lowercase();
    let data: Option<String> = conn
        .query_row(
            "SELECT data FROM cards WHERE lower(id) = ?1 OR lower(name) = ?1",
            params![lower],
            |r| r.get(0),
        )
        .optional()?;
    match data {
        Some(text) => Ok(serde_json::from_str(&text)?),
        None => Err(ApiError::not_found(format!("card {key} not found"))),
    }
}

/// Return the raw fixture JSON line for byte-for-byte fixture comparison.
pub fn card_get_raw(conn: &Connection, key: &str) -> ApiResult<String> {
    let card = find_card(key).ok_or_else(|| ApiError::not_found(format!("card {key} not found")))?;
    let idx = fixtures::cards()
        .iter()
        .position(|c| c.id == card.id)
        .ok_or_else(|| ApiError::not_found(format!("card {key} not found")))?;
    let lines = fixtures::card_lines();
    let line = lines
        .get(idx)
        .ok_or_else(|| ApiError::internal("fixture card line missing"))?;
    let _ = conn;
    Ok(line.to_string())
}

pub fn cards_import(conn: &Connection, data_dir: &Path, file: &Path) -> ApiResult<Value> {
    let bytes = fs::read(file)?;
    let text = String::from_utf8(bytes.clone()).map_err(|e| ApiError::bad(format!("invalid UTF-8: {e}")))?;
    let mut imported = 0usize;
    for (lineno, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let value: Value = serde_json::from_str(line)
            .map_err(|e| ApiError::bad(format!("line {}: {e}", lineno + 1)))?;
        let id = value
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| ApiError::bad(format!("line {} missing id", lineno + 1)))?;
        let name = value
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| ApiError::bad(format!("line {} missing name", lineno + 1)))?;
        conn.execute(
            "INSERT OR REPLACE INTO cards(id, name, data) VALUES (?1, ?2, ?3)",
            params![id, name, line],
        )?;
        imported += 1;
    }
    let sha = sha256_hex(&bytes);
    record_provenance(
        data_dir,
        &format!("cards_import:{}", file.display()),
        &sha,
        bytes.len(),
    )
    .map_err(ApiError::from)?;
    Ok(json!({
        "imported": imported,
        "sha256": sha,
        "bytes": bytes.len(),
        "source": file.display().to_string(),
    }))
}

#[allow(dead_code)]
pub fn write_json_file(path: &Path, value: &Value) -> ApiResult<(usize, String)> {
    let text = serde_json::to_string_pretty(value)?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let mut file = fs::File::create(path)?;
    file.write_all(text.as_bytes())?;
    Ok((text.len(), sha256_hex(text.as_bytes())))
}
