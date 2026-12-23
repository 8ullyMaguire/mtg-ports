//! P10 — clean-room Gatherling tournament runner domain logic.

use crate::{PortErr, FIXTURE_CARDS, FIXTURE_FORMATS};
use anyhow::Result as AnyResult;
use port_core::{open_db, record_provenance, sha256_hex};
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub const MIGRATION: (&str, &str) = ("0001_init", include_str!("../migrations/0001_init.sql"));
pub const MIGRATION_MANA: (&str, &str) = ("0002_cards_mana", include_str!("../migrations/0002_cards_mana.sql"));
pub const PORT_ID: &str = "p10-gatherling";

pub fn now_unix() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

pub fn open_store(data_dir: &Path) -> AnyResult<Connection> {
    let conn = open_db(data_dir, &[MIGRATION, MIGRATION_MANA])?;
    seed_fixtures(&conn, data_dir)?;
    Ok(conn)
}

fn seed_fixtures(conn: &Connection, data_dir: &Path) -> AnyResult<()> {
    let card_count: i64 = conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))?;
    if card_count == 0 {
        let mut stmt = conn.prepare(
            "INSERT OR IGNORE INTO cards(name, scryfall_id, type_line, rarity, set_code, legalities, mana_cost, cmc)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )?;
        for line in FIXTURE_CARDS.lines().filter(|l| !l.trim().is_empty()) {
            let v: Value = serde_json::from_str(line)?;
            let name = v["name"].as_str().unwrap_or("").trim();
            if name.is_empty() {
                continue;
            }
            let legalities = serde_json::to_string(v.get("legalities").unwrap_or(&json!({})))?;
            stmt.execute(params![
                name,
                v["id"].as_str(),
                v["type_line"].as_str().unwrap_or(""),
                v["rarity"].as_str(),
                v["set"].as_str(),
                legalities,
                v["mana_cost"].as_str().unwrap_or(""),
                v["cmc"].as_f64().unwrap_or(0.0)
            ])?;
        }
        let hash = sha256_hex(FIXTURE_CARDS.as_bytes());
        conn.execute(
            "INSERT OR REPLACE INTO meta(key, value) VALUES('seed:cards', ?1)",
            params![hash],
        )?;
        let _ = record_provenance(data_dir, "embedded:fixtures/cards.jsonl", &hash, FIXTURE_CARDS.len());
    }
    let format_count: i64 = conn.query_row("SELECT COUNT(*) FROM formats", [], |r| r.get(0))?;
    if format_count == 0 {
        let formats: Value = serde_json::from_str(FIXTURE_FORMATS)?;
        let mut stmt = conn.prepare(
            "INSERT OR IGNORE INTO formats(name, singleton, commander, min_main_cards_allowed,
                max_main_cards_allowed, min_side_cards_allowed, max_side_cards_allowed, legality_key)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )?;
        if let Some(arr) = formats.as_array() {
            for f in arr {
                stmt.execute(params![
                    f["name"].as_str().unwrap_or(""),
                    f["singleton"].as_i64().unwrap_or(0),
                    f["commander"].as_i64().unwrap_or(0),
                    f["min_main_cards_allowed"].as_i64().unwrap_or(0),
                    f["max_main_cards_allowed"].as_i64().unwrap_or(2000),
                    f["min_side_cards_allowed"].as_i64().unwrap_or(0),
                    f["max_side_cards_allowed"].as_i64().unwrap_or(15),
                    f["legality_key"].as_str()
                ])?;
            }
        }
        let hash = sha256_hex(FIXTURE_FORMATS.as_bytes());
        conn.execute(
            "INSERT OR REPLACE INTO meta(key, value) VALUES('seed:formats', ?1)",
            params![hash],
        )?;
        let _ = record_provenance(data_dir, "embedded:fixtures/formats.json", &hash, FIXTURE_FORMATS.len());
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Players
// ---------------------------------------------------------------------------

fn sanitize_username(name: &str) -> String {
    name.trim().to_string()
}

pub fn player_exists(conn: &Connection, name: &str) -> Result<bool, PortErr> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM players WHERE lower(name)=lower(?1)",
        params![sanitize_username(name)],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

pub fn find_player_name(conn: &Connection, name: &str) -> Result<Option<String>, PortErr> {
    Ok(conn
        .query_row(
            "SELECT name FROM players WHERE lower(name)=lower(?1)",
            params![sanitize_username(name)],
            |r| r.get(0),
        )
        .optional()?)
}

pub fn player_register(
    conn: &Connection,
    name: &str,
    password: &str,
    email: Option<&str>,
    email_public: bool,
    timezone: f64,
    discord_id: Option<&str>,
    discord_handle: Option<&str>,
    mtgo: Option<&str>,
    mtga: Option<&str>,
    super_user: bool,
) -> Result<Value, PortErr> {
    let name = sanitize_username(name);
    if name.is_empty() {
        return Err(PortErr::bad("Player name is required"));
    }
    if name.contains(' ') {
        return Err(PortErr::bad("Player name may not contain spaces"));
    }
    if player_exists(conn, &name)? {
        return Err(PortErr::bad(format!("Player {name} already exists")));
    }
    let hash = if password.is_empty() { String::new() } else { sha256_hex(password.as_bytes()) };
    conn.execute(
        "INSERT INTO players(name, password_hash, email, email_privacy, timezone, discord_id,
            discord_handle, mtgo_username, mtga_username, super, verified)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 0)",
        params![
            name,
            hash,
            email.filter(|e| !e.is_empty()),
            if email_public { 1 } else { 0 },
            timezone,
            discord_id.filter(|s| !s.is_empty()),
            discord_handle.filter(|s| !s.is_empty()),
            mtgo.filter(|s| !s.is_empty()),
            mtga.filter(|s| !s.is_empty()),
            if super_user { 1 } else { 0 }
        ],
    )?;
    player_json(conn, &name, None)
}

pub fn player_update(
    conn: &Connection,
    name: &str,
    email: Option<&str>,
    email_public: Option<bool>,
    timezone: Option<f64>,
    discord_id: Option<&str>,
    discord_handle: Option<&str>,
    mtgo: Option<&str>,
    mtga: Option<&str>,
    verified: Option<bool>,
    super_user: Option<bool>,
) -> Result<Value, PortErr> {
    let canonical = find_player_name(conn, name)?.ok_or_else(|| PortErr::not_found(format!("No player named {name}")))?;
    if let Some(e) = email {
        conn.execute("UPDATE players SET email=?1 WHERE name=?2", params![e, canonical])?;
    }
    if let Some(v) = email_public {
        conn.execute("UPDATE players SET email_privacy=?1 WHERE name=?2", params![if v { 1 } else { 0 }, canonical])?;
    }
    if let Some(v) = timezone {
        conn.execute("UPDATE players SET timezone=?1 WHERE name=?2", params![v, canonical])?;
    }
    if let Some(v) = discord_id {
        conn.execute("UPDATE players SET discord_id=?1 WHERE name=?2", params![v, canonical])?;
    }
    if let Some(v) = discord_handle {
        conn.execute("UPDATE players SET discord_handle=?1 WHERE name=?2", params![v, canonical])?;
    }
    if let Some(v) = mtgo {
        conn.execute("UPDATE players SET mtgo_username=?1 WHERE name=?2", params![v, canonical])?;
    }
    if let Some(v) = mtga {
        conn.execute("UPDATE players SET mtga_username=?1 WHERE name=?2", params![v, canonical])?;
    }
    if let Some(v) = verified {
        conn.execute("UPDATE players SET verified=?1 WHERE name=?2", params![if v { 1 } else { 0 }, canonical])?;
    }
    if let Some(v) = super_user {
        conn.execute("UPDATE players SET super=?1 WHERE name=?2", params![if v { 1 } else { 0 }, canonical])?;
    }
    player_json(conn, &canonical, None)
}

pub fn player_json(conn: &Connection, name: &str, client: Option<i64>) -> Result<Value, PortErr> {
    let canonical = find_player_name(conn, name)?
        .ok_or_else(|| PortErr::not_found(format!("No player named {name}")))?;
    let row = conn.query_row(
        "SELECT name, verified, discord_id, discord_handle, mtga_username, mtgo_username,
                email, email_privacy, timezone, super, api_key_hash IS NOT NULL
           FROM players WHERE name=?1",
        params![canonical],
        |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, i64>(7)?,
                r.get::<_, f64>(8)?,
                r.get::<_, i64>(9)?,
                r.get::<_, i64>(10)?,
            ))
        },
    )?;
    let display_name = match client {
        Some(1) => row.5.clone().unwrap_or_else(|| row.0.clone()),
        Some(2) => row.4.clone().unwrap_or_else(|| row.0.clone()),
        _ => row.0.clone(),
    };
    Ok(json!({
        "name": row.0,
        "verified": row.1,
        "discord_id": row.2,
        "discord_handle": row.3,
        "mtga_username": row.4,
        "mtgo_username": row.5,
        "display_name": display_name,
        "email": row.6,
        "email_public": row.7 != 0,
        "timezone": row.8,
        "super": row.9 != 0,
        "has_api_key": row.10 != 0
    }))
}

pub fn player_generate_api_key(conn: &Connection, name: &str) -> Result<Value, PortErr> {
    let canonical = find_player_name(conn, name)?.ok_or_else(|| PortErr::not_found(format!("No player named {name}")))?;
    let seed = format!("{}:{}:{}", canonical, now_unix(), rand_like(&canonical));
    let key = sha256_hex(seed.as_bytes())[..32].to_string();
    let hash = sha256_hex(key.as_bytes());
    conn.execute("UPDATE players SET api_key_hash=?1 WHERE name=?2", params![hash, canonical])?;
    Ok(json!({"username": canonical, "key": key}))
}

pub fn rand_like(seed: &str) -> u64 {
    // Deterministic local entropy supplement; no network or hidden state.
    let mut h: u64 = 0xcbf29ce484222325;
    for b in seed.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h ^ (now_unix() as u64).rotate_left(17)
}

pub fn auth_check(conn: &Connection, username: &str, api_key: &str) -> Result<Option<String>, PortErr> {
    let canonical = find_player_name(conn, username)?;
    let Some(canonical) = canonical else {
        return Ok(None);
    };
    let stored: Option<String> = conn
        .query_row("SELECT api_key_hash FROM players WHERE name=?1", params![canonical], |r| r.get(0))
        .optional()?
        .flatten();
    let provided = sha256_hex(api_key.as_bytes());
    if stored.as_deref() == Some(provided.as_str()) {
        Ok(Some(canonical))
    } else {
        Ok(None)
    }
}

pub fn player_is_super(conn: &Connection, name: &str) -> Result<bool, PortErr> {
    let v: Option<i64> = conn
        .query_row(
            "SELECT super FROM players WHERE lower(name)=lower(?1)",
            params![name],
            |r| r.get(0),
        )
        .optional()?;
    Ok(v.unwrap_or(0) != 0)
}

pub fn players_list(conn: &Connection) -> Result<Value, PortErr> {
    let mut stmt = conn.prepare("SELECT name FROM players ORDER BY lower(name)")?;
    let names: Vec<String> = stmt.query_map([], |r| r.get(0))?.collect::<Result<Vec<_>, _>>()?;
    let mut out = Vec::new();
    for n in names {
        out.push(player_json(conn, &n, None)?);
    }
    Ok(json!({"players": out, "count": out.len()}))
}

// ---------------------------------------------------------------------------
// Series
// ---------------------------------------------------------------------------

pub fn series_exists(conn: &Connection, name: &str) -> Result<bool, PortErr> {
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM series WHERE name=?1", params![name], |r| r.get(0))?;
    Ok(n > 0)
}

pub fn series_create(
    conn: &Connection,
    name: &str,
    active: bool,
    day: &str,
    format: Option<&str>,
    master_link: Option<&str>,
    organizer: Option<&str>,
    mtgo_room: &str,
) -> Result<Value, PortErr> {
    let name = name.trim();
    if name.is_empty() {
        return Err(PortErr::bad("Series name is required"));
    }
    let room = mtgo_room.trim().trim_start_matches('#').to_string();
    if room.len() > 20 {
        return Err(PortErr::bad("MTGO room cannot be longer than 20 characters"));
    }
    if series_exists(conn, name)? {
        return Err(PortErr::bad(format!("Series {name} already exists")));
    }
    conn.execute(
        "INSERT INTO series(name, active, start_day, start_time, prereg_default, mtgo_room, season_format, season_master_link)
         VALUES (?1, ?2, ?3, '0:00:00', 1, ?4, ?5, ?6)",
        params![name, if active { 1 } else { 0 }, day, room, format, master_link],
    )?;
    if let Some(org) = organizer.filter(|s| !s.trim().is_empty()) {
        series_add_organizer(conn, name, org)?;
    }
    repr_series(conn, name)
}

pub fn series_add_organizer(conn: &Connection, series: &str, player: &str) -> Result<Value, PortErr> {
    if !series_exists(conn, series)? {
        return Err(PortErr::not_found(format!("Series {series} not found")));
    }
    let p = find_player_name(conn, player)?.ok_or_else(|| PortErr::not_found(format!("No player named {player}")))?;
    conn.execute(
        "INSERT OR IGNORE INTO series_organizers(series, player) VALUES (?1, ?2)",
        params![series, p],
    )?;
    Ok(json!({"success": true, "series": series, "organizer": p}))
}

pub fn series_remove_organizer(conn: &Connection, series: &str, player: &str) -> Result<Value, PortErr> {
    conn.execute(
        "DELETE FROM series_organizers WHERE series=?1 AND lower(player)=lower(?2)",
        params![series, player],
    )?;
    Ok(json!({"success": true, "series": series, "organizer": player}))
}

pub fn series_ban_player(conn: &Connection, series: &str, player: &str, reason: &str) -> Result<Value, PortErr> {
    if !series_exists(conn, series)? {
        return Err(PortErr::not_found(format!("Series {series} not found")));
    }
    conn.execute(
        "INSERT OR REPLACE INTO playerbans(series, player, date, reason) VALUES (?1, ?2, date('now'), ?3)",
        params![series, player, reason],
    )?;
    Ok(json!({"success": true, "series": series, "player": player, "banned": true, "reason": reason}))
}

pub fn series_unban_player(conn: &Connection, series: &str, player: &str) -> Result<Value, PortErr> {
    conn.execute(
        "DELETE FROM playerbans WHERE series=?1 AND lower(player)=lower(?2)",
        params![series, player],
    )?;
    Ok(json!({"success": true, "series": series, "player": player, "banned": false}))
}

pub fn series_is_banned(conn: &Connection, series: &str, player: &str) -> Result<bool, PortErr> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM playerbans WHERE series=?1 AND lower(player)=lower(?2)",
        params![series, player],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

pub fn series_is_organizer(conn: &Connection, series: &str, player: &str) -> Result<bool, PortErr> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM series_organizers WHERE series=?1 AND lower(player)=lower(?2)",
        params![series, player],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

pub fn repr_series(conn: &Connection, name: &str) -> Result<Value, PortErr> {
    let row = conn
        .query_row(
            "SELECT name, active, start_day, start_time, mtgo_room, season_format, season_master_link,
                    discord_guild_id, discord_channel_id, discord_channel_name, discord_guild_name
               FROM series WHERE name=?1",
            params![name],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, Option<String>>(7)?,
                    r.get::<_, Option<String>>(8)?,
                    r.get::<_, Option<String>>(9)?,
                    r.get::<_, Option<String>>(10)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| PortErr::not_found(format!("Series {name} not found")))?;
    let organizers: Vec<String> = conn
        .prepare("SELECT player FROM series_organizers WHERE series=?1 ORDER BY lower(player)")?
        .query_map(params![name], |r| r.get(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let banned: Vec<String> = conn
        .prepare("SELECT player FROM playerbans WHERE series=?1 ORDER BY lower(player)")?
        .query_map(params![name], |r| r.get(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let recent: Option<(i64, i64, i64, String)> = conn
        .query_row(
            "SELECT id, season, number, name FROM events WHERE series=?1
              ORDER BY (active=1 OR finalized=1) DESC, start DESC, season DESC, number DESC LIMIT 1",
            params![name],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let most = recent.as_ref();
    let season_format: Option<String> = conn
        .query_row(
            "SELECT COALESCE(season_format, (SELECT format FROM events WHERE series=?1 ORDER BY season DESC LIMIT 1)) FROM series WHERE name=?1",
            params![name],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    Ok(json!({
        "name": row.0,
        "active": row.1,
        "start_day": row.2,
        "start_time": row.3,
        "organizers": organizers,
        "banned_players": banned,
        "mtgo_room": row.4,
        "this_season_format": season_format,
        "this_season_master_link": row.6,
        "this_season_season": most.map(|m| m.1).unwrap_or(0),
        "discord_guild_id": row.7,
        "discord_channel_id": row.8,
        "discord_channel_name": row.9,
        "discord_guild_name": row.10,
        "most_recent_season": most.map(|m| m.1),
        "most_recent_number": most.map(|m| m.2),
        "most_recent_id": most.map(|m| m.0),
        "most_recent_event": most.map(|m| m.3.clone())
    }))
}

pub fn series_list(conn: &Connection) -> Result<Value, PortErr> {
    let mut stmt = conn.prepare("SELECT name FROM series ORDER BY lower(name)")?;
    let names: Vec<String> = stmt.query_map([], |r| r.get(0))?.collect::<Result<Vec<_>, _>>()?;
    let mut list = Vec::new();
    for n in names {
        list.push(repr_series(conn, &n)?);
    }
    Ok(json!({"series": list, "count": list.len()}))
}

// ---------------------------------------------------------------------------
// Events
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct EventSpec {
    pub name: String,
    pub series: String,
    pub season: i64,
    pub number: i64,
    pub format: String,
    pub host: String,
    pub cohost: Option<String>,
    pub start: Option<String>,
    pub mainrounds: i64,
    pub mainstruct: String,
    pub finalrounds: i64,
    pub finalstruct: String,
    pub kvalue: i64,
    pub client: i64,
    pub threadurl: String,
    pub metaurl: String,
    pub reporturl: String,
    pub prereg_allowed: i64,
    pub player_reportable: i64,
    pub player_reported_draws: i64,
    pub player_editdecks: i64,
    pub prereg_cap: i64,
    pub private_decks: i64,
    pub private_finals: i64,
    pub late_entry_limit: i64,
    pub private: i64,
}

pub fn event_exists(conn: &Connection, name_or_id: &str) -> Result<bool, PortErr> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM events WHERE name=?1 OR CAST(id AS TEXT)=?1",
        params![name_or_id],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

pub fn event_canonical(conn: &Connection, name_or_id: &str) -> Result<String, PortErr> {
    conn.query_row(
        "SELECT name FROM events WHERE name=?1 OR CAST(id AS TEXT)=?1",
        params![name_or_id],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(|| PortErr::not_found(format!("Event {name_or_id} not found")))
}

fn format_row(conn: &Connection, format: &str) -> Result<Option<(i64, i64, i64, i64, Option<String>)>, PortErr> {
    Ok(conn
        .query_row(
            "SELECT singleton, min_main_cards_allowed, max_main_cards_allowed, min_side_cards_allowed, legality_key
               FROM formats WHERE name=?1",
            params![format],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?)
}

pub fn event_create(conn: &Connection, spec: &EventSpec) -> Result<Value, PortErr> {
    let series = spec.series.trim();
    if series.is_empty() || !series_exists(conn, series)? {
        return Err(PortErr::bad(format!("Invalid series {}", spec.series)));
    }
    if !format_row(conn, &spec.format)?.is_some() {
        return Err(PortErr::bad(format!("Invalid format {}", spec.format)));
    }
    let host = find_player_name(conn, &spec.host)?
        .ok_or_else(|| PortErr::bad(format!("Invalid host {}", spec.host)))?;
    let cohost = match spec.cohost.as_deref().filter(|s| !s.trim().is_empty()) {
        Some(c) => Some(find_player_name(conn, c)?
            .ok_or_else(|| PortErr::bad(format!("Invalid cohost {c}")))?),
        None => None,
    };
    let client = if spec.client == 0 { 1 } else { spec.client };
    if !(1..=3).contains(&client) {
        return Err(PortErr::bad(format!("Invalid client {}", spec.client)));
    }
    let kvalue = if spec.kvalue == 0 { 16 } else { spec.kvalue };
    let mut name = spec.name.trim().to_string();
    let mut season = spec.season;
    let mut number = spec.number;
    if season == 0 && number == 0 {
        let recent: Option<(i64, i64)> = conn
            .query_row(
                "SELECT season, number FROM events WHERE series=?1 ORDER BY start DESC, season DESC, number DESC LIMIT 1",
                params![series],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        season = recent.map(|r| r.0).unwrap_or(0);
        number = recent.map(|r| r.1 + 1).unwrap_or(1);
    }
    if name.is_empty() {
        name = format!("{} {}.{:02}", series, season, number);
    }
    if event_exists(conn, &name)? {
        return Err(PortErr::bad(format!("Event {name} already exists")));
    }
    let start = spec.start.clone().unwrap_or_else(|| "2030-01-01 18:00".to_string());
    let mainrounds = if spec.mainrounds == 0 { 3 } else { spec.mainrounds };
    let mainstruct = if spec.mainstruct.trim().is_empty() { "Swiss".to_string() } else { spec.mainstruct.clone() };
    let finalstruct = if spec.finalstruct.trim().is_empty() { "Single Elimination".to_string() } else { spec.finalstruct.clone() };
    conn.execute(
        "INSERT INTO events(name, series, season, number, format, host, cohost, start, kvalue, active,
            finalized, current_round, mainrounds, mainstruct, finalrounds, finalstruct, threadurl,
            metaurl, reporturl, prereg_allowed, player_reportable, player_reported_draws,
            player_editdecks, prereg_cap, private_decks, private_finals, late_entry_limit, private, client)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,0,0,0,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26)",
        params![
            name, series, season, number, spec.format, host, cohost, start, kvalue,
            mainrounds, mainstruct, spec.finalrounds, finalstruct, spec.threadurl, spec.metaurl,
            spec.reporturl, spec.prereg_allowed, spec.player_reportable, spec.player_reported_draws,
            spec.player_editdecks, spec.prereg_cap, spec.private_decks, spec.private_finals,
            spec.late_entry_limit, spec.private, client
        ],
    )?;
    conn.execute(
        "INSERT INTO subevents(parent, rounds, timing, type) VALUES (?1, ?2, 1, ?3)",
        params![name, mainrounds, mainstruct],
    )?;
    conn.execute(
        "INSERT INTO subevents(parent, rounds, timing, type) VALUES (?1, ?2, 2, ?3)",
        params![name, spec.finalrounds, finalstruct],
    )?;
    repr_event(conn, &name)
}

fn subevent_id(conn: &Connection, event: &str, timing: i64) -> Result<i64, PortErr> {
    let id: Option<i64> = conn
        .query_row(
            "SELECT id FROM subevents WHERE parent=?1 AND timing=?2 ORDER BY id LIMIT 1",
            params![event, timing],
            |r| r.get(0),
        )
        .optional()?;
    id.ok_or_else(|| PortErr::bad(format!("Event {event} has no subevent timing {timing}")))
}

fn event_row(conn: &Connection, name_or_id: &str) -> Result<Map<String, Value>, PortErr> {
    let name = event_canonical(conn, name_or_id)?;
    let row = conn.query_row(
        "SELECT id, name, series, season, number, format, host, cohost, start, kvalue, active,
                finalized, current_round, mainrounds, mainstruct, finalrounds, finalstruct,
                threadurl, metaurl, reporturl, prereg_allowed, player_reportable, player_reported_draws,
                player_editdecks, prereg_cap, private_decks, private_finals, late_entry_limit, private, client
           FROM events WHERE name=?1",
        params![name],
        |r| {
            let mut m = Map::new();
            m.insert("id".into(), json!(r.get::<_, i64>(0)?));
            m.insert("name".into(), json!(r.get::<_, String>(1)?));
            m.insert("series".into(), json!(r.get::<_, String>(2)?));
            m.insert("season".into(), json!(r.get::<_, i64>(3)?));
            m.insert("number".into(), json!(r.get::<_, i64>(4)?));
            m.insert("format".into(), json!(r.get::<_, String>(5)?));
            m.insert("host".into(), json!(r.get::<_, String>(6)?));
            m.insert("cohost".into(), json!(r.get::<_, Option<String>>(7)?));
            m.insert("start".into(), json!(r.get::<_, String>(8)?));
            m.insert("kvalue".into(), json!(r.get::<_, i64>(9)?));
            m.insert("active".into(), json!(r.get::<_, i64>(10)?));
            m.insert("finalized".into(), json!(r.get::<_, i64>(11)?));
            m.insert("current_round".into(), json!(r.get::<_, i64>(12)?));
            m.insert("mainrounds".into(), json!(r.get::<_, i64>(13)?));
            m.insert("mainstruct".into(), json!(r.get::<_, String>(14)?));
            m.insert("finalrounds".into(), json!(r.get::<_, i64>(15)?));
            m.insert("finalstruct".into(), json!(r.get::<_, String>(16)?));
            m.insert("threadurl".into(), json!(r.get::<_, String>(17)?));
            m.insert("metaurl".into(), json!(r.get::<_, String>(18)?));
            m.insert("reporturl".into(), json!(r.get::<_, String>(19)?));
            m.insert("prereg_allowed".into(), json!(r.get::<_, i64>(20)?));
            m.insert("player_reportable".into(), json!(r.get::<_, i64>(21)?));
            m.insert("player_reported_draws".into(), json!(r.get::<_, i64>(22)?));
            m.insert("player_editdecks".into(), json!(r.get::<_, i64>(23)?));
            m.insert("prereg_cap".into(), json!(r.get::<_, i64>(24)?));
            m.insert("private_decks".into(), json!(r.get::<_, i64>(25)?));
            m.insert("private_finals".into(), json!(r.get::<_, i64>(26)?));
            m.insert("late_entry_limit".into(), json!(r.get::<_, i64>(27)?));
            m.insert("private".into(), json!(r.get::<_, i64>(28)?));
            m.insert("client".into(), json!(r.get::<_, i64>(29)?));
            Ok(m)
        },
    )?;
    Ok(row)
}

pub fn event_auth_check(conn: &Connection, event: &str, player: &str) -> Result<bool, PortErr> {
    if player_is_super(conn, player)? {
        return Ok(true);
    }
    let row = event_row(conn, event)?;
    let host = row["host"].as_str().unwrap_or("");
    let cohost = row["cohost"].as_str().unwrap_or("");
    if host.eq_ignore_ascii_case(player) || cohost.eq_ignore_ascii_case(player) {
        return Ok(true);
    }
    let series = row["series"].as_str().unwrap_or("");
    if !series.is_empty() && series_is_organizer(conn, series, player)? {
        return Ok(true);
    }
    Ok(false)
}

pub fn repr_deck(conn: &Connection, deck_id: i64) -> Result<Value, PortErr> {
    let row = conn
        .query_row(
            "SELECT id, playername, name, archetype, notes, format FROM decks WHERE id=?1",
            params![deck_id],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                ))
            },
        )
        .optional()?;
    let Some((id, playername, name, archetype, notes, format)) = row else {
        return Ok(json!({"id": 0, "found": 0}));
    };
    let eventname: Option<String> = conn
        .query_row(
            "SELECT e.name FROM entries en JOIN events e ON e.id=en.event_id WHERE en.deck_id=?1 LIMIT 1",
            params![id],
            |r| r.get(0),
        )
        .optional()?;
    let main_map = deck_cards(conn, id, 0)?;
    let side_map = deck_cards(conn, id, 1)?;
    let errors: Vec<String> = conn
        .prepare("SELECT error FROM deckerrors WHERE deck=?1 ORDER BY rowid")?
        .query_map(params![id], |r| r.get(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let main_count: i64 = main_map.values().sum();
    let side_count: i64 = side_map.values().sum();
    Ok(json!({
        "id": id,
        "found": 1,
        "playername": playername,
        "name": name,
        "archetype": archetype,
        "notes": notes,
        "format": format,
        "eventname": eventname,
        "maindeck": main_map,
        "sideboard": side_map,
        "maindeck_count": main_count,
        "sideboard_count": side_count,
        "errors": errors,
        "valid": errors.is_empty()
    }))
}

fn deck_cards(conn: &Connection, deck_id: i64, side: i64) -> Result<BTreeMap<String, i64>, PortErr> {
    let mut stmt = conn.prepare(
        "SELECT card, qty FROM deckcontents WHERE deck=?1 AND issideboard=?2 ORDER BY qty DESC, lower(card)",
    )?;
    let mut map = BTreeMap::new();
    let rows = stmt.query_map(params![deck_id, side], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
    for row in rows {
        let (c, q) = row?;
        map.insert(c, q);
    }
    Ok(map)
}

pub fn parse_cards_with_quantity(text: &str) -> BTreeMap<String, i64> {
    let mut out: BTreeMap<String, i64> = BTreeMap::new();
    for raw in text.replace('|', "\n").lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let bytes = line.as_bytes();
        let mut idx = 0;
        while idx < bytes.len() && bytes[idx].is_ascii_digit() {
            idx += 1;
        }
        if idx == 0 {
            continue;
        }
        let qty: i64 = line[..idx].parse().unwrap_or(0);
        if qty <= 0 {
            continue;
        }
        let mut rest = line[idx..].trim_start();
        if rest.starts_with('x') || rest.starts_with('X') {
            rest = rest[1..].trim_start();
        }
        if rest.is_empty() {
            continue;
        }
        let mut card = rest.trim().to_string();
        // Strip collector suffix " (SET) 123" like upstream parseCardsWithQuantity.
        if let Some(rp) = card.rfind(')') {
            if let Some(lp) = card[..rp].rfind(" (") {
                let after = card[rp + 1..].trim();
                if !after.is_empty() && after.chars().all(|c| c.is_ascii_digit()) {
                    card = card[..lp].trim().to_string();
                }
            }
        }
        if card.is_empty() {
            continue;
        }
        *out.entry(normalise_card_name(&card)).or_insert(0) += qty;
    }
    out
}

pub fn normalise_card_name(name: &str) -> String {
    // Clean-room subset of upstream punctuation/folding normalisation.
    let s = name
        .replace('—', "-")
        .replace('–', "-")
        .replace('’', "'")
        .replace(" // ", "/")
        .replace("//", "/");
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn canonical_card(conn: &Connection, name: &str) -> Result<Option<(String, String, Value)>, PortErr> {
    let row = conn
        .query_row(
            "SELECT name, type_line, legalities FROM cards WHERE lower(name)=lower(?1) LIMIT 1",
            params![name],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)),
        )
        .optional()?;
    Ok(row.map(|(n, t, l)| {
        let v: Value = serde_json::from_str(&l).unwrap_or_else(|_| json!({}));
        (n, t, v)
    }))
}

fn is_basic_land(type_line: &str) -> bool {
    type_line.to_lowercase().contains("basic land")
}

pub fn save_deck(
    conn: &Connection,
    event: Option<&str>,
    player: &str,
    format: Option<&str>,
    deck_name: &str,
    archetype: &str,
    notes: &str,
    main_text: &str,
    side_text: &str,
    existing_deck_id: Option<i64>,
) -> Result<Value, PortErr> {
    let player_name = find_player_name(conn, player)?.unwrap_or_else(|| player.to_string());
    let event_name = match event {
        Some(e) => Some(event_canonical(conn, e)?),
        None => None,
    };
    let event_id: Option<i64> = match &event_name {
        Some(e) => Some(conn.query_row("SELECT id FROM events WHERE name=?1", params![e], |r| r.get(0))?),
        None => None,
    };
    let deck_format = if let Some(f) = format {
        f.to_string()
    } else if let Some(e) = &event_name {
        conn.query_row("SELECT format FROM events WHERE name=?1", params![e], |r| r.get(0))?
    } else {
        return Err(PortErr::bad("Format is required"));
    };
    let Some((singleton, min_main, max_main, _min_side, legality_key)) = format_row(conn, &deck_format)? else {
        return Err(PortErr::bad(format!("Invalid format {deck_format}")));
    };
    let main = parse_cards_with_quantity(main_text);
    let side = parse_cards_with_quantity(side_text);
    let mut errors: Vec<String> = Vec::new();
    let mut main_canon: BTreeMap<String, i64> = BTreeMap::new();
    let mut side_canon: BTreeMap<String, i64> = BTreeMap::new();
    let mut main_legal: Vec<(String, i64, String)> = Vec::new();
    let mut side_legal: Vec<(String, i64, String)> = Vec::new();
    let mut main_counts: HashMap<String, i64> = HashMap::new();

    for (card, amt) in &main {
        let Some((canon, type_line, legalities)) = canonical_card(conn, card)? else {
            errors.push(format!("Could not find card in database, did you make a typo?: {card}"));
            continue;
        };
        let basic = is_basic_land(&type_line);
        if let Some(key) = legality_key.as_deref() {
            let status = legalities.get(key).and_then(|v| v.as_str()).unwrap_or("not_legal");
            if status != "legal" {
                errors.push(format!("Maindeck card: {amt} {canon} is banned in {deck_format}"));
            }
        }
        if singleton != 0 && !basic && *amt > 1 {
            errors.push(format!(
                "Singleton formats allow only one of any card, except basic lands. You entered {amt} {canon} in your maindeck."
            ));
        } else if singleton == 0 && !basic && *amt > 4 {
            errors.push(format!(
                "No more than four of any card is allowed in this format, except basic lands. You entered {amt} {canon} in your maindeck."
            ));
        }
        *main_canon.entry(canon.clone()).or_insert(0) += *amt;
        *main_counts.entry(canon.clone()).or_insert(0) += *amt;
        main_legal.push((canon, *amt, type_line));
    }
    for (card, amt) in &side {
        let Some((canon, type_line, legalities)) = canonical_card(conn, card)? else {
            errors.push(format!("Could not find card in database, did you make a typo?: {card}"));
            continue;
        };
        let basic = is_basic_land(&type_line);
        if let Some(key) = legality_key.as_deref() {
            let status = legalities.get(key).and_then(|v| v.as_str()).unwrap_or("not_legal");
            if status != "legal" {
                errors.push(format!("Sideboard card: {amt} {canon} is banned in {deck_format}"));
            }
        }
        if singleton != 0 && !basic && *amt > 1 {
            errors.push(format!(
                "Singleton formats allow only one of any card, except basic lands. You entered {amt} {canon} in your sideboard."
            ));
        } else if singleton == 0 && !basic {
            let combined = main_counts.get(&canon).copied().unwrap_or(0) + *amt;
            if combined > 4 {
                errors.push(format!(
                    "No more than four of any card is allowed in this format, except basic lands. You entered {amt} {canon} in your sideboard and {} in your mainboard.",
                    main_counts.get(&canon).copied().unwrap_or(0)
                ));
            }
        }
        *side_canon.entry(canon.clone()).or_insert(0) += *amt;
        side_legal.push((canon, *amt, type_line));
    }
    let main_total: i64 = main_canon.values().sum();
    if min_main > 0 && main_total < min_main {
        errors.push(format!("This format requires a minimum of {min_main} Maindeck Cards"));
    } else if max_main > 0 && main_total > max_main {
        errors.push(format!("This format allows a maximum of {max_main} Maindeck Cards"));
    }
    let deck_name = if deck_name.trim().is_empty() { "Temp" } else { deck_name.trim() };
    let archetype = if archetype.trim().is_empty() { "Unclassified" } else { archetype.trim() };

    let deck_id = if let Some(id) = existing_deck_id {
        conn.execute(
            "UPDATE decks SET name=?1, archetype=?2, notes=?3, format=?4 WHERE id=?5",
            params![deck_name, archetype, notes, deck_format, id],
        )?;
        id
    } else {
        conn.execute(
            "INSERT INTO decks(name, archetype, playername, format, notes, created_date)
             VALUES (?1, ?2, ?3, ?4, ?5, datetime('now'))",
            params![deck_name, archetype, player_name, deck_format, notes],
        )?;
        conn.last_insert_rowid()
    };
    if let (Some(eid), Some(ename)) = (event_id, &event_name) {
        // Event must know the entry; if missing, create it.
        conn.execute(
            "INSERT OR IGNORE INTO entries(event_id, player, registered_at) VALUES (?1, ?2, datetime('now'))",
            params![eid, player_name],
        )?;
        conn.execute(
            "UPDATE entries SET deck_id=?1 WHERE event_id=?2 AND lower(player)=lower(?3)",
            params![deck_id, eid, player_name],
        )?;
        // Late entry into active event gets a standings row.
        let active: i64 = conn.query_row("SELECT active FROM events WHERE name=?1", params![ename], |r| r.get(0))?;
        if active == 1 {
            conn.execute(
                "INSERT OR IGNORE INTO standings(event, player, active) VALUES (?1, ?2, 1)",
                params![ename, player_name],
            )?;
        }
    }
    conn.execute("DELETE FROM deckcontents WHERE deck=?1", params![deck_id])?;
    conn.execute("DELETE FROM deckerrors WHERE deck=?1", params![deck_id])?;
    let mut stmt = conn.prepare("INSERT INTO deckcontents(deck, card, qty, issideboard) VALUES (?1, ?2, ?3, ?4)")?;
    for (card, qty) in &main_canon {
        stmt.execute(params![deck_id, card, qty, 0])?;
    }
    for (card, qty) in &side_canon {
        stmt.execute(params![deck_id, card, qty, 1])?;
    }
    let mut err_stmt = conn.prepare("INSERT INTO deckerrors(deck, error) VALUES (?1, ?2)")?;
    for e in &errors {
        err_stmt.execute(params![deck_id, e])?;
    }
    repr_deck(conn, deck_id)
}

pub fn event_add_player(
    conn: &Connection,
    event: &str,
    player: &str,
    decklist: Option<&str>,
    sideboard: Option<&str>,
    archetype: Option<&str>,
    deck_name: Option<&str>,
) -> Result<Value, PortErr> {
    let event_name = event_canonical(conn, event)?;
    let player_trim = player.trim();
    if player_trim.is_empty() {
        return Err(PortErr::bad("Player name required"));
    }
    let series: String = conn.query_row("SELECT series FROM events WHERE name=?1", params![event_name], |r| r.get(0))?;
    if series_is_banned(conn, &series, player_trim)? {
        return Ok(json!({"success": false, "error": "Player is banned from the series", "player": player_trim}));
    }
    let canonical_player = match find_player_name(conn, player_trim)? {
        Some(p) => p,
        None => {
            let n: i64 = conn.query_row("SELECT COUNT(*) FROM players WHERE lower(name)=lower(?1)", params![player_trim], |r| r.get(0))?;
            if n == 0 {
                conn.execute(
                    "INSERT INTO players(name, password_hash, super, verified) VALUES (?1, '', 0, 0)",
                    params![player_trim],
                )?;
            }
            player_trim.to_string()
        }
    };
    let event_id: i64 = conn.query_row("SELECT id FROM events WHERE name=?1", params![event_name], |r| r.get(0))?;
    let existing: i64 = conn.query_row(
        "SELECT COUNT(*) FROM entries WHERE event_id=?1 AND lower(player)=lower(?2)",
        params![event_id, canonical_player],
        |r| r.get(0),
    )?;
    let added = existing == 0;
    if added {
        conn.execute(
            "INSERT INTO entries(event_id, player, registered_at) VALUES (?1, ?2, datetime('now'))",
            params![event_id, canonical_player],
        )?;
        let active: i64 = conn.query_row("SELECT active FROM events WHERE name=?1", params![event_name], |r| r.get(0))?;
        if active == 1 {
            conn.execute(
                "INSERT OR IGNORE INTO standings(event, player, active) VALUES (?1, ?2, 1)",
                params![event_name, canonical_player],
            )?;
        }
    }
    let mut deck_val: Option<Value> = None;
    if let Some(text) = decklist.filter(|s| !s.trim().is_empty()) {
        let existing_deck: Option<i64> = conn
            .query_row(
                "SELECT deck_id FROM entries WHERE event_id=?1 AND lower(player)=lower(?2)",
                params![event_id, canonical_player],
                |r| r.get::<_, Option<i64>>(0),
            )
            .optional()?
            .flatten();
        let player_for_deck = if existing_deck.is_some() {
            // Updating existing deck keeps original owner; allowed for same player.
            canonical_player.clone()
        } else {
            canonical_player.clone()
        };
        let deck = save_deck(
            conn,
            Some(&event_name),
            &player_for_deck,
            None,
            deck_name.unwrap_or("Temp"),
            archetype.unwrap_or("Unclassified"),
            "",
            text,
            sideboard.unwrap_or(""),
            existing_deck,
        );
        deck_val = Some(deck?);
    }
    let player_json = player_json(conn, &canonical_player, None)?;
    Ok(json!({
        "success": true,
        "added": added,
        "player": player_json["name"],
        "verified": player_json["verified"],
        "event_running": conn.query_row("SELECT active FROM events WHERE name=?1", params![event_name], |r| r.get::<_, i64>(0))? == 1,
        "deck": deck_val
    }))
}

pub fn event_remove_player(conn: &Connection, event: &str, player: &str) -> Result<Value, PortErr> {
    let event_name = event_canonical(conn, event)?;
    let event_id: i64 = conn.query_row("SELECT id FROM events WHERE name=?1", params![event_name], |r| r.get(0))?;
    let entry: Option<(Option<i64>,)> = conn
        .query_row(
            "SELECT deck_id FROM entries WHERE event_id=?1 AND lower(player)=lower(?2)",
            params![event_id, player],
            |r| Ok((r.get(0)?,)),
        )
        .optional()?;
    let Some((deck_id,)) = entry else {
        return Ok(json!({"success": true, "player": player, "removed": false}));
    };
    conn.execute("DELETE FROM entries WHERE event_id=?1 AND lower(player)=lower(?2)", params![event_id, player])?;
    conn.execute("DELETE FROM standings WHERE event=?1 AND lower(player)=lower(?2)", params![event_name, player])?;
    if let Some(did) = deck_id {
        let matches: i64 = conn.query_row(
            "SELECT COUNT(*) FROM matches m JOIN subevents s ON s.id=m.subevent WHERE s.parent=?1 AND lower(m.playera)=lower(?2) AND m.result<>'P'",
            params![event_name, player],
            |r| r.get(0),
        )?;
        if matches == 0 {
            conn.execute("DELETE FROM deckcontents WHERE deck=?1", params![did])?;
            conn.execute("DELETE FROM deckerrors WHERE deck=?1", params![did])?;
            conn.execute("DELETE FROM decks WHERE id=?1", params![did])?;
        }
    }
    Ok(json!({"success": true, "player": player, "removed": true}))
}

pub fn event_drop_player(conn: &Connection, event: &str, player: &str, round: Option<i64>) -> Result<Value, PortErr> {
    let event_name = event_canonical(conn, event)?;
    let current_round: i64 = conn.query_row("SELECT current_round FROM events WHERE name=?1", params![event_name], |r| r.get(0))?;
    let rnd = round.unwrap_or(current_round);
    conn.execute(
        "UPDATE entries SET drop_round=?1 WHERE event_id=(SELECT id FROM events WHERE name=?2) AND lower(player)=lower(?3)",
        params![rnd, event_name, player],
    )?;
    conn.execute(
        "UPDATE standings SET active=0 WHERE event=?1 AND lower(player)=lower(?2)",
        params![event_name, player],
    )?;
    Ok(json!({"success": true, "player": player, "eventname": event_name, "round": current_round}))
}

pub fn event_undrop_player(conn: &Connection, event: &str, player: &str) -> Result<Value, PortErr> {
    let event_name = event_canonical(conn, event)?;
    conn.execute(
        "UPDATE entries SET drop_round=0 WHERE event_id=(SELECT id FROM events WHERE name=?1) AND lower(player)=lower(?2)",
        params![event_name, player],
    )?;
    conn.execute(
        "UPDATE standings SET active=1 WHERE event=?1 AND lower(player)=lower(?2)",
        params![event_name, player],
    )?;
    Ok(json!({"success": true, "player": player, "eventname": event_name}))
}

pub fn event_reset(conn: &Connection, event: &str) -> Result<Value, PortErr> {
    let event_name = event_canonical(conn, event)?;
    let main = subevent_id(conn, &event_name, 1)?;
    let finals = subevent_id(conn, &event_name, 2)?;
    conn.execute("DELETE FROM standings WHERE event=?1", params![event_name])?;
    conn.execute("DELETE FROM matches WHERE subevent=?1 OR subevent=?2", params![main, finals])?;
    conn.execute("UPDATE entries SET medal='dot' WHERE event_id=(SELECT id FROM events WHERE name=?1)", params![event_name])?;
    conn.execute("UPDATE events SET current_round=0, active=0, finalized=0 WHERE name=?1", params![event_name])?;
    Ok(json!({"success": true, "event": event_name, "reset": true}))
}

pub fn event_start(conn: &Connection, event: &str, precheck: bool) -> Result<Value, PortErr> {
    let event_name = event_canonical(conn, event)?;
    let event = event_row(conn, &event_name)?;
    if event["active"].as_i64().unwrap_or(0) == 1 || event["finalized"].as_i64().unwrap_or(0) == 1 {
        return Err(PortErr::bad(format!("Event {event_name} has already started")));
    }
    let mut stmt = conn.prepare(
        "SELECT en.player, en.deck_id FROM entries en WHERE en.event_id=?1 ORDER BY en.registered_at, lower(en.player)",
    )?;
    let event_id = event["id"].as_i64().unwrap_or(0);
    let entries: Vec<(String, Option<i64>)> = stmt
        .query_map(params![event_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    if entries.is_empty() {
        return Err(PortErr::bad("Event has no registered players"));
    }
    let mut started = Vec::new();
    for (player, deck_id) in entries {
        let valid = match deck_id {
            Some(did) => {
                let deck = repr_deck(conn, did)?;
                deck["valid"].as_bool().unwrap_or(false)
            }
            None => false,
        };
        if precheck && !valid {
            continue;
        }
        conn.execute(
            "INSERT OR IGNORE INTO standings(event, player, active, seed) VALUES (?1, ?2, 1, 127)",
            params![event_name, player],
        )?;
        started.push(player);
    }
    if started.is_empty() {
        return Err(PortErr::bad("No registered players with valid decks"));
    }
    // Pair round 1 and mark event active.
    pair_next_round(conn, &event_name)?;
    conn.execute("UPDATE events SET active=1 WHERE name=?1", params![event_name])?;
    repr_event(conn, &event_name)
}

pub fn event_finalize(conn: &Connection, event: &str) -> Result<Value, PortErr> {
    let event_name = event_canonical(conn, event)?;
    conn.execute("UPDATE events SET active=0, finalized=1 WHERE name=?1", params![event_name])?;
    assign_medals_by_standings(conn, &event_name)?;
    calc_event_ratings(conn, &event_name)?;
    repr_event(conn, &event_name)
}

pub fn event_set_finalists(
    conn: &Connection,
    event: &str,
    win: &str,
    second: Option<&str>,
    t4: &[String],
    t8: &[String],
) -> Result<Value, PortErr> {
    let event_name = event_canonical(conn, event)?;
    let event_id: i64 = conn.query_row("SELECT id FROM events WHERE name=?1", params![event_name], |r| r.get(0))?;
    conn.execute("UPDATE entries SET medal='dot' WHERE event_id=?1", params![event_id])?;
    let set_medal = |p: &str, medal: &str| -> Result<(), PortErr> {
        conn.execute(
            "UPDATE entries SET medal=?1 WHERE event_id=?2 AND lower(player)=lower(?3)",
            params![medal, event_id, p],
        )?;
        Ok(())
    };
    set_medal(win, "1st")?;
    if let Some(s) = second {
        if !s.is_empty() {
            set_medal(s, "2nd")?;
        }
    }
    for p in t4 {
        if !p.is_empty() {
            set_medal(p, "t4")?;
        }
    }
    for p in t8 {
        if !p.is_empty() {
            set_medal(p, "t8")?;
        }
    }
    Ok(json!({"success": true, "event": event_name, "finalists": finalists_json(conn, &event_name)?}))
}

fn assign_medals_by_standings(conn: &Connection, event: &str) -> Result<(), PortErr> {
    let standings = standings_rows(conn, event)?;
    if standings.is_empty() {
        return Ok(());
    }
    let players: Vec<String> = standings
        .iter()
        .map(|s| s["player"].as_str().unwrap_or("").to_string())
        .collect();
    let n = players.len();
    let medal_count = if n < 8 { 2 } else if n < 16 { 4 } else { 8 };
    let win = players[0].clone();
    let second = players.get(1).cloned();
    let t4 = if medal_count >= 4 { players.get(2..4).unwrap_or(&[]).to_vec() } else { vec![] };
    let t8 = if medal_count >= 8 { players.get(4..8).unwrap_or(&[]).to_vec() } else { vec![] };
    let event_name = event.to_string();
    event_set_finalists(conn, &event_name, &win, second.as_deref(), &t4, &t8)?;
    Ok(())
}

pub fn finalists_json(conn: &Connection, event: &str) -> Result<Vec<Value>, PortErr> {
    let event_id: i64 = conn.query_row("SELECT id FROM events WHERE name=?1", params![event], |r| r.get(0))?;
    let mut stmt = conn.prepare(
        "SELECT medal, player, deck_id FROM entries WHERE event_id=?1 AND medal != 'dot' ORDER BY medal, lower(player)",
    )?;
    let rows: Vec<Value> = stmt
        .query_map(params![event_id], |r| {
            Ok(json!({
                "medal": r.get::<_, String>(0)?,
                "player": r.get::<_, String>(1)?,
                "deck": r.get::<_, Option<i64>>(2)?
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn get_matches(conn: &Connection, event: &str) -> Result<Vec<Value>, PortErr> {
    let mut stmt = conn.prepare(
        "SELECT m.id, m.playera, m.playera_wins, m.playera_losses, m.playerb, m.playerb_wins,
                m.playerb_losses, m.round, m.result, m.verification, s.timing
           FROM matches m JOIN subevents s ON s.id=m.subevent JOIN events e ON e.name=s.parent
          WHERE e.name=?1 ORDER BY s.timing, m.round, m.id",
    )?;
    let mainrounds: i64 = conn.query_row("SELECT mainrounds FROM events WHERE name=?1", params![event], |r| r.get(0))?;
    let rows = stmt
        .query_map(params![event], |r| {
            let timing: i64 = r.get(10)?;
            let round: i64 = r.get(7)?;
            let display_round = if timing == 2 { round + mainrounds } else { round };
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "playera": r.get::<_, String>(1)?,
                "playera_wins": r.get::<_, i64>(2)?,
                "playera_losses": r.get::<_, i64>(3)?,
                "playerb": r.get::<_, String>(4)?,
                "playerb_wins": r.get::<_, i64>(5)?,
                "playerb_losses": r.get::<_, i64>(6)?,
                "round": display_round,
                "raw_round": round,
                "timing": timing,
                "result": r.get::<_, String>(8)?,
                "verification": r.get::<_, String>(9)?,
                "report_submitted_a": (r.get::<_, i64>(2)? + r.get::<_, i64>(3)?) > 0,
                "report_submitted_b": (r.get::<_, i64>(5)? + r.get::<_, i64>(6)?) > 0
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn repr_event(conn: &Connection, name_or_id: &str) -> Result<Value, PortErr> {
    let name = event_canonical(conn, name_or_id)?;
    let mut base = event_row(conn, &name)?;
    let series = base["series"].as_str().unwrap_or("").to_string();
    let client = base["client"].as_i64().unwrap_or(1);
    base.insert("client".into(), json!(match client { 1 => json!("mtgo"), 2 => json!("arena"), 3 => json!("paper"), other => json!(other) }));
    base.insert("client_id".into(), json!(client));
    let mtgo_room: String = conn
        .query_row("SELECT mtgo_room FROM series WHERE name=?1", params![series], |r| r.get(0))
        .optional()?
        .unwrap_or_default();
    base.insert("mtgo_room".into(), json!(mtgo_room));
    let matches = get_matches(conn, &name)?;
    let mut unreported: Vec<String> = Vec::new();
    let mut waiting_on: Vec<String> = Vec::new();
    if !matches.is_empty() {
        let mut last_round = -1i64;
        for m in &matches {
            let round = m["round"].as_i64().unwrap_or(0);
            if round != last_round {
                unreported.clear();
                waiting_on.clear();
                last_round = round;
            }
            if m["verification"].as_str() != Some("verified") {
                let a = m["playera"].as_str().unwrap_or("").to_string();
                let b = m["playerb"].as_str().unwrap_or("").to_string();
                let sa = m["report_submitted_a"].as_bool().unwrap_or(false);
                let sb = m["report_submitted_b"].as_bool().unwrap_or(false);
                if !sa && !unreported.contains(&a) { unreported.push(a.clone()); }
                if !sb && !unreported.contains(&b) { unreported.push(b.clone()); }
                if !sa && sb && !waiting_on.contains(&a) { waiting_on.push(a); }
                if sa && !sb && !waiting_on.contains(&b) { waiting_on.push(b); }
            }
        }
        base.insert("matches".into(), json!(matches));
        base.insert("unreported".into(), json!(unreported));
        base.insert("waiting_on".into(), json!(waiting_on));
    }
    let finalized = base["finalized"].as_i64().unwrap_or(0);
    if finalized == 1 {
        let mut decks = Vec::new();
        let mut stmt = conn.prepare("SELECT deck_id FROM entries WHERE event_id=(SELECT id FROM events WHERE name=?1) AND deck_id IS NOT NULL ORDER BY deck_id")?;
        let ids: Vec<i64> = stmt.query_map(params![name], |r| r.get(0))?.collect::<Result<Vec<_>, _>>()?;
        for id in ids {
            decks.push(repr_deck(conn, id)?);
        }
        base.insert("decks".into(), json!(decks));
    }
    base.insert("finalists".into(), json!(finalists_json(conn, &name)?));
    let standings = standings_rows(conn, &name)?;
    let mut players = Vec::new();
    for s in &standings {
        if let Some(p) = s["player"].as_str() {
            if player_exists(conn, p)? {
                players.push(player_json(conn, p, Some(client))?);
            }
        }
    }
    base.insert("standings".into(), json!(standings));
    base.insert("players".into(), json!(players));
    let mut entries = Vec::new();
    let mut stmt = conn.prepare(
        "SELECT player, deck_id, medal, drop_round, initial_byes, initial_seed FROM entries
          WHERE event_id=(SELECT id FROM events WHERE name=?1) ORDER BY medal, lower(player)",
    )?;
    let rows = stmt.query_map(params![name], |r| {
        Ok(json!({
            "player": r.get::<_, String>(0)?,
            "deck": r.get::<_, Option<i64>>(1)?,
            "medal": r.get::<_, String>(2)?,
            "drop_round": r.get::<_, i64>(3)?,
            "initial_byes": r.get::<_, i64>(4)?,
            "initial_seed": r.get::<_, i64>(5)?
        }))
    })?;
    for row in rows {
        entries.push(row?);
    }
    base.insert("entries".into(), json!(entries));
    Ok(Value::Object(base))
}

pub fn event_list(conn: &Connection, series: Option<&str>, format: Option<&str>, season: Option<i64>) -> Result<Value, PortErr> {
    let mut sql = String::from("SELECT name FROM events WHERE 1=1");
    let mut args: Vec<String> = Vec::new();
    if let Some(s) = series.filter(|s| !s.is_empty()) {
        sql.push_str(" AND series=?");
        args.push(s.to_string());
    }
    if let Some(f) = format.filter(|s| !s.is_empty()) {
        sql.push_str(" AND format=?");
        args.push(f.to_string());
    }
    if let Some(sn) = season {
        sql.push_str(&format!(" AND season={sn}"));
    }
    sql.push_str(" ORDER BY start DESC, id DESC");
    let mut stmt = conn.prepare(&sql)?;
    let names: Vec<String> = stmt
        .query_map(params_from_iter(args.iter()), |r| r.get(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut events = Vec::new();
    for n in names {
        events.push(repr_event(conn, &n)?);
    }
    Ok(json!({"events": events, "count": events.len()}))
}

// ---------------------------------------------------------------------------
// Pairings and rounds
// ---------------------------------------------------------------------------

fn pairing_order(conn: &Connection, event: &str) -> Result<Vec<(String, i64, i64, f64, f64, f64)>, PortErr> {
    let mut stmt = conn.prepare(
        "SELECT player, COALESCE(score,0), COALESCE(byes,0), COALESCE(OP_Match,0), COALESCE(PL_Game,0), COALESCE(OP_Game,0)
           FROM standings WHERE event=?1 AND active=1
          ORDER BY score DESC, OP_Match DESC, PL_Game DESC, OP_Game DESC, lower(player)",
    )?;
    let rows = stmt
        .query_map(params![event], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn prior_opponents(conn: &Connection, event: &str, player: &str) -> Result<HashMap<String, i64>, PortErr> {
    let mut stmt = conn.prepare(
        "SELECT m.playera, m.playerb FROM matches m JOIN subevents s ON s.id=m.subevent
          WHERE s.parent=?1 AND m.result <> 'P' AND m.result <> 'BYE'
            AND (lower(m.playera)=lower(?2) OR lower(m.playerb)=lower(?2))",
    )?;
    let mut map = HashMap::new();
    let rows = stmt.query_map(params![event, player], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    for row in rows {
        let (a, b) = row?;
        let opp = if a.eq_ignore_ascii_case(player) { b } else { a };
        if !opp.eq_ignore_ascii_case(player) {
            *map.entry(opp.to_lowercase()).or_insert(0) += 1;
        }
    }
    Ok(map)
}

pub fn add_pairing(
    conn: &Connection,
    event: &str,
    round: i64,
    player_a: &str,
    player_b: &str,
    result: &str,
) -> Result<Value, PortErr> {
    add_pairing_inner(conn, event, round, player_a, player_b, result, true)
}

fn add_pairing_inner(
    conn: &Connection,
    event: &str,
    round: i64,
    player_a: &str,
    player_b: &str,
    result: &str,
    auto_resolve: bool,
) -> Result<Value, PortErr> {
    let event_name = event_canonical(conn, event)?;
    let mainrounds: i64 = conn.query_row("SELECT mainrounds FROM events WHERE name=?1", params![event_name], |r| r.get(0))?;
    let (sub, raw_round) = if round > mainrounds {
        (subevent_id(conn, &event_name, 2)?, round - mainrounds)
    } else {
        (subevent_id(conn, &event_name, 1)?, round)
    };
    let (res, a_wins, b_wins, verification) = match result {
        "2-0" => ("A", 2, 0, "verified"),
        "2-1" => ("A", 2, 1, "verified"),
        "0-2" => ("B", 0, 2, "verified"),
        "1-2" => ("B", 1, 2, "verified"),
        "D" | "draw" => ("D", 1, 1, "verified"),
        "P" | "paired" => ("P", 0, 0, "unverified"),
        "BYE" => ("BYE", 0, 0, "verified"),
        _ => return Err(PortErr::bad("unexpected value for res.  Expected one of [2-0, 2-1, 1-2, 0-2, D, P].")),
    };
    let (pa, pb) = if res == "BYE" { (player_a, player_a) } else { (player_a, player_b) };
    if !player_exists(conn, pa)? {
        return Err(PortErr::bad(format!("Player {pa} not found")));
    }
    if !player_exists(conn, pb)? {
        return Err(PortErr::bad(format!("Player {pb} not found")));
    }
    conn.execute(
        "INSERT INTO matches(subevent, round, playera, playerb, result, playera_wins, playera_losses,
            playera_draws, playerb_wins, playerb_losses, playerb_draws, verification)
         VALUES (?1,?2,?3,?4,?5,?6,?7,0,?8,?9,0,?10)",
        params![sub, raw_round, pa, pb, res, a_wins, b_wins, b_wins, a_wins, verification],
    )?;
    let id = conn.last_insert_rowid();
    // Ensure standings rows exist.
    for p in [pa, pb] {
        conn.execute(
            "INSERT OR IGNORE INTO standings(event, player, active) VALUES (?1, ?2, 1)",
            params![event_name, p],
        )?;
    }
    let m = match_json_by_id(conn, id)?;
    if auto_resolve && res != "P" {
        recalculate_standings(conn, &event_name)?;
        resolve_round(conn, &event_name)?;
    }
    Ok(json!({"success": true, "match": m}))
}

fn match_json_by_id(conn: &Connection, id: i64) -> Result<Value, PortErr> {
    let m = conn
        .query_row(
            "SELECT m.id, m.playera, m.playerb, m.round, m.result, m.verification,
                    m.playera_wins, m.playera_losses, m.playerb_wins, m.playerb_losses, s.timing
               FROM matches m JOIN subevents s ON s.id=m.subevent WHERE m.id=?1",
            params![id],
            |r| {
                Ok(json!({
                    "id": r.get::<_, i64>(0)?,
                    "playera": r.get::<_, String>(1)?,
                    "playerb": r.get::<_, String>(2)?,
                    "round": r.get::<_, i64>(3)?,
                    "result": r.get::<_, String>(4)?,
                    "verification": r.get::<_, String>(5)?,
                    "playera_wins": r.get::<_, i64>(6)?,
                    "playera_losses": r.get::<_, i64>(7)?,
                    "playerb_wins": r.get::<_, i64>(8)?,
                    "playerb_losses": r.get::<_, i64>(9)?,
                    "timing": r.get::<_, i64>(10)?
                }))
            },
        )
        .optional()?
        .ok_or_else(|| PortErr::not_found(format!("Match {id} not found")))?;
    Ok(m)
}

pub fn pair_next_round(conn: &Connection, event: &str) -> Result<Value, PortErr> {
    let event_name = event_canonical(conn, event)?;
    let row = event_row(conn, &event_name)?;
    let current_round = row["current_round"].as_i64().unwrap_or(0);
    let mainrounds = row["mainrounds"].as_i64().unwrap_or(0);
    let finalrounds = row["finalrounds"].as_i64().unwrap_or(0);
    let total = mainrounds + finalrounds;
    if current_round >= total {
        return Err(PortErr::bad("Event has no remaining rounds"));
    }
    let round = current_round + 1;
    let structure = if round > mainrounds {
        row["finalstruct"].as_str().unwrap_or("Single Elimination").to_string()
    } else {
        row["mainstruct"].as_str().unwrap_or("Swiss").to_string()
    };
    // In Swiss/League, pair by standings. For single elimination use standings seed order too.
    let players = pairing_order(conn, &event_name)?;
    let mut unmatched: Vec<(String, i64)> = players.iter().map(|p| (p.0.clone(), p.1)).collect();
    if unmatched.is_empty() {
        return Err(PortErr::bad("No active players to pair"));
    }
    // Initial byes from entries.
    for (p, _) in unmatched.clone() {
        let initial_byes: i64 = conn
            .query_row(
                "SELECT COALESCE(initial_byes,0) FROM entries WHERE event_id=(SELECT id FROM events WHERE name=?1) AND lower(player)=lower(?2)",
                params![event_name, p],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0);
        if initial_byes >= round {
            add_pairing_inner(conn, &event_name, round, &p, &p, "BYE", false)?;
            unmatched.retain(|(x, _)| !x.eq_ignore_ascii_case(&p));
        }
    }
    let mut bye_player: Option<String> = None;
    if unmatched.len() % 2 == 1 {
        let prior_bye: HashSet<String> = conn
            .prepare("SELECT playerb FROM matches m JOIN subevents s ON s.id=m.subevent WHERE s.parent=?1 AND m.result='BYE'")?
            .query_map(params![event_name], |r| r.get::<_, String>(0))?
            .collect::<Result<HashSet<_>, _>>()?;
        let candidate = unmatched
            .iter()
            .rev()
            .find(|(p, _)| !prior_bye.contains(&p.to_lowercase()))
            .or_else(|| unmatched.last())
            .cloned();
        if let Some((p, _)) = candidate {
            add_pairing_inner(conn, &event_name, round, &p, &p, "BYE", false)?;
            bye_player = Some(p.clone());
            unmatched.retain(|(x, _)| !x.eq_ignore_ascii_case(&p));
        }
    }
    let mut pairings = Vec::new();
    while !unmatched.is_empty() {
        let (a, _a_score) = unmatched.remove(0);
        let a_opps = prior_opponents(conn, &event_name, &a)?;
        let mut best_idx = 0usize;
        let mut best_key: Option<(i64, i64, i64)> = None;
        for (idx, (b, b_score)) in unmatched.iter().enumerate() {
            let rematches = a_opps.get(&b.to_lowercase()).copied().unwrap_or(0);
            let opp_score = unmatched[idx].1;
            let key = (rematches, (opp_score - b_score).abs(), -(idx as i64));
            if best_key.as_ref().map(|k| key < *k).unwrap_or(true) {
                best_key = Some(key);
                best_idx = idx;
            }
        }
        let (b, _) = unmatched.remove(best_idx);
        let added = add_pairing_inner(conn, &event_name, round, &a, &b, "P", false)?;
        pairings.push(added["match"].clone());
    }
    conn.execute("UPDATE events SET current_round=?1 WHERE name=?2", params![round, event_name])?;
    Ok(json!({
        "success": true,
        "event": event_name,
        "round": round,
        "structure": structure,
        "bye": bye_player,
        "matches": pairings
    }))
}

pub fn event_repair_round(conn: &Connection, event: &str) -> Result<Value, PortErr> {
    let event_name = event_canonical(conn, event)?;
    let current_round: i64 = conn.query_row("SELECT current_round FROM events WHERE name=?1", params![event_name], |r| r.get(0))?;
    if current_round <= 0 {
        return Err(PortErr::bad("No round to repair"));
    }
    let mainrounds: i64 = conn.query_row("SELECT mainrounds FROM events WHERE name=?1", params![event_name], |r| r.get(0))?;
    let (sub, raw_round) = if current_round > mainrounds {
        (subevent_id(conn, &event_name, 2)?, current_round - mainrounds)
    } else {
        (subevent_id(conn, &event_name, 1)?, current_round)
    };
    conn.execute("DELETE FROM matches WHERE subevent=?1 AND round=?2", params![sub, raw_round])?;
    conn.execute("UPDATE events SET current_round=?1 WHERE name=?2", params![current_round - 1, event_name])?;
    recalculate_standings(conn, &event_name)?;
    pair_next_round(conn, &event_name)
}

pub fn resolve_round(conn: &Connection, event: &str) -> Result<Value, PortErr> {
    let event_name = event_canonical(conn, event)?;
    let row = event_row(conn, &event_name)?;
    if row["active"].as_i64().unwrap_or(0) != 1 || row["finalized"].as_i64().unwrap_or(0) == 1 {
        return Ok(json!({"resolved": false, "reason": "event not active"}));
    }
    let current_round = row["current_round"].as_i64().unwrap_or(0);
    let mainrounds = row["mainrounds"].as_i64().unwrap_or(0);
    let finalrounds = row["finalrounds"].as_i64().unwrap_or(0);
    let total = mainrounds + finalrounds;
    if current_round == 0 {
        return Ok(json!({"resolved": false, "reason": "no round"}));
    }
    let (sub, raw_round) = if current_round > mainrounds {
        (subevent_id(conn, &event_name, 2)?, current_round - mainrounds)
    } else {
        (subevent_id(conn, &event_name, 1)?, current_round)
    };
    let unresolved: i64 = conn.query_row(
        "SELECT COUNT(*) FROM matches WHERE subevent=?1 AND round=?2 AND verification != 'verified'",
        params![sub, raw_round],
        |r| r.get(0),
    )?;
    if unresolved > 0 {
        return Ok(json!({"resolved": false, "unresolved": unresolved}));
    }
    recalculate_standings(conn, &event_name)?;
    if current_round < total {
        let paired = pair_next_round(conn, &event_name)?;
        Ok(json!({"resolved": true, "next_round": paired}))
    } else {
        conn.execute("UPDATE events SET active=0, finalized=1 WHERE name=?1", params![event_name])?;
        assign_medals_by_standings(conn, &event_name)?;
        calc_event_ratings(conn, &event_name)?;
        Ok(json!({
            "resolved": true,
            "finalized": true,
            "event": event_name,
            "finalists": finalists_json(conn, &event_name)?,
            "standings": standings_rows(conn, &event_name)?
        }))
    }
}

pub fn match_report(conn: &Connection, match_id: i64, player_letter: &str, result: &str) -> Result<Value, PortErr> {
    let current: Option<(String, String, String, i64, i64, i64, i64, i64, String)> = conn
        .query_row(
            "SELECT m.result, m.playera, m.playerb, m.playera_wins, m.playera_losses,
                    m.playerb_wins, m.playerb_losses, m.subevent, e.name
               FROM matches m JOIN subevents s ON s.id=m.subevent JOIN events e ON e.name=s.parent
              WHERE m.id=?1",
            params![match_id],
            |r| {
                Ok((
                    r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?,
                ))
            },
        )
        .optional()?;
    let Some((res, _pa, _pb, _aw, _al, _bw, _bl, _sub, event_name)) = current else {
        return Err(PortErr::not_found(format!("Match {match_id} not found")));
    };
    if res != "P" {
        return Ok(json!({"success": false, "error": "Match is not in progress", "match": match_json_by_id(conn, match_id)?}));
    }
    let (wins, losses) = match result {
        "W20" => (2, 0),
        "W21" => (2, 1),
        "L20" => (0, 2),
        "L21" => (1, 2),
        "D" => (1, 1),
        _ => return Err(PortErr::bad(format!("Invalid result: {result}"))),
    };
    let letter = player_letter.to_ascii_lowercase();
    if letter == "a" {
        conn.execute(
            "UPDATE matches SET playera_wins=?1, playera_losses=?2 WHERE id=?3",
            params![wins, losses, match_id],
        )?;
    } else if letter == "b" {
        conn.execute(
            "UPDATE matches SET playerb_wins=?1, playerb_losses=?2 WHERE id=?3",
            params![wins, losses, match_id],
        )?;
    } else {
        return Err(PortErr::bad("player must be 'a' or 'b'"));
    }
    let (aw2, al2, bw2, bl2): (i64, i64, i64, i64) = conn.query_row(
        "SELECT playera_wins, playera_losses, playerb_wins, playerb_losses FROM matches WHERE id=?1",
        params![match_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    let mut verified = false;
    if (aw2 + al2) > 0 && (bw2 + bl2) > 0 {
        if aw2 == bl2 && bw2 == al2 {
            let final_res = if aw2 > bw2 { "A" } else if bw2 > aw2 { "B" } else { "D" };
            conn.execute(
                "UPDATE matches SET verification='verified', result=?1 WHERE id=?2",
                params![final_res, match_id],
            )?;
            verified = true;
        } else {
            conn.execute("UPDATE matches SET verification='failed' WHERE id=?1", params![match_id])?;
        }
    }
    let mut resolution = Value::Null;
    if verified {
        resolution = resolve_round(conn, &event_name)?;
    }
    Ok(json!({
        "success": true,
        "verified": verified,
        "match": match_json_by_id(conn, match_id)?,
        "resolution": resolution
    }))
}

// ---------------------------------------------------------------------------
// Standings and tiebreaks
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
struct Acc {
    active: i64,
    score: i64,
    matches_played: i64,
    matches_won: i64,
    draws: i64,
    games_won: i64,
    games_played: i64,
    byes: i64,
    _seed: i64,
}

pub fn recalculate_standings(conn: &Connection, event: &str) -> Result<(), PortErr> {
    let event_name = event_canonical(conn, event)?;
    let mainid = subevent_id(conn, &event_name, 1)?;
    let row = event_row(conn, &event_name)?;
    let mainstruct = row["mainstruct"].as_str().unwrap_or("Swiss").to_string();
    let finalstruct = row["finalstruct"].as_str().unwrap_or("Single Elimination").to_string();
    let mut acc: HashMap<String, Acc> = HashMap::new();
    let mut names: Vec<String> = Vec::new();
    { // existing standings rows
        let mut stmt = conn.prepare("SELECT player, active, seed FROM standings WHERE event=?1")?;
        let rows = stmt.query_map(params![event_name], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))?;
        for row in rows {
            let (p, a, s) = row?;
            names.push(p.clone());
            acc.insert(p.to_lowercase(), Acc { active: a, _seed: s, ..Default::default() });
        }
    }
    let matches: Vec<(String, String, String, i64, i64, i64, i64, i64, String)> = {
        let mut stmt = conn.prepare(
            "SELECT m.playera, m.playerb, m.result, m.round, m.playera_wins, m.playera_losses,
                    m.playerb_wins, m.playerb_losses, s.type
               FROM matches m JOIN subevents s ON s.id=m.subevent JOIN events e ON e.name=s.parent
              WHERE e.name=?1 AND m.result <> 'P' ORDER BY s.timing, m.round, m.id",
        )?;
        let rows = stmt.query_map(params![event_name], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?))
        })?;
        let collected = rows.collect::<Result<Vec<_>, _>>()?;
        collected
    };
    for (a, b, result, _round, aw, al, bw, bl, stype) in matches {
        let al = al; let bw = bw;
        let a_key = a.to_lowercase();
        let b_key = b.to_lowercase();
        acc.entry(a_key.clone()).or_insert_with(|| { names.push(a.clone()); Acc { active: 1, _seed: 127, ..Default::default() } });
        acc.entry(b_key.clone()).or_insert_with(|| { names.push(b.clone()); Acc { active: 1, _seed: 127, ..Default::default() } });
        let structure = if stype == mainstruct || stype.is_empty() { mainstruct.clone() } else if stype == finalstruct { finalstruct.clone() } else { stype.clone() };
        if result == "BYE" {
            if let Some(e) = acc.get_mut(&a_key) {
                e.score += 3;
                e.byes += 1;
                e.matches_won += 1;
            }
            continue;
        }
        if result == "D" || (result == "A" && aw == bw) || (result == "B" && aw == bw) {
            if let Some(e) = acc.get_mut(&a_key) { e.score += 1; e.draws += 1; }
            if let Some(e) = acc.get_mut(&b_key) { e.score += 1; e.draws += 1; }
        } else if result == "A" {
            if let Some(e) = acc.get_mut(&a_key) { e.score += 3; e.matches_won += 1; }
            if structure == "Single Elimination" {
                if let Some(e) = acc.get_mut(&b_key) { e.active = 0; }
            }
        } else if result == "B" {
            if let Some(e) = acc.get_mut(&b_key) { e.score += 3; e.matches_won += 1; }
            if structure == "Single Elimination" {
                if let Some(e) = acc.get_mut(&a_key) { e.active = 0; }
            }
        } else {
            continue;
        }
        let games = aw + al;
        if let Some(e) = acc.get_mut(&a_key) {
            if structure != "Single Elimination" { e.matches_played += 1; }
            e.games_played += games;
            e.games_won += aw;
        }
        if let Some(e) = acc.get_mut(&b_key) {
            if structure != "Single Elimination" { e.matches_played += 1; }
            e.games_played += games;
            e.games_won += bw;
        }
        let _ = (bw, bl);
    }
    // Base stats write.
    for name in &names {
        let key = name.to_lowercase();
        let a = acc.get(&key).cloned().unwrap_or_default();
        conn.execute(
            "UPDATE standings SET active=?1, score=?2, matches_played=?3, matches_won=?4, draws=?5,
                games_won=?6, games_played=?7, byes=?8 WHERE event=?9 AND lower(player)=lower(?10)",
            params![a.active, a.score, a.matches_played, a.matches_won, a.draws, a.games_won, a.games_played, a.byes, event_name, name],
        )?;
    }
    // Opponent queries per player, using main subevent like upstream Standings::updateStandings(event, mainid).
    let snapshot = acc;
    for name in &names {
        let key = name.to_lowercase();
        let me = snapshot.get(&key).cloned().unwrap_or_default();
        let mut opp_keys: Vec<String> = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT playera, playerb FROM matches WHERE subevent=?1 AND result <> 'P' AND result <> 'BYE'
                    AND (lower(playera)=lower(?2) OR lower(playerb)=lower(?2))",
            )?;
            let rows = stmt.query_map(params![mainid, name], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            for row in rows {
                let (a, b) = row?;
                let opp = if a.eq_ignore_ascii_case(name) { b } else { a };
                opp_keys.push(opp.to_lowercase());
            }
        }
        let mut omw = 0.0f64;
        let mut ogw = 0.0f64;
        let n = opp_keys.len() as f64;
        for ok in &opp_keys {
            let opp = snapshot.get(ok).cloned().unwrap_or_default();
            let pct = if opp.byes > 0 {
                if opp.matches_played != 0 {
                    let opp_score = (opp.matches_won - opp.byes) as f64 + (opp.draws as f64 * 0.333);
                    let mut p = opp_score / opp.matches_played as f64;
                    if p < 0.33 { p = 0.33; }
                    p
                } else { 0.33 }
            } else if opp.matches_played != 0 {
                let mut p = (opp.matches_won as f64 + (opp.draws as f64 * 0.333)) / opp.matches_played as f64;
                if p < 0.33 { p = 0.33; }
                p
            } else { 0.33 };
            omw += pct;
            if opp.games_played != 0 {
                ogw += opp.games_won as f64 / opp.games_played as f64;
            }
        }
        let (op_match, pl_game, op_game) = if me.games_played == 0 {
            let default = if me.score > 0 { 0.33 } else { 0.0 };
            (default, default, default)
        } else {
            (
                if n > 0.0 { omw / n } else { 0.0 },
                me.games_won as f64 / me.games_played as f64,
                if n > 0.0 { ogw / n } else { 0.0 },
            )
        };
        conn.execute(
            "UPDATE standings SET OP_Match=?1, PL_Game=?2, OP_Game=?3 WHERE event=?4 AND lower(player)=lower(?5)",
            params![op_match, pl_game, op_game, event_name, name],
        )?;
    }
    Ok(())
}

fn round6(v: f64) -> f64 {
    (v * 1_000_000.0).round() / 1_000_000.0
}

pub fn standings_rows(conn: &Connection, event: &str) -> Result<Vec<Value>, PortErr> {
    let event_name = event_canonical(conn, event)?;
    let mut stmt = conn.prepare(
        "SELECT player, active, score, matches_played, matches_won, draws, games_won, games_played,
                byes, OP_Match, PL_Game, OP_Game, seed
           FROM standings WHERE event=?1
          ORDER BY score DESC, OP_Match DESC, PL_Game DESC, OP_Game DESC, lower(player)",
    )?;
    let rows = stmt
        .query_map(params![event_name], |r| {
            Ok(json!({
                "player": r.get::<_, String>(0)?,
                "active": r.get::<_, i64>(1)?,
                "score": r.get::<_, i64>(2)?,
                "matches_played": r.get::<_, i64>(3)?,
                "matches_won": r.get::<_, i64>(4)?,
                "draws": r.get::<_, i64>(5)?,
                "games_won": r.get::<_, i64>(6)?,
                "games_played": r.get::<_, i64>(7)?,
                "byes": r.get::<_, i64>(8)?,
                "OP_Match": round6(r.get::<_, f64>(9)?),
                "PL_Game": round6(r.get::<_, f64>(10)?),
                "OP_Game": round6(r.get::<_, f64>(11)?),
                "seed": r.get::<_, i64>(12)?
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut out = Vec::new();
    for (idx, mut r) in rows.into_iter().enumerate() {
        if let Some(obj) = r.as_object_mut() {
            obj.insert("rank".into(), json!(idx + 1));
        }
        out.push(r);
    }
    Ok(out)
}

pub fn event_standings(conn: &Connection, event: &str, recalc: bool) -> Result<Value, PortErr> {
    let event_name = event_canonical(conn, event)?;
    if recalc {
        recalculate_standings(conn, &event_name)?;
    }
    let standings = standings_rows(conn, &event_name)?;
    Ok(json!({"event": event_name, "standings": standings}))
}

pub fn rounds_summary(conn: &Connection, event: &str) -> Result<Value, PortErr> {
    let event_name = event_canonical(conn, event)?;
    let matches = get_matches(conn, &event_name)?;
    let mut rounds: BTreeMap<i64, Vec<Value>> = BTreeMap::new();
    for m in matches {
        let r = m["round"].as_i64().unwrap_or(0);
        rounds.entry(r).or_default().push(m);
    }
    let mut out = Vec::new();
    for (r, ms) in rounds {
        let verified = ms.iter().filter(|m| m["verification"].as_str() == Some("verified")).count();
        out.push(json!({"round": r, "matches": ms, "total": ms.len(), "verified": verified, "complete": verified == ms.len() && !ms.is_empty()}));
    }
    let row = event_row(conn, &event_name)?;
    Ok(json!({
        "event": event_name,
        "current_round": row["current_round"],
        "total_rounds": row["mainrounds"].as_i64().unwrap_or(0) + row["finalrounds"].as_i64().unwrap_or(0),
        "active": row["active"],
        "finalized": row["finalized"],
        "rounds": out
    }))
}

pub fn series_season_standings(conn: &Connection, series: &str, season: i64) -> Result<Value, PortErr> {
    if !series_exists(conn, series)? {
        return Err(PortErr::not_found(format!("Series {series} not found")));
    }
    let mut stmt = conn.prepare(
        "SELECT e.name, e.id FROM events e WHERE e.series=?1 AND e.season=?2 ORDER BY e.start",
    )?;
    let events: Vec<(String, i64)> = stmt
        .query_map(params![series, season], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut table: HashMap<String, (i64, i64, i64, i64, i64, HashSet<String>)> = HashMap::new();
    for (ename, _eid) in &events {
        let rows = standings_rows(conn, ename)?;
        for s in rows {
            let p = s["player"].as_str().unwrap_or("").to_string();
            let entry = table.entry(p.clone()).or_insert((0, 0, 0, 0, 0, HashSet::new()));
            entry.0 += s["score"].as_i64().unwrap_or(0);
            entry.1 += s["matches_won"].as_i64().unwrap_or(0);
            entry.2 += (s["matches_played"].as_i64().unwrap_or(0) - s["matches_won"].as_i64().unwrap_or(0) - s["draws"].as_i64().unwrap_or(0)).max(0);
            entry.3 += s["draws"].as_i64().unwrap_or(0);
            entry.4 += s["byes"].as_i64().unwrap_or(0);
            entry.5.insert(ename.clone());
        }
        let mut stmt2 = conn.prepare("SELECT player, adjustment FROM season_points WHERE event=?1")?;
        let rows = stmt2.query_map(params![ename], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?.collect::<Result<Vec<_>, _>>()?;
        for (p, adj) in rows {
            let entry = table.entry(p.clone()).or_insert((0, 0, 0, 0, 0, HashSet::new()));
            entry.0 += adj;
            entry.5.insert(ename.clone());
        }
    }
    let mut list: Vec<Value> = table
        .into_iter()
        .map(|(player, (points, wins, losses, draws, byes, evs))| {
            json!({
                "player": player,
                "points": points,
                "wins": wins,
                "losses": losses,
                "draws": draws,
                "byes": byes,
                "events": evs.len(),
                "event_names": evs.into_iter().collect::<Vec<_>>()
            })
        })
        .collect();
    list.sort_by(|a, b| {
        b["points"].as_i64().cmp(&a["points"].as_i64())
            .then_with(|| a["player"].as_str().unwrap_or("").to_lowercase().cmp(&b["player"].as_str().unwrap_or("").to_lowercase()))
    });
    for (i, r) in list.iter_mut().enumerate() {
        if let Some(o) = r.as_object_mut() {
            o.insert("rank".into(), json!(i + 1));
        }
    }
    Ok(json!({"series": series, "season": season, "events": events.len(), "standings": list}))
}

pub fn set_season_points(
    conn: &Connection,
    series: &str,
    season: i64,
    event: &str,
    player: &str,
    adjustment: i64,
    reason: &str,
) -> Result<Value, PortErr> {
    if !series_exists(conn, series)? {
        return Err(PortErr::not_found(format!("Series {series} not found")));
    }
    let event_name = event_canonical(conn, event)?;
    conn.execute(
        "INSERT INTO season_points(series, season, event, player, adjustment, reason)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(event, player) DO UPDATE SET adjustment=excluded.adjustment, reason=excluded.reason, season=excluded.season, series=excluded.series",
        params![series, season, event_name, player, adjustment, reason],
    )?;
    Ok(json!({"success": true, "series": series, "season": season, "event": event_name, "player": player, "adjustment": adjustment, "reason": reason}))
}

// ---------------------------------------------------------------------------
// Ratings (Elo)
// ---------------------------------------------------------------------------

fn rating_names() -> Vec<&'static str> {
    vec!["Standard", "Extended", "Modern", "Classic", "Legacy", "Pauper", "SilverBlack", "Heirloom", "Commander", "Tribal Wars", "Penny Dreadful"]
}

fn new_rating(old: i64, opp: i64, pts: f64, k: i64) -> i64 {
    let win_prob = 1.0 / (10f64.powf((opp - old) as f64 / 400.0) + 1.0);
    let mut new = old as f64 + (k as f64 * (pts - win_prob));
    if (old as f64) < new {
        new = new.ceil();
    } else if (old as f64) > new {
        new = new.floor();
    }
    new as i64
}

fn calc_ratings_for_format(conn: &Connection, event_name: &str, event_start: &str, kvalue: i64, format_label: &str) -> Result<(), PortErr> {
    let event_id: i64 = conn.query_row("SELECT id FROM events WHERE name=?1", params![event_name], |r| r.get(0))?;
    let mut players: BTreeMap<String, (i64, i64, i64)> = BTreeMap::new(); // key lower -> (rating, wins, losses)
    {
        let mut stmt = conn.prepare("SELECT player FROM entries WHERE event_id=?1 ORDER BY lower(player)")?;
        let names: Vec<String> = stmt.query_map(params![event_id], |r| r.get(0))?.collect::<Result<Vec<_>, _>>()?;
        for n in names {
            let prev: Option<(i64, i64, i64)> = conn
                .query_row(
                    "SELECT rating, wins, losses FROM ratings WHERE lower(player)=lower(?1) AND format=?2 AND updated < ?3 ORDER BY updated DESC, id DESC LIMIT 1",
                    params![n, format_label, event_start],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            players.insert(n.to_lowercase(), prev.unwrap_or((1600, 0, 0)));
        }
    }
    let matches: Vec<(String, String, String)> = {
        let mut stmt = conn.prepare(
            "SELECT lower(m.playera), lower(m.playerb), m.result FROM matches m JOIN subevents s ON s.id=m.subevent
              WHERE s.parent=?1 ORDER BY s.timing, m.round, m.id",
        )?;
        let rows = stmt.query_map(params![event_name], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        let collected = rows.collect::<Result<Vec<_>, _>>()?;
        collected
    };
    for (a, b, result) in matches {
        let (a_rating, a_wins, a_losses) = *players.get(&a).unwrap_or(&(1600, 0, 0));
        let (b_rating, b_wins, b_losses) = *players.get(&b).unwrap_or(&(1600, 0, 0));
        let (a_pts, b_pts) = match result.as_str() {
            "A" => (1.0, 0.0),
            "B" => (0.0, 1.0),
            _ => (0.5, 0.5),
        };
        let new_a = new_rating(a_rating, b_rating, a_pts, kvalue);
        let new_b = new_rating(b_rating, a_rating, b_pts, kvalue);
        let (mut aw, mut al, mut bw, mut bl) = (a_wins, a_losses, b_wins, b_losses);
        if result == "A" { aw += 1; bl += 1; } else if result == "B" { bw += 1; al += 1; }
        players.insert(a.clone(), (new_a, aw, al));
        players.insert(b.clone(), (new_b, bw, bl));
    }
    conn.execute("DELETE FROM ratings WHERE event=?1 AND format=?2", params![event_name, format_label])?;
    let mut stmt = conn.prepare(
        "INSERT INTO ratings(event, player, rating, format, updated, wins, losses) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    for (p, (rating, wins, losses)) in players {
        stmt.execute(params![event_name, p, rating, format_label, event_start, wins, losses])?;
    }
    Ok(())
}

pub fn calc_event_ratings(conn: &Connection, event: &str) -> Result<Value, PortErr> {
    let event_name = event_canonical(conn, event)?;
    let row = event_row(conn, &event_name)?;
    if row["finalized"].as_i64().unwrap_or(0) != 1 {
        return Err(PortErr::bad("Only finalized events have ratings"));
    }
    let format = row["format"].as_str().unwrap_or("").to_string();
    let start = row["start"].as_str().unwrap_or("").to_string();
    let kvalue = row["kvalue"].as_i64().unwrap_or(16);
    calc_ratings_for_format(conn, &event_name, &start, kvalue, "Composite")?;
    let mut matched = false;
    for name in rating_names() {
        if format.contains(name) {
            calc_ratings_for_format(conn, &event_name, &start, kvalue, name)?;
            matched = true;
        }
    }
    if !matched {
        calc_ratings_for_format(conn, &event_name, &start, kvalue, "Other Formats")?;
    }
    let rows = ratings_rows(conn, None, Some(&event_name), None)?;
    Ok(json!({"success": true, "event": event_name, "ratings": rows}))
}

pub fn calc_all_ratings(conn: &Connection) -> Result<Value, PortErr> {
    let mut stmt = conn.prepare("SELECT name FROM events WHERE finalized=1 ORDER BY start")?;
    let names: Vec<String> = stmt.query_map([], |r| r.get(0))?.collect::<Result<Vec<_>, _>>()?;
    let mut count = 0;
    for n in &names {
        calc_event_ratings(conn, n)?;
        count += 1;
    }
    Ok(json!({"success": true, "events": count}))
}

pub fn ratings_rows(
    conn: &Connection,
    player: Option<&str>,
    event: Option<&str>,
    format: Option<&str>,
) -> Result<Vec<Value>, PortErr> {
    let mut sql = String::from("SELECT id, event, player, rating, format, updated, wins, losses FROM ratings WHERE 1=1");
    let mut args: Vec<String> = Vec::new();
    if let Some(p) = player { sql.push_str(" AND lower(player)=lower(?)"); args.push(p.to_string()); }
    if let Some(e) = event { sql.push_str(" AND event=?"); args.push(e.to_string()); }
    if let Some(f) = format { sql.push_str(" AND format=?"); args.push(f.to_string()); }
    sql.push_str(" ORDER BY updated DESC, id DESC");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map(params_from_iter(args.iter()), |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "event": r.get::<_, String>(1)?,
                "player": r.get::<_, String>(2)?,
                "rating": r.get::<_, i64>(3)?,
                "format": r.get::<_, String>(4)?,
                "updated": r.get::<_, String>(5)?,
                "wins": r.get::<_, i64>(6)?,
                "losses": r.get::<_, i64>(7)?
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

// ---------------------------------------------------------------------------
// Portal statistics, ratings leaderboard, deck search, profiles and metagame
// ---------------------------------------------------------------------------

/// Aggregate counters rendered on the portal home page (clean-room replacement
/// for the original site statistics panel).
pub fn site_stats(conn: &Connection) -> Result<Value, PortErr> {
    let count = |sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0) };
    Ok(json!({
        "decks": count("SELECT COUNT(*) FROM decks"),
        "unique_decks": count("SELECT COUNT(*) FROM (SELECT DISTINCT lower(name), lower(playername) FROM decks)"),
        "matches": count("SELECT COUNT(*) FROM matches"),
        "events": count("SELECT COUNT(*) FROM events"),
        "players": count("SELECT COUNT(*) FROM players"),
        "verified": count("SELECT COUNT(*) FROM players WHERE verified=1"),
        "series": count("SELECT COUNT(*) FROM series"),
        "formats": count("SELECT COUNT(*) FROM formats")
    }))
}

/// Latest rating per player for one rating format, ranked high to low.
pub fn ratings_leaderboard(conn: &Connection, format: Option<&str>) -> Result<Value, PortErr> {
    let fmt = format.filter(|f| !f.trim().is_empty()).unwrap_or("Composite");
    let latest_updated: Option<String> = conn
        .query_row("SELECT MAX(updated) FROM ratings WHERE format=?1", params![fmt], |r| r.get(0))
        .optional()?
        .flatten();
    let mut stmt = conn.prepare(
        "SELECT r.player, r.rating, r.wins, r.losses, r.event, r.updated
           FROM ratings r
          WHERE r.format=?1
            AND r.id = (SELECT MAX(r2.id) FROM ratings r2
                         WHERE lower(r2.player)=lower(r.player) AND r2.format=r.format)
          ORDER BY r.rating DESC, lower(r.player)",
    )?;
    let rows: Vec<Value> = stmt
        .query_map(params![fmt], |r| {
            Ok(json!({
                "player": r.get::<_, String>(0)?,
                "rating": r.get::<_, i64>(1)?,
                "wins": r.get::<_, i64>(2)?,
                "losses": r.get::<_, i64>(3)?,
                "event": r.get::<_, String>(4)?,
                "updated": r.get::<_, String>(5)?
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut out = Vec::new();
    for (idx, mut row) in rows.into_iter().enumerate() {
        if let Some(obj) = row.as_object_mut() {
            obj.insert("rank".into(), json!(idx + 1));
            let w = obj.get("wins").and_then(|v| v.as_i64()).unwrap_or(0);
            let l = obj.get("losses").and_then(|v| v.as_i64()).unwrap_or(0);
            obj.insert("matches".into(), json!(w + l));
        }
        out.push(row);
    }
    Ok(json!({"format": fmt, "updated": latest_updated, "rows": out, "count": out.len()}))
}

/// Deck search across player, card name, format, archetype, series and medal.
/// `played` counts registrations of the same deck name by the same player.
pub fn deck_search(
    conn: &Connection,
    player: Option<&str>,
    card: Option<&str>,
    format: Option<&str>,
    archetype: Option<&str>,
    series: Option<&str>,
    medal: Option<&str>,
    limit: usize,
) -> Result<Value, PortErr> {
    let mut sql = String::from(
        "SELECT d.id, d.name, d.playername, d.archetype, d.format, e.name, e.series, en.medal, d.created_date,
                (SELECT COUNT(*) FROM decks d2 WHERE lower(d2.name)=lower(d.name) AND lower(d2.playername)=lower(d.playername)) AS played
           FROM decks d
           JOIN entries en ON en.deck_id=d.id
           JOIN events e ON e.id=en.event_id
          WHERE 1=1",
    );
    let mut args: Vec<String> = Vec::new();
    if let Some(p) = player.filter(|s| !s.trim().is_empty()) {
        sql.push_str(" AND (lower(d.playername) LIKE '%' || lower(?) || '%' OR lower(en.player) LIKE '%' || lower(?) || '%')");
        args.push(p.trim().to_string());
        args.push(p.trim().to_string());
    }
    if let Some(c) = card.filter(|s| !s.trim().is_empty()) {
        sql.push_str(" AND EXISTS (SELECT 1 FROM deckcontents dc WHERE dc.deck=d.id AND lower(dc.card) LIKE '%' || lower(?) || '%')");
        args.push(c.trim().to_string());
    }
    if let Some(f) = format.filter(|s| !s.trim().is_empty()) {
        sql.push_str(" AND (lower(d.format)=lower(?) OR lower(e.format)=lower(?))");
        args.push(f.trim().to_string());
        args.push(f.trim().to_string());
    }
    if let Some(a) = archetype.filter(|s| !s.trim().is_empty()) {
        sql.push_str(" AND lower(d.archetype)=lower(?)");
        args.push(a.trim().to_string());
    }
    if let Some(s) = series.filter(|s| !s.trim().is_empty()) {
        sql.push_str(" AND lower(e.series)=lower(?)");
        args.push(s.trim().to_string());
    }
    if let Some(m) = medal.filter(|s| !s.trim().is_empty()) {
        sql.push_str(" AND lower(en.medal)=lower(?)");
        args.push(m.trim().to_string());
    }
    let mut stmt = conn.prepare(&sql)?;
    let mut rows: Vec<Value> = stmt
        .query_map(params_from_iter(args.iter()), |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "name": r.get::<_, String>(1)?,
                "playername": r.get::<_, String>(2)?,
                "archetype": r.get::<_, String>(3)?,
                "format": r.get::<_, String>(4)?,
                "event": r.get::<_, String>(5)?,
                "series": r.get::<_, String>(6)?,
                "medal": r.get::<_, String>(7)?,
                "created_date": r.get::<_, String>(8)?,
                "played": r.get::<_, i64>(9)?
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    // Aggregate decklists that share a name and player into one "most played" row,
    // keeping the most recent registration for display.
    rows.sort_by(|a, b| b["created_date"].as_str().unwrap_or("").cmp(a["created_date"].as_str().unwrap_or("")));
    let mut seen_keys: Vec<String> = Vec::new();
    rows.retain(|r| {
        let key = format!(
            "{}|{}",
            r["name"].as_str().unwrap_or("").to_lowercase(),
            r["playername"].as_str().unwrap_or("").to_lowercase()
        );
        if seen_keys.contains(&key) { false } else { seen_keys.push(key); true }
    });
    rows.sort_by(|a, b| {
        let pa = a["played"].as_i64().unwrap_or(0);
        let pb = b["played"].as_i64().unwrap_or(0);
        pb.cmp(&pa)
            .then_with(|| b["created_date"].as_str().unwrap_or("").cmp(a["created_date"].as_str().unwrap_or("")))
            .then_with(|| a["name"].as_str().unwrap_or("").to_lowercase().cmp(&b["name"].as_str().unwrap_or("").to_lowercase()))
    });
    rows.truncate(limit.max(1));
    Ok(json!({"decks": rows, "count": rows.len()}))
}

fn record_in_event(conn: &Connection, event: &str, player: &str) -> Result<(i64, i64, i64), PortErr> {
    let row = conn.query_row(
        "SELECT COALESCE(SUM(CASE WHEN (lower(m.playera)=lower(?2) AND m.result='A') OR (lower(m.playerb)=lower(?2) AND m.result='B') THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN (lower(m.playera)=lower(?2) AND m.result='B') OR (lower(m.playerb)=lower(?2) AND m.result='A') THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN m.result='D' THEN 1 ELSE 0 END), 0)
           FROM matches m JOIN subevents s ON s.id=m.subevent
          WHERE s.parent=?1 AND (lower(m.playera)=lower(?2) OR lower(m.playerb)=lower(?2))
            AND m.result IN ('A','B','D')",
        params![event, player],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)),
    )?;
    Ok(row)
}

/// Metagame archetype percentages and per-archetype player breakdown for an event.
pub fn event_metagame(conn: &Connection, event: &str) -> Result<Value, PortErr> {
    let event_name = event_canonical(conn, event)?;
    let mut stmt = conn.prepare(
        "SELECT en.player, en.medal, en.deck_id, COALESCE(d.archetype, 'Unclassified'), COALESCE(d.name, '')
           FROM entries en
           JOIN events e ON e.id=en.event_id
           LEFT JOIN decks d ON d.id=en.deck_id
          WHERE e.name=?1
          ORDER BY lower(en.player)",
    )?;
    let rows = stmt
        .query_map(params![event_name], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<i64>>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let total_entries = rows.len() as i64;
    let mut grouped: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for (player, medal, deck_id, archetype, deck_name) in rows {
        let (wins, losses, draws) = record_in_event(conn, &event_name, &player)?;
        grouped.entry(archetype).or_default().push(json!({
            "player": player,
            "medal": medal,
            "deck": deck_id,
            "deck_name": deck_name,
            "wins": wins,
            "losses": losses,
            "draws": draws
        }));
    }
    let mut archetypes = Vec::new();
    let mut breakdown = Vec::new();
    for (archetype, players) in grouped {
        let n = players.len() as i64;
        let pct = if total_entries > 0 { (n * 100) / total_entries } else { 0 };
        archetypes.push(json!({"archetype": archetype, "players": n, "percent": pct}));
        breakdown.push(json!({"archetype": archetype, "players": players}));
    }
    archetypes.sort_by(|a, b| {
        b["players"].as_i64().unwrap_or(0).cmp(&a["players"].as_i64().unwrap_or(0))
            .then_with(|| a["archetype"].as_str().unwrap_or("").cmp(b["archetype"].as_str().unwrap_or("")))
    });
    Ok(json!({"event": event_name, "players": total_entries, "archetypes": archetypes, "breakdown": breakdown}))
}

/// Matchup rows for a deck: round, outcome, score, opponent and opponent deck.
pub fn deck_matchups(conn: &Connection, deck_id: i64) -> Result<Vec<Value>, PortErr> {
    let d = repr_deck(conn, deck_id)?;
    if d["found"].as_i64() != Some(1) {
        return Ok(Vec::new());
    }
    let player = d["playername"].as_str().unwrap_or("").to_string();
    let Some(event) = d["eventname"].as_str().map(|s| s.to_string()) else { return Ok(Vec::new()) };
    let mut stmt = conn.prepare(
        "SELECT COALESCE(d.name, '') FROM entries en LEFT JOIN decks d ON d.id=en.deck_id
           JOIN events e ON e.id=en.event_id WHERE e.name=?1 AND lower(en.player)=lower(?2)",
    )?;
    let mut deck_of = |who: &str| -> String {
        stmt.query_row(params![event, who], |r| r.get::<_, String>(0)).optional().ok().flatten().unwrap_or_default()
    };
    let mut out = Vec::new();
    for m in get_matches(conn, &event)? {
        let a = m["playera"].as_str().unwrap_or("");
        let b = m["playerb"].as_str().unwrap_or("");
        let is_a = a.eq_ignore_ascii_case(&player);
        let is_b = b.eq_ignore_ascii_case(&player);
        if !is_a && !is_b {
            continue;
        }
        let result = m["result"].as_str().unwrap_or("");
        let outcome = if result == "BYE" {
            "Bye"
        } else if result == "D" {
            "Draw"
        } else if (is_a && result == "A") || (is_b && result == "B") {
            "Win"
        } else if (is_a && result == "B") || (is_b && result == "A") {
            "Loss"
        } else {
            "Pending"
        };
        let (wins, losses, opp) = if is_a {
            (m["playera_wins"].as_i64().unwrap_or(0), m["playera_losses"].as_i64().unwrap_or(0), b.to_string())
        } else {
            (m["playerb_wins"].as_i64().unwrap_or(0), m["playerb_losses"].as_i64().unwrap_or(0), a.to_string())
        };
        out.push(json!({
            "round": m["round"],
            "outcome": outcome,
            "score": format!("{wins}-{losses}"),
            "opponent": opp,
            "opponent_deck": if opp.eq_ignore_ascii_case(&player) { String::new() } else { deck_of(&opp) }
        }));
    }
    Ok(out)
}

/// Mana symbol totals, mana curve buckets and average CMC for a deck maindeck.
pub fn deck_mana_stats(conn: &Connection, deck_id: i64) -> Result<Value, PortErr> {
    let mut stmt = conn.prepare(
        "SELECT COALESCE(c.mana_cost, ''), COALESCE(c.cmc, 0.0), COALESCE(c.type_line, ''), dc.qty
           FROM deckcontents dc LEFT JOIN cards c ON lower(c.name)=lower(dc.card)
          WHERE dc.deck=?1 AND dc.issideboard=0",
    )?;
    let rows = stmt
        .query_map(params![deck_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut sym: BTreeMap<String, i64> = BTreeMap::from([
        ("W".to_string(), 0i64),
        ("U".to_string(), 0i64),
        ("B".to_string(), 0i64),
        ("R".to_string(), 0i64),
        ("G".to_string(), 0i64),
        ("C".to_string(), 0i64),
    ]);
    let mut curve = [0i64; 8];
    let mut cmc_sum = 0.0f64;
    let mut spells = 0i64;
    for (cost, cmc, type_line, qty) in rows {
        let mut inside = false;
        for ch in cost.chars() {
            match ch {
                '{' => inside = true,
                '}' => inside = false,
                c if inside && "WUBRGC".contains(c) => {
                    if let Some(v) = sym.get_mut(&c.to_string()) {
                        *v += qty;
                    }
                }
                _ => {}
            }
        }
        if type_line.contains("Land") {
            continue;
        }
        let bucket = (cmc.floor() as usize).min(7);
        curve[bucket] += qty;
        cmc_sum += cmc * qty as f64;
        spells += qty;
    }
    let total_symbols = sym.values().sum::<i64>();
    let avg_cmc = if spells > 0 { cmc_sum / spells as f64 } else { 0.0 };
    Ok(json!({
        "symbols": sym,
        "total_symbols": total_symbols,
        "curve": curve,
        "spell_count": spells,
        "avg_cmc": (avg_cmc * 100.0).round() / 100.0
    }))
}

/// Other decklists sharing this deck name (rendered as "This deck also played as").
pub fn deck_other_plays(conn: &Connection, deck_id: i64) -> Result<Vec<Value>, PortErr> {
    let d = repr_deck(conn, deck_id)?;
    if d["found"].as_i64() != Some(1) {
        return Ok(Vec::new());
    }
    let name = d["name"].as_str().unwrap_or("").to_string();
    let mut stmt = conn.prepare(
        "SELECT d.id, d.playername, d.name, COALESCE(e.name, ''), COALESCE(e.format, d.format)
           FROM decks d
           LEFT JOIN entries en ON en.deck_id=d.id
           LEFT JOIN events e ON e.id=en.event_id
          WHERE lower(d.name)=lower(?1) AND d.id != ?2
          ORDER BY d.id LIMIT 10",
    )?;
    let rows = stmt
        .query_map(params![name, deck_id], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut out = Vec::new();
    for (id, player, dname, event, format) in rows {
        let (wins, losses, draws) = if event.is_empty() { (0, 0, 0) } else { record_in_event(conn, &event, &player)? };
        out.push(json!({"id": id, "player": player, "name": dname, "event": event, "format": format, "wins": wins, "losses": losses, "draws": draws}));
    }
    Ok(out)
}

/// Player profile summary used by profile.php: match record, favorite
/// format/series, last active event, latest rating and medal decks.
pub fn player_summary(conn: &Connection, name: &str) -> Result<Value, PortErr> {
    let profile = player_json(conn, name, None)?;
    let canonical = profile["name"].as_str().unwrap_or(name).to_string();
    let (matches_played, wins, losses, draws) = conn.query_row(
        "SELECT COUNT(*),
                COALESCE(SUM(CASE WHEN (lower(m.playera)=lower(?1) AND m.result='A') OR (lower(m.playerb)=lower(?1) AND m.result='B') THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN (lower(m.playera)=lower(?1) AND m.result='B') OR (lower(m.playerb)=lower(?1) AND m.result='A') THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN m.result='D' THEN 1 ELSE 0 END), 0)
           FROM matches m JOIN subevents s ON s.id=m.subevent
          WHERE (lower(m.playera)=lower(?1) OR lower(m.playerb)=lower(?1)) AND m.result IN ('A','B','D')",
        params![canonical],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?)),
    )?;
    let total_entries: i64 = conn.query_row(
        "SELECT COUNT(*) FROM entries WHERE lower(player)=lower(?1)", params![canonical], |r| r.get(0),
    )?;
    let fav = |col: &str| -> Option<Value> {
        let sql = format!(
            "SELECT e.{col}, COUNT(*) FROM entries en JOIN events e ON e.id=en.event_id
              WHERE lower(en.player)=lower(?1) GROUP BY e.{col} ORDER BY COUNT(*) DESC, lower(e.{col}) LIMIT 1"
        );
        conn.query_row(&sql, params![canonical], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
            .optional()
            .ok()
            .flatten()
            .map(|(v, n)| {
                let pct = if total_entries > 0 { ((n as f64) * 100.0 / total_entries as f64).round() as i64 } else { 0 };
                json!({"name": v, "count": n, "percent": pct})
            })
    };
    let favorite_format = fav("format");
    let favorite_series = fav("series");
    let last_active: Option<Value> = conn
        .query_row(
            "SELECT e.name, e.start FROM entries en JOIN events e ON e.id=en.event_id
              WHERE lower(en.player)=lower(?1) ORDER BY e.start DESC, e.id DESC LIMIT 1",
            params![canonical],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
        .map(|(ev, start)| json!({"event": ev, "start": start}));
    let rating: Option<i64> = conn
        .query_row(
            "SELECT rating FROM ratings WHERE lower(player)=lower(?1)
              ORDER BY CASE WHEN format='Composite' THEN 0 ELSE 1 END, updated DESC, id DESC LIMIT 1",
            params![canonical],
            |r| r.get(0),
        )
        .optional()?;
    let mut stmt = conn.prepare(
        "SELECT en.deck_id, COALESCE(d.name, 'No deck'), e.name, en.medal
           FROM entries en JOIN events e ON e.id=en.event_id LEFT JOIN decks d ON d.id=en.deck_id
          WHERE lower(en.player)=lower(?1) AND en.medal != 'dot'
          ORDER BY CASE en.medal WHEN '1st' THEN 0 WHEN '2nd' THEN 1 WHEN 'T4' THEN 2 WHEN 'T8' THEN 3 ELSE 4 END, e.start DESC",
    )?;
    let medals = stmt
        .query_map(params![canonical], |r| {
            Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut medal_decks = Vec::new();
    for (deck_id, deck_name, event, medal) in medals {
        let (w, l, dr) = record_in_event(conn, &event, &canonical)?;
        medal_decks.push(json!({"deck_id": deck_id, "deck_name": deck_name, "event": event, "medal": medal, "wins": w, "losses": l, "draws": dr}));
    }
    Ok(json!({
        "profile": profile,
        "matches_played": matches_played,
        "wins": wins,
        "losses": losses,
        "draws": draws,
        "rating": rating,
        "favorite_format": favorite_format,
        "favorite_series": favorite_series,
        "last_active": last_active,
        "medal_decks": medal_decks
    }))
}

// ---------------------------------------------------------------------------
// Judge calls, timers, coverage, invitations
// ---------------------------------------------------------------------------

pub fn judge_call_create(
    conn: &Connection,
    event: &str,
    round: i64,
    match_id: Option<i64>,
    table_label: Option<&str>,
    player: Option<&str>,
    reason: &str,
) -> Result<Value, PortErr> {
    let event_name = event_canonical(conn, event)?;
    if reason.trim().is_empty() {
        return Err(PortErr::bad("Reason required"));
    }
    conn.execute(
        "INSERT INTO judge_calls(event, round, match_id, table_label, player, reason, status)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'open')",
        params![event_name, round, match_id, table_label, player, reason.trim()],
    )?;
    let id = conn.last_insert_rowid();
    judge_call_get(conn, id)
}

pub fn judge_call_get(conn: &Connection, id: i64) -> Result<Value, PortErr> {
    let row = conn
        .query_row(
            "SELECT id, event, round, match_id, table_label, player, reason, status, resolution, created_at, resolved_at
               FROM judge_calls WHERE id=?1",
            params![id],
            |r| {
                Ok(json!({
                    "id": r.get::<_, i64>(0)?,
                    "event": r.get::<_, String>(1)?,
                    "round": r.get::<_, i64>(2)?,
                    "match_id": r.get::<_, Option<i64>>(3)?,
                    "table": r.get::<_, Option<String>>(4)?,
                    "player": r.get::<_, Option<String>>(5)?,
                    "reason": r.get::<_, String>(6)?,
                    "status": r.get::<_, String>(7)?,
                    "resolution": r.get::<_, Option<String>>(8)?,
                    "created_at": r.get::<_, String>(9)?,
                    "resolved_at": r.get::<_, Option<String>>(10)?
                }))
            },
        )
        .optional()?
        .ok_or_else(|| PortErr::not_found(format!("Judge call {id} not found")))?;
    Ok(row)
}

pub fn judge_calls_list(conn: &Connection, event: Option<&str>, status: Option<&str>) -> Result<Value, PortErr> {
    let mut sql = String::from("SELECT id FROM judge_calls WHERE 1=1");
    let mut args: Vec<String> = Vec::new();
    if let Some(e) = event {
        let en = event_canonical(conn, e)?;
        sql.push_str(" AND event=?");
        args.push(en);
    }
    if let Some(s) = status.filter(|s| !s.is_empty()) {
        sql.push_str(" AND status=?");
        args.push(s.to_string());
    }
    sql.push_str(" ORDER BY id");
    let mut stmt = conn.prepare(&sql)?;
    let ids: Vec<i64> = stmt.query_map(params_from_iter(args.iter()), |r| r.get(0))?.collect::<Result<Vec<_>, _>>()?;
    let mut calls = Vec::new();
    for id in ids {
        calls.push(judge_call_get(conn, id)?);
    }
    Ok(json!({"calls": calls, "count": calls.len()}))
}

pub fn judge_call_resolve(conn: &Connection, id: i64, resolution: &str) -> Result<Value, PortErr> {
    if resolution.trim().is_empty() {
        return Err(PortErr::bad("Resolution required"));
    }
    let changed = conn.execute(
        "UPDATE judge_calls SET status='resolved', resolution=?1, resolved_at=datetime('now') WHERE id=?2",
        params![resolution.trim(), id],
    )?;
    if changed == 0 {
        return Err(PortErr::not_found(format!("Judge call {id} not found")));
    }
    judge_call_get(conn, id)
}

pub fn timer_start(conn: &Connection, event: &str, round: i64, minutes: i64) -> Result<Value, PortErr> {
    let event_name = event_canonical(conn, event)?;
    if minutes <= 0 {
        return Err(PortErr::bad("minutes must be positive"));
    }
    let now = now_unix();
    conn.execute(
        "INSERT INTO event_timers(event, round, minutes, started_at, paused_at, remaining_seconds)
         VALUES (?1, ?2, ?3, ?4, NULL, ?5)
         ON CONFLICT(event) DO UPDATE SET round=excluded.round, minutes=excluded.minutes,
            started_at=excluded.started_at, paused_at=NULL, remaining_seconds=excluded.remaining_seconds",
        params![event_name, round, minutes, now, minutes * 60],
    )?;
    timer_status(conn, &event_name)
}

pub fn timer_status(conn: &Connection, event: &str) -> Result<Value, PortErr> {
    let event_name = event_canonical(conn, event)?;
    let row: Option<(i64, i64, i64, Option<i64>, i64)> = conn
        .query_row(
            "SELECT round, minutes, started_at, paused_at, remaining_seconds FROM event_timers WHERE event=?1",
            params![event_name],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    let Some((round, minutes, started_at, paused_at, remaining)) = row else {
        return Ok(json!({"event": event_name, "running": false}));
    };
    let now = now_unix();
    let remaining_now = if let Some(_p) = paused_at {
        remaining
    } else {
        (remaining - (now - started_at)).max(0)
    };
    Ok(json!({
        "event": event_name,
        "round": round,
        "minutes": minutes,
        "started_at": started_at,
        "paused": paused_at.is_some(),
        "remaining_seconds": remaining_now,
        "expired": remaining_now == 0 && paused_at.is_none(),
        "running": paused_at.is_none() && remaining_now > 0
    }))
}

pub fn timer_pause(conn: &Connection, event: &str) -> Result<Value, PortErr> {
    let event_name = event_canonical(conn, event)?;
    let st = timer_status(conn, &event_name)?;
    if st["running"].as_bool() != Some(true) {
        return Ok(st);
    }
    let now = now_unix();
    let remaining = st["remaining_seconds"].as_i64().unwrap_or(0);
    conn.execute(
        "UPDATE event_timers SET paused_at=?1, remaining_seconds=?2 WHERE event=?3",
        params![now, remaining, event_name],
    )?;
    timer_status(conn, &event_name)
}

pub fn timer_resume(conn: &Connection, event: &str) -> Result<Value, PortErr> {
    let event_name = event_canonical(conn, event)?;
    let padded = format!("{}:", event_name);
    // Set started_at so remaining_seconds duration restarts from now.
    conn.execute(
        "UPDATE event_timers SET started_at=?1, paused_at=NULL WHERE event=?2",
        params![now_unix(), event_name],
    )?;
    let _ = padded;
    timer_status(conn, &event_name)
}

pub fn timer_stop(conn: &Connection, event: &str) -> Result<Value, PortErr> {
    let event_name = event_canonical(conn, event)?;
    conn.execute("DELETE FROM event_timers WHERE event=?1", params![event_name])?;
    Ok(json!({"event": event_name, "running": false, "stopped": true}))
}

pub fn coverage_add(
    conn: &Connection,
    event: &str,
    kind: &str,
    player: Option<&str>,
    note: &str,
) -> Result<Value, PortErr> {
    let event_name = event_canonical(conn, event)?;
    if note.trim().is_empty() {
        return Err(PortErr::bad("Coverage note required"));
    }
    conn.execute(
        "INSERT INTO coverage_items(event, kind, player, note) VALUES (?1, ?2, ?3, ?4)",
        params![event_name, if kind.trim().is_empty() { "note" } else { kind.trim() }, player, note.trim()],
    )?;
    let id = conn.last_insert_rowid();
    Ok(json!({"id": id, "event": event_name, "kind": kind, "player": player, "note": note.trim()}))
}

pub fn coverage_list(conn: &Connection, event: &str) -> Result<Value, PortErr> {
    let event_name = event_canonical(conn, event)?;
    let mut stmt = conn.prepare("SELECT id, kind, player, note FROM coverage_items WHERE event=?1 ORDER BY id")?;
    let items: Vec<Value> = stmt
        .query_map(params![event_name], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "kind": r.get::<_, String>(1)?,
                "player": r.get::<_, Option<String>>(2)?,
                "note": r.get::<_, String>(3)?
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!({"event": event_name, "items": items, "count": items.len()}))
}

pub fn invite_queue(
    conn: &Connection,
    data_dir: &Path,
    event: &str,
    player: &str,
    message: &str,
) -> Result<Value, PortErr> {
    let event_name = event_canonical(conn, event)?;
    let player_name = find_player_name(conn, player)?
        .ok_or_else(|| PortErr::not_found(format!("No player named {player}")))?;
    conn.execute(
        "INSERT INTO invitations(event, player, message, status) VALUES (?1, ?2, ?3, 'queued')",
        params![event_name, player_name, message],
    )?;
    let id = conn.last_insert_rowid();
    let record = json!({
        "id": id,
        "event": event_name,
        "player": player_name,
        "message": message,
        "status": "queued",
        "delivery": "local-outbox-no-smtp"
    });
    {
        use std::io::Write;
        let path = data_dir.join("mail.outbox.jsonl");
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&path)
            .map_err(|e| PortErr::bad(format!("open outbox: {e}")))?;
        writeln!(f, "{}", record).map_err(|e| PortErr::bad(format!("write outbox: {e}")))?;
    }
    Ok(json!({
        "success": true,
        "invitation": record,
        "outbox": data_dir.join("mail.outbox.jsonl").to_string_lossy(),
        "smtp_delivery": false
    }))
}

pub fn invitations_list(conn: &Connection, event: &str) -> Result<Value, PortErr> {
    let event_name = event_canonical(conn, event)?;
    let mut stmt = conn.prepare(
        "SELECT id, player, message, status, created_at FROM invitations WHERE event=?1 ORDER BY id",
    )?;
    let rows: Vec<Value> = stmt
        .query_map(params![event_name], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "player": r.get::<_, String>(1)?,
                "message": r.get::<_, String>(2)?,
                "status": r.get::<_, String>(3)?,
                "created_at": r.get::<_, String>(4)?
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!({"event": event_name, "invitations": rows, "count": rows.len()}))
}

// ---------------------------------------------------------------------------
// Exports / imports
// ---------------------------------------------------------------------------

fn csv_escape(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

pub fn export_event(conn: &Connection, event: &str, kind: &str, format: &str) -> Result<Value, PortErr> {
    let event_name = event_canonical(conn, event)?;
    match kind {
        "event" => match format {
            "json" => Ok(repr_event(conn, &event_name)?),
            "text" => {
                let ev = repr_event(conn, &event_name)?;
                let text = format!(
                    "Event: {}\nSeries: {} (season {}, number {})\nFormat: {}\nHost: {}\nFormat: {}\nRounds: {} {} + {} {}\nStatus: active={} finalized={}\nPlayers: {}\nStandings:\n{}",
                    ev["name"].as_str().unwrap_or(""),
                    ev["series"].as_str().unwrap_or(""),
                    ev["season"], ev["number"],
                    ev["format"].as_str().unwrap_or(""),
                    ev["host"].as_str().unwrap_or(""),
                    ev["client"].as_str().unwrap_or(""),
                    ev["mainrounds"], ev["mainstruct"].as_str().unwrap_or(""),
                    ev["finalrounds"], ev["finalstruct"].as_str().unwrap_or(""),
                    ev["active"], ev["finalized"],
                    ev["entries"].as_array().map(|a| a.len()).unwrap_or(0),
                    ev["standings"].as_array().map(|a| a.len()).unwrap_or(0)
                );
                Ok(json!({"kind": kind, "format": "text", "content": text, "content_type": "text/plain; charset=utf-8"}))
            }
            "csv" => {
                let ev = repr_event(conn, &event_name)?;
                let mut out = String::from("field,value\n");
                if let Some(o) = ev.as_object() {
                    for (k, v) in o {
                        if !v.is_array() && !v.is_object() {
                            out.push_str(&format!("{},{}\n", csv_escape(k), csv_escape(&v.to_string().trim_matches('"').replace("\\\"", "\""))));
                        }
                    }
                }
                Ok(json!({"kind": kind, "format": "csv", "content": out, "content_type": "text/csv; charset=utf-8"}))
            }
            other => Err(PortErr::bad(format!("unsupported export format {other}"))),
        },
        "standings" => {
            let standings = standings_rows(conn, &event_name)?;
            match format {
                "json" => Ok(json!({"event": event_name, "standings": standings})),
                "csv" => {
                    let mut out = String::from("rank,player,score,omw,pgw,ogw,matches_played,matches_won,draws,games_won,games_played,byes,active\n");
                    for s in &standings {
                        out.push_str(&format!(
                            "{},{},{},{},{},{},{},{},{},{},{},{},{}\n",
                            s["rank"], csv_escape(s["player"].as_str().unwrap_or("")), s["score"],
                            s["OP_Match"], s["PL_Game"], s["OP_Game"], s["matches_played"], s["matches_won"],
                            s["draws"], s["games_won"], s["games_played"], s["byes"], s["active"]
                        ));
                    }
                    Ok(json!({"kind": kind, "format": "csv", "content": out, "content_type": "text/csv; charset=utf-8"}))
                }
                "text" => {
                    let mut out = format!("Current Standings — {event_name}\nRank Player Points OMW% PGW% OGW% MP Byes\n");
                    for s in &standings {
                        out.push_str(&format!(
                            "{} {} {} {:.4} {:.4} {:.4} {} {}\n",
                            s["rank"], s["player"].as_str().unwrap_or(""), s["score"],
                            s["OP_Match"].as_f64().unwrap_or(0.0), s["PL_Game"].as_f64().unwrap_or(0.0),
                            s["OP_Game"].as_f64().unwrap_or(0.0), s["matches_played"], s["byes"]
                        ));
                    }
                    Ok(json!({"kind": kind, "format": "text", "content": out, "content_type": "text/plain; charset=utf-8"}))
                }
                other => Err(PortErr::bad(format!("unsupported export format {other}"))),
            }
        }
        "pairings" | "matches" => {
            let matches = get_matches(conn, &event_name)?;
            match format {
                "json" => Ok(json!({"event": event_name, "matches": matches})),
                "csv" => {
                    let mut out = String::from("round,id,player_a,player_b,result,verification,playera_wins,playerb_wins\n");
                    for m in &matches {
                        out.push_str(&format!(
                            "{},{},{},{},{},{},{},{}\n",
                            m["round"], m["id"], csv_escape(m["playera"].as_str().unwrap_or("")),
                            csv_escape(m["playerb"].as_str().unwrap_or("")),
                            m["result"].as_str().unwrap_or(""), m["verification"].as_str().unwrap_or(""),
                            m["playera_wins"], m["playerb_wins"]
                        ));
                    }
                    Ok(json!({"kind": kind, "format": "csv", "content": out, "content_type": "text/csv; charset=utf-8"}))
                }
                "text" => {
                    let mut out = format!("Pairings — {event_name}\n");
                    let mut by_round: BTreeMap<i64, Vec<&Value>> = BTreeMap::new();
                    for m in &matches { by_round.entry(m["round"].as_i64().unwrap_or(0)).or_default().push(m); }
                    for (r, ms) in by_round {
                        out.push_str(&format!("Round {r}:\n"));
                        for m in ms {
                            if m["result"].as_str() == Some("BYE") {
                                out.push_str(&format!("  {} BYE\n", m["playera"].as_str().unwrap_or("")));
                            } else {
                                out.push_str(&format!(
                                    "  {} vs {} [{}, {} wins {}-{}]\n",
                                    m["playera"].as_str().unwrap_or(""), m["playerb"].as_str().unwrap_or(""),
                                    m["result"].as_str().unwrap_or(""), m["verification"].as_str().unwrap_or(""),
                                    m["playera_wins"], m["playerb_wins"]
                                ));
                            }
                        }
                    }
                    Ok(json!({"kind": kind, "format": "text", "content": out, "content_type": "text/plain; charset=utf-8"}))
                }
                other => Err(PortErr::bad(format!("unsupported export format {other}"))),
            }
        }
        "decks" => {
            let event_id: i64 = conn.query_row("SELECT id FROM events WHERE name=?1", params![event_name], |r| r.get(0))?;
            let mut stmt = conn.prepare("SELECT deck_id FROM entries WHERE event_id=?1 AND deck_id IS NOT NULL ORDER BY lower(player)")?;
            let ids: Vec<i64> = stmt.query_map(params![event_id], |r| r.get(0))?.collect::<Result<Vec<_>, _>>()?;
            let mut decks = Vec::new();
            for id in ids { decks.push(repr_deck(conn, id)?); }
            match format {
                "json" => Ok(json!({"event": event_name, "decks": decks})),
                "csv" => {
                    let mut out = String::from("player,deck_id,deck,archetype,format,main_count,side_count,valid\n");
                    for d in &decks {
                        out.push_str(&format!(
                            "{},{},{},{},{},{},{},{}\n",
                            csv_escape(d["playername"].as_str().unwrap_or("")), d["id"],
                            csv_escape(d["name"].as_str().unwrap_or("")), csv_escape(d["archetype"].as_str().unwrap_or("")),
                            csv_escape(d["format"].as_str().unwrap_or("")), d["maindeck_count"], d["sideboard_count"], d["valid"]
                        ));
                    }
                    Ok(json!({"kind": kind, "format": "csv", "content": out, "content_type": "text/csv; charset=utf-8"}))
                }
                "text" => {
                    let mut out = String::new();
                    for d in &decks {
                        out.push_str(&format!("Deck: {} by {} ({})\n", d["name"].as_str().unwrap_or(""), d["playername"].as_str().unwrap_or(""), d["archetype"].as_str().unwrap_or("")));
                        if let Some(m) = d["maindeck"].as_object() {
                            for (c, q) in m { out.push_str(&format!("{} {}\n", q, c)); }
                        }
                        if let Some(s) = d["sideboard"].as_object() {
                            if !s.is_empty() {
                                out.push_str("Sideboard\n");
                                for (c, q) in s { out.push_str(&format!("{} {}\n", q, c)); }
                            }
                        }
                        out.push('\n');
                    }
                    Ok(json!({"kind": kind, "format": "text", "content": out, "content_type": "text/plain; charset=utf-8"}))
                }
                other => Err(PortErr::bad(format!("unsupported export format {other}"))),
            }
        }
        "series" => {
            let mut out = String::new();
            let series = event_name;
            let data = series_season_standings(conn, &series, 0)?;
            out.push_str(&data.to_string());
            Ok(json!({"kind": kind, "format": "json", "content": out, "content_type": "application/json"}))
        }
        other => Err(PortErr::bad(format!("unsupported export kind {other}"))),
    }
}

pub fn export_to_file(
    conn: &Connection,
    event: &str,
    kind: &str,
    format: &str,
    out_path: &Path,
) -> Result<Value, PortErr> {
    let exported = export_event(conn, event, kind, format)?;
    let content = if let Some(s) = exported.as_str() {
        s.to_string()
    } else if let Some(c) = exported.get("content").and_then(|v| v.as_str()) {
        c.to_string()
    } else {
        serde_json::to_string_pretty(&exported).map_err(|e| PortErr::bad(e.to_string()))?
    };
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| PortErr::bad(format!("create export dir: {e}")))?;
        }
    }
    std::fs::write(out_path, content.as_bytes()).map_err(|e| PortErr::bad(format!("write export: {e}")))?;
    Ok(json!({
        "kind": kind,
        "format": format,
        "path": out_path.to_string_lossy(),
        "bytes": content.len(),
        "sha256": sha256_hex(content.as_bytes())
    }))
}

pub fn import_cards(conn: &Connection, data_dir: &Path, path: &Path) -> Result<Value, PortErr> {
    let bytes = std::fs::read(path).map_err(|e| PortErr::bad(format!("read {}: {e}", path.display())))?;
    let text = String::from_utf8(bytes.clone()).map_err(|e| PortErr::bad(format!("utf8: {e}")))?;
    let mut imported = 0;
    let mut skipped = 0;
    let mut stmt = conn.prepare(
        "INSERT INTO cards(name, scryfall_id, type_line, rarity, set_code, legalities, mana_cost, cmc)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(name) DO UPDATE SET scryfall_id=excluded.scryfall_id, type_line=excluded.type_line,
            rarity=excluded.rarity, set_code=excluded.set_code, legalities=excluded.legalities,
            mana_cost=excluded.mana_cost, cmc=excluded.cmc",
    )?;
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let v: Value = serde_json::from_str(line).map_err(|e| PortErr::bad(format!("card json: {e}")))?;
        let name = v["name"].as_str().unwrap_or("").trim();
        if name.is_empty() {
            skipped += 1;
            continue;
        }
        let legalities = serde_json::to_string(v.get("legalities").unwrap_or(&json!({}))).unwrap_or_else(|_| "{}".into());
        stmt.execute(params![
            name,
            v["id"].as_str(),
            v["type_line"].as_str().unwrap_or(""),
            v["rarity"].as_str(),
            v["set"].as_str(),
            legalities,
            v["mana_cost"].as_str().unwrap_or(""),
            v["cmc"].as_f64().unwrap_or(0.0)
        ])?;
        imported += 1;
    }
    let hash = sha256_hex(&bytes);
    let _ = record_provenance(data_dir, &format!("import-cards:{}", path.display()), &hash, bytes.len());
    Ok(json!({
        "success": true,
        "imported": imported,
        "skipped": skipped,
        "sha256": hash,
        "bytes": bytes.len(),
        "provenance_recorded": true
    }))
}

pub fn import_event_snapshot(conn: &Connection, data_dir: &Path, path: &Path) -> Result<Value, PortErr> {
    let bytes = std::fs::read(path).map_err(|e| PortErr::bad(format!("read {}: {e}", path.display())))?;
    let v: Value = serde_json::from_slice(&bytes).map_err(|e| PortErr::bad(format!("event json: {e}")))?;
    let name = v["name"].as_str().unwrap_or("").to_string();
    if name.is_empty() {
        return Err(PortErr::bad("event snapshot missing name"));
    }
    let series = v["series"].as_str().unwrap_or("Imported").to_string();
    if !series_exists(conn, &series)? {
        let host = v["host"].as_str().unwrap_or("imported");
        if !player_exists(conn, host)? {
            player_register(conn, host, "", None, false, 0.0, None, None, None, None, false)?;
        }
        series_create(conn, &series, true, "Monday", v["format"].as_str(), None, Some(host), "")?;
    }
    if !event_exists(conn, &name)? {
        let host = v["host"].as_str().unwrap_or("imported");
        if !player_exists(conn, host)? {
            player_register(conn, host, "", None, false, 0.0, None, None, None, None, false)?;
        }
        let spec = EventSpec {
            name: name.clone(),
            series: series.clone(),
            season: v["season"].as_i64().unwrap_or(1),
            number: v["number"].as_i64().unwrap_or(1),
            format: v["format"].as_str().unwrap_or("Modern").to_string(),
            host: host.to_string(),
            cohost: v["cohost"].as_str().map(|s| s.to_string()),
            start: v["start"].as_str().map(|s| s.to_string()),
            mainrounds: v["mainrounds"].as_i64().unwrap_or(3),
            mainstruct: v["mainstruct"].as_str().unwrap_or("Swiss").to_string(),
            finalrounds: v["finalrounds"].as_i64().unwrap_or(0),
            finalstruct: v["finalstruct"].as_str().unwrap_or("Single Elimination").to_string(),
            kvalue: v["kvalue"].as_i64().unwrap_or(16),
            client: v["client_id"].as_i64().or_else(|| v["client"].as_i64()).unwrap_or(1),
            threadurl: v["threadurl"].as_str().unwrap_or("").to_string(),
            metaurl: v["metaurl"].as_str().unwrap_or("").to_string(),
            reporturl: v["reporturl"].as_str().unwrap_or("").to_string(),
            prereg_allowed: v["prereg_allowed"].as_i64().unwrap_or(0),
            player_reportable: v["player_reportable"].as_i64().unwrap_or(0),
            player_reported_draws: v["player_reported_draws"].as_i64().unwrap_or(0),
            player_editdecks: v["player_editdecks"].as_i64().unwrap_or(1),
            prereg_cap: v["prereg_cap"].as_i64().unwrap_or(0),
            private_decks: v["private_decks"].as_i64().unwrap_or(1),
            private_finals: v["private_finals"].as_i64().unwrap_or(1),
            late_entry_limit: v["late_entry_limit"].as_i64().unwrap_or(0),
            private: v["private"].as_i64().unwrap_or(0),
        };
        event_create(conn, &spec)?;
    }
    let mut imported_entries = 0;
    if let Some(entries) = v["entries"].as_array() {
        for e in entries {
            let player = e["player"].as_str().unwrap_or("");
            if player.is_empty() { continue; }
            if !player_exists(conn, player)? {
                player_register(conn, player, "", None, false, 0.0, None, None, None, None, false)?;
            }
            let decklist: Option<String> = e.get("maindeck").and_then(|m| m.as_object()).map(|m| {
                m.iter().map(|(c, q)| format!("{} {}", q.as_i64().unwrap_or(0), c)).collect::<Vec<_>>().join("\n")
            });
            let sideboard: Option<String> = e.get("sideboard").and_then(|m| m.as_object()).map(|m| {
                m.iter().map(|(c, q)| format!("{} {}", q.as_i64().unwrap_or(0), c)).collect::<Vec<_>>().join("\n")
            });
            event_add_player(conn, &name, player, decklist.as_deref(), sideboard.as_deref(), e["archetype"].as_str(), e["deck_name"].as_str())?;
            imported_entries += 1;
        }
    }
    let hash = sha256_hex(&bytes);
    let _ = record_provenance(data_dir, &format!("import-event:{}", path.display()), &hash, bytes.len());
    Ok(json!({
        "success": true,
        "event": name,
        "entries": imported_entries,
        "sha256": hash,
        "bytes": bytes.len(),
        "provenance_recorded": true
    }))
}

// ---------------------------------------------------------------------------
// Action API dispatcher (upstream api.php?action=...)
// ---------------------------------------------------------------------------

pub fn api_action(
    conn: &Connection,
    data_dir: &Path,
    action: &str,
    params: &Map<String, Value>,
    auth_headers: Option<(String, String)>,
) -> Result<Value, PortErr> {
    let get = |k: &str| -> Option<String> {
        params.get(k).and_then(|v| match v {
            Value::String(s) => Some(s.clone()),
            Value::Null => None,
            other => Some(other.to_string()),
        })
    };
    let req = |k: &str| -> Result<String, PortErr> {
        get(k).filter(|s| !s.is_empty()).ok_or_else(|| PortErr::bad(format!("missing argument '{k}'")))
    };
    let actor = || -> Result<String, PortErr> {
        let Some((u, k)) = auth_headers.clone() else {
            return Err(PortErr::unauthorized("Auth not provided"));
        };
        auth_check(conn, &u, &k)?.ok_or_else(|| PortErr::unauthorized("Invalid API Key"))
    };
    let admin = || -> Result<String, PortErr> {
        let p = actor()?;
        if player_is_super(conn, &p)? { Ok(p) } else { Err(PortErr::unauthorized("Unauthorized")) }
    };
    match action {
        "api_version" => Ok(json!({"version": 2})),
        "deckinfo" | "deck_info" => {
            let id = get("deck").or_else(|| get("id")).unwrap_or_else(|| "0".into()).parse::<i64>().unwrap_or(0);
            repr_deck(conn, id)
        }
        "eventinfo" | "event_info" => {
            let ev = get("event").or_else(|| get("name")).unwrap_or_default();
            if event_exists(conn, &ev)? {
                repr_event(conn, &ev)
            } else {
                Ok(json!({"error": "Event not found"}))
            }
        }
        "seriesinfo" | "series_info" => {
            let s = get("series").or_else(|| get("name")).unwrap_or_default();
            if series_exists(conn, &s)? {
                let mut v = repr_series(conn, &s)?;
                if let Some(o) = v.as_object_mut() { o.insert("success".into(), json!(true)); }
                Ok(v)
            } else {
                Ok(json!({"success": false, "error": format!("Series {s} not found")}))
            }
        }
        "addplayer" | "add_player" => {
            let a = actor()?;
            let event = req("event")?;
            if !event_auth_check(conn, &event, &a)? { return Err(PortErr::unauthorized("Unauthorized")); }
            let player = req("addplayer").or_else(|_| req("player"))?;
            let decklist = get("decklist").map(|s| s.replace('|', "\n"));
            event_add_player(conn, &event, &player, decklist.as_deref(), None, get("archetype").as_deref(), get("deckname").as_deref())
        }
        "delplayer" | "delete_player" => {
            let a = actor()?;
            let event = req("event")?;
            if !event_auth_check(conn, &event, &a)? { return Err(PortErr::unauthorized("Unauthorized")); }
            let player = get("delplayer").or_else(|| get("player")).unwrap_or_default();
            event_remove_player(conn, &event, &player)
        }
        "dropplayer" | "drop_player" => {
            let a = actor()?;
            let event = req("event")?;
            if !event_auth_check(conn, &event, &a)? { return Err(PortErr::unauthorized("Unauthorized")); }
            let player = get("dropplayer").or_else(|| get("player")).unwrap_or_default();
            event_drop_player(conn, &event, &player, None)
        }
        "add_deck" | "adddeck" => {
            let a = actor()?;
            let event = req("event")?;
            if !event_auth_check(conn, &event, &a)? { return Err(PortErr::unauthorized("Unauthorized")); }
            let player = req("player")?;
            let decklist = req("decklist")?;
            let actor_player = actor()?;
            // A player may add their own deck; hosts/organizers via auth check above may add for others.
            if !actor_player.eq_ignore_ascii_case(&player) && !event_auth_check(conn, &event, &actor_player)? {
                return Err(PortErr::unauthorized("Unauthorized"));
            }
            // Upstream refuses replacing an existing decklist through add_deck.
            let event_name = event_canonical(conn, &event)?;
            let existing: Option<Option<i64>> = conn
                .query_row(
                    "SELECT deck_id FROM entries WHERE event_id=(SELECT id FROM events WHERE name=?1) AND lower(player)=lower(?2)",
                    params![event_name, player],
                    |r| Ok(r.get(0)?),
                )
                .optional()?;
            if matches!(existing, Some(Some(_))) {
                return Err(PortErr::bad("Decklist already exists"));
            }
            if existing.is_none() {
                event_add_player(conn, &event, &player, None, None, None, None)?;
            }
            event_add_player(conn, &event, &player, Some(&decklist), None, get("archetype").as_deref(), get("name").as_deref())
        }
        "active_events" => {
            let mut stmt = conn.prepare("SELECT name FROM events WHERE active=1 ORDER BY start")?;
            let names: Vec<String> = stmt.query_map([], |r| r.get(0))?.collect::<Result<Vec<_>, _>>()?;
            let mut map = Map::new();
            for n in names { map.insert(n.clone(), repr_event(conn, &n)?); }
            Ok(Value::Object(map))
        }
        "recent_events" => {
            let mut stmt = conn.prepare("SELECT name FROM events WHERE finalized=1 ORDER BY start DESC, id DESC LIMIT 10")?;
            let names: Vec<String> = stmt.query_map([], |r| r.get(0))?.collect::<Result<Vec<_>, _>>()?;
            let mut map = Map::new();
            for n in names { map.insert(n.clone(), repr_event(conn, &n)?); }
            Ok(Value::Object(map))
        }
        "upcoming_events" => {
            let mut stmt = conn.prepare("SELECT name FROM events WHERE active=0 AND finalized=0 ORDER BY start ASC")?;
            let names: Vec<String> = stmt.query_map([], |r| r.get(0))?.collect::<Result<Vec<_>, _>>()?;
            let mut map = Map::new();
            for n in names { map.insert(n.clone(), repr_event(conn, &n)?); }
            Ok(Value::Object(map))
        }
        "create_series" => {
            let a = admin()?;
            let series = req("series")?;
            let active = get("active").map(|s| s != "0" && s != "false").unwrap_or(true);
            let day = get("day").unwrap_or_else(|| "Monday".into());
            let mut v = series_create(conn, &series, active, &day, get("format").as_deref(), get("master_link").as_deref(), Some(&a), get("mtgo_room").as_deref().unwrap_or(""))?;
            if let Some(o) = v.as_object_mut() {
                o.insert("success".into(), json!(true));
                o.insert("message".into(), json!(format!("New series {series} was created!")));
            }
            Ok(v)
        }
        "create_event" => {
            let a = actor()?;
            let series = req("series")?;
            if !player_is_super(conn, &a)? && !series_is_organizer(conn, &series, &a)? {
                return Err(PortErr::unauthorized("Unauthorized"));
            }
            let host = get("host").filter(|s| !s.is_empty()).unwrap_or_else(|| a.clone());
            if !player_is_super(conn, &a)? && !host.eq_ignore_ascii_case(&a) && !series_is_organizer(conn, &series, &a)? {
                return Err(PortErr::unauthorized("Unauthorized"));
            }
            let start = if let (Some(y), Some(m), Some(d)) = (get("year"), get("month"), get("day")) {
                let h = get("hour").unwrap_or_else(|| "18".into());
                Some(format!("{:0>4}-{:0>2}-{:0>2} {:0>2}:00", y, m, d, h))
            } else { get("start") };
            let spec = EventSpec {
                name: get("name").unwrap_or_default(),
                series,
                season: get("season").and_then(|s| s.parse().ok()).unwrap_or(0),
                number: get("number").and_then(|s| s.parse().ok()).unwrap_or(0),
                format: req("format")?,
                host,
                cohost: get("cohost"),
                start,
                mainrounds: get("mainrounds").and_then(|s| s.parse().ok()).unwrap_or(0),
                mainstruct: get("mainstruct").unwrap_or_else(|| "Swiss".into()),
                finalrounds: get("finalrounds").and_then(|s| s.parse().ok()).unwrap_or(0),
                finalstruct: get("finalstruct").unwrap_or_else(|| "Single Elimination".into()),
                kvalue: get("kvalue").and_then(|s| s.parse().ok()).unwrap_or(16),
                client: get("client").and_then(|s| s.parse().ok()).unwrap_or(1),
                threadurl: get("threadurl").unwrap_or_default(),
                metaurl: get("metaurl").unwrap_or_default(),
                reporturl: get("reporturl").unwrap_or_default(),
                prereg_allowed: get("prereg_allowed").and_then(|s| s.parse().ok()).unwrap_or(0),
                player_reportable: get("player_reportable").and_then(|s| s.parse().ok()).unwrap_or(0),
                player_reported_draws: get("player_reported_draws").and_then(|s| s.parse().ok()).unwrap_or(0),
                player_editdecks: get("player_editdecks").and_then(|s| s.parse().ok()).unwrap_or(1),
                prereg_cap: get("prereg_cap").and_then(|s| s.parse().ok()).unwrap_or(0),
                private_decks: get("private_decks").and_then(|s| s.parse().ok()).unwrap_or(1),
                private_finals: get("private_finals").and_then(|s| s.parse().ok()).unwrap_or(1),
                late_entry_limit: get("late_entry_limit").and_then(|s| s.parse().ok()).unwrap_or(0),
                private: get("private").and_then(|s| s.parse().ok()).unwrap_or(0),
            };
            let ev = event_create(conn, &spec)?;
            Ok(json!({"success": true, "event": ev}))
        }
        "create_pairing" => {
            let a = actor()?;
            let event = req("event")?;
            if !event_auth_check(conn, &event, &a)? { return Err(PortErr::unauthorized("Unauthorized")); }
            let round = req("round")?.parse::<i64>().map_err(|_| PortErr::bad("round must be an integer"))?;
            let pa = get("player_a").ok_or_else(|| PortErr::bad("missing argument 'player_a'"))?;
            let pb = get("player_b").ok_or_else(|| PortErr::bad("missing argument 'player_b'"))?;
            let res = get("res").unwrap_or_else(|| "P".into());
            add_pairing(conn, &event, round, &pa, &pb, &res)
        }
        "start_event" => {
            let a = actor()?;
            let event = req("event")?;
            if !event_auth_check(conn, &event, &a)? { return Err(PortErr::unauthorized("Unauthorized")); }
            event_start(conn, &event, false)
        }
        "whoami" => {
            let a = actor().map_err(|_| PortErr::unauthorized("Not Logged in"))?;
            player_json(conn, &a, None)
        }
        "whois" => {
            let name = if let Some(d) = get("discordid") {
                conn.query_row("SELECT name FROM players WHERE discord_id=?1", params![d], |r| r.get::<_, String>(0)).optional()?
            } else if let Some(h) = get("discord_handle") {
                conn.query_row("SELECT name FROM players WHERE discord_handle=?1", params![h], |r| r.get::<_, String>(0)).optional()?
            } else {
                let n = get("name").unwrap_or_default();
                find_player_name(conn, &n)?
            };
            match name {
                Some(n) => player_json(conn, &n, None),
                None => Err(PortErr::not_found("No player identified")),
            }
        }
        "find_player" => {
            let name = get("name").unwrap_or_default();
            let mut out: Vec<Value> = Vec::new();
            let mut seen = HashSet::new();
            let queries: Vec<(&str, &str)> = vec![
                ("discord_id", "discord"),
                ("discord_handle", "discord"),
                ("name", "gatherling"),
                ("mtgo_username", "mtgo"),
                ("mtga_username", "mtga"),
            ];
            for (col, source) in queries {
                let sql = format!("SELECT name FROM players WHERE lower(COALESCE({col},''))=lower(?1) ORDER BY name");
                let mut stmt = conn.prepare(&sql)?;
                let names: Vec<String> = stmt.query_map(params![name], |r| r.get(0))?.collect::<Result<Vec<_>, _>>()?;
                for n in names {
                    let key = format!("{n}:{source}");
                    if seen.insert(key) {
                        let mut p = player_json(conn, &n, None)?;
                        if let Some(o) = p.as_object_mut() { o.insert("source".into(), json!(source)); }
                        out.push(p);
                    }
                }
            }
            Ok(Value::Array(out))
        }
        "generate_apikey" => {
            let a = actor().map_err(|_| PortErr::unauthorized("Not Logged in"))?;
            player_generate_api_key(conn, &a)
        }
        "known_cards_catalog" => {
            let mut stmt = conn.prepare("SELECT name FROM cards ORDER BY lower(name)")?;
            let names: Vec<String> = stmt.query_map([], |r| r.get(0))?.collect::<Result<Vec<_>, _>>()?;
            Ok(json!(names))
        }
        "cardname_from_id" => {
            let id = req("id")?;
            let name: Option<String> = conn
                .query_row("SELECT name FROM cards WHERE scryfall_id=?1 LIMIT 1", params![id], |r| r.get(0))
                .optional()?;
            Ok(json!(name))
        }
        "standings" | "event_standings" => {
            let event = req("event")?;
            event_standings(conn, &event, get("recalculate").map(|s| s == "1" || s == "true").unwrap_or(false))
        }
        "matches" | "pairings" => {
            let event = req("event")?;
            let name = event_canonical(conn, &event)?;
            Ok(json!({"event": name, "matches": get_matches(conn, &name)?}))
        }
        "rounds" => {
            let event = req("event")?;
            rounds_summary(conn, &event)
        }
        "match_report" | "report_result" => {
            let match_id = req("match_id")?.parse::<i64>().map_err(|_| PortErr::bad("invalid match_id"))?;
            let player = req("player")?;
            let result = get("report").or_else(|| get("result")).unwrap_or_default();
            match_report(conn, match_id, &player, &result)
        }
        "pair_round" => {
            let a = actor()?;
            let event = req("event")?;
            if !event_auth_check(conn, &event, &a)? { return Err(PortErr::unauthorized("Unauthorized")); }
            pair_next_round(conn, &event)
        }
        "resolve_round" => {
            let a = actor()?;
            let event = req("event")?;
            if !event_auth_check(conn, &event, &a)? { return Err(PortErr::unauthorized("Unauthorized")); }
            resolve_round(conn, &event)
        }
        "series_standings" => {
            let series = req("series")?;
            let season = get("season").and_then(|s| s.parse().ok()).unwrap_or(0);
            series_season_standings(conn, &series, season)
        }
        "ratings" => {
            Ok(json!({"ratings": ratings_rows(conn, get("player").as_deref(), get("event").as_deref(), get("format").as_deref())?}))
        }
        "judge_calls" => {
            judge_calls_list(conn, get("event").as_deref(), get("status").as_deref())
        }
        "judge_resolve" => {
            let id = req("id")?.parse::<i64>().map_err(|_| PortErr::bad("invalid id"))?;
            judge_call_resolve(conn, id, &req("resolution")?)
        }
        "timer_status" => timer_status(conn, &req("event")?),
        "invitations" => invitations_list(conn, &req("event")?),
        "coverage_list" => coverage_list(conn, &req("event")?),
        "events" => event_list(conn, get("series").as_deref(), get("format").as_deref(), get("season").and_then(|s| s.parse().ok())),
        "players" => players_list(conn),
        "export" => {
            let event = req("event")?;
            let kind = get("kind").unwrap_or_else(|| "event".into());
            let format = get("format").unwrap_or_else(|| "json".into());
            export_event(conn, &event, &kind, &format)
        }
        "register_player" => {
            let name = req("name")?;
            player_register(conn, &name, get("password").as_deref().unwrap_or(""), get("email").as_deref(), false, 0.0, None, None, None, None, false)
        }
        "update_player" => {
            let name = req("name")?;
            player_update(conn, &name, get("email").as_deref(), None, None, get("discord_id").as_deref(), get("discord_handle").as_deref(), get("mtgo").as_deref(), get("mtga").as_deref(), None, None)
        }
        "import_cards" => {
            let path = req("path")?;
            import_cards(conn, data_dir, Path::new(&path))
        }
        "import_event" => {
            let path = req("path")?;
            import_event_snapshot(conn, data_dir, Path::new(&path))
        }
        "finalize_event" => {
            let a = actor()?;
            let event = req("event")?;
            if !event_auth_check(conn, &event, &a)? { return Err(PortErr::unauthorized("Unauthorized")); }
            event_finalize(conn, &event)
        }
        other => Err(PortErr::bad(format!("Unknown action '{other}'"))),
    }
}
