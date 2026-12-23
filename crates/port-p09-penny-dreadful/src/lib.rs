//! P09 — clean-room single-binary parity port of Penny Dreadful Tools.
//!
//! Data comes only from the embedded committed fixtures and user-supplied imports.
//! No Python runtime, no scraping, no network fetches, no invented rows: fixtures are
//! recorded with SHA-256 provenance on first open and every import is hashed.

use anyhow::{anyhow, bail, Context, Result};
use port_core::{open_db, record_provenance, sha256_hex, VERSION};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const PORT_ID: &str = "p09-penny-dreadful";
pub const ADMIN_DEFAULT_TOKEN: &str = "pdt-admin-local";

const FIXTURE_SEASONS: &[u8] = include_bytes!("../fixtures/seasons.json");
const FIXTURE_LEAGUES: &[u8] = include_bytes!("../fixtures/leagues.json");
const FIXTURE_ARCHETYPES: &[u8] = include_bytes!("../fixtures/archetypes.json");
const FIXTURE_ACHIEVEMENTS: &[u8] = include_bytes!("../fixtures/achievements.json");
const FIXTURE_GLOSSARY: &[u8] = include_bytes!("../fixtures/glossary.json");
const FIXTURE_LOG: &[u8] = include_bytes!("../fixtures/mtgo-fixture.log");
const MIGRATION_INIT: &str = include_str!("../migrations/0001_init.sql");

pub fn fixture_hashes() -> Vec<(String, String, usize)> {
    [
        ("fixtures/seasons.json", FIXTURE_SEASONS),
        ("fixtures/leagues.json", FIXTURE_LEAGUES),
        ("fixtures/archetypes.json", FIXTURE_ARCHETYPES),
        ("fixtures/achievements.json", FIXTURE_ACHIEVEMENTS),
        ("fixtures/glossary.json", FIXTURE_GLOSSARY),
        ("fixtures/mtgo-fixture.log", FIXTURE_LOG),
    ]
    .iter()
    .map(|(name, bytes)| (name.to_string(), sha256_hex(bytes), bytes.len()))
    .collect()
}

/// Upstream Discord bot command names observed in the cloned Penny-Dreadful-Tools
/// `discordbot/commands/` directory (used as verb inventory; behavior is clean-room).
pub const BOT_VERBS: &[&str] = &[
    "art", "barbs", "bug", "burningofxinye", "clearimagecache", "configure", "debug",
    "downtimes", "dreadrise", "echo", "explain", "flavor", "google", "history", "hype", "img",
    "invite", "kickoff", "legal", "mana", "modobug", "modofail", "mos_league", "odds", "oracle",
    "p1p1", "patreon", "pd500", "price", "quality", "randomcard", "randomdeck", "reboot",
    "resources", "rhinos", "rotation", "rulings", "scry", "spoiler", "status", "supersaturday",
    "swiss", "sync", "time", "tournament", "update", "version", "welcome", "whois", "help",
];

#[derive(Debug, Clone)]
pub struct CardRow {
    pub name: String,
    pub oracle_id: String,
    pub sets: Vec<String>,
    pub legalities: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct SeasonRule {
    pub id: i64,
    pub code: String,
    pub name: String,
    pub number: i64,
    pub starts: String,
    pub ends: String,
    pub rotation_date: String,
    pub legal_sets: Vec<String>,
    pub supplemental_sets: Vec<String>,
    pub bans: Vec<String>,
    pub additions: Vec<String>,
    pub base_formats: Vec<String>,
}

impl SeasonRule {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "code": self.code,
            "name": self.name,
            "number": self.number,
            "starts": self.starts,
            "ends": self.ends,
            "rotation_date": self.rotation_date,
            "legal_sets": self.legal_sets,
            "supplemental_sets": self.supplemental_sets,
            "bans": self.bans,
            "additions": self.additions,
            "base_formats": self.base_formats,
        })
    }
}

pub struct App {
    pub conn: Connection,
    pub data_dir: PathBuf,
    pub admin_token: String,
}

fn json_vec(raw: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(raw).unwrap_or_default()
}

fn contains_ci(list: &[String], needle: &str) -> bool {
    list.iter().any(|v| v.eq_ignore_ascii_case(needle))
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// Clean-room segmented mana-colour bar rendered from an archetype's colour letters.
fn mana_bar(colors: &[String]) -> String {
    let mut out = String::from(r#"<span class="mana-bar" aria-hidden="true">"#);
    for c in colors {
        let cls = match c.as_str() {
            "W" => "mana-w",
            "U" => "mana-u",
            "B" => "mana-b",
            "R" => "mana-r",
            "G" => "mana-g",
            _ => continue,
        };
        out.push_str(&format!(r#"<span class="{cls}"></span>"#));
    }
    out.push_str("</span>");
    out
}

pub fn today_iso() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn days_from_date(date: &str) -> Option<i64> {
    let parts: Vec<&str> = date.split('-').collect();
    if parts.len() != 3 {
        return None;
    }
    let y: i64 = parts[0].parse().ok()?;
    let m: i64 = parts[1].parse().ok()?;
    let d: i64 = parts[2].parse().ok()?;
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

fn load_card_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<CardRow> {
    let name: String = row.get(0)?;
    let oracle_id: String = row.get(1)?;
    let sets_json: String = row.get(2)?;
    let legalities_json: String = row.get(3)?;
    let sets = json_vec(&sets_json);
    let legalities = serde_json::from_str::<BTreeMap<String, String>>(&legalities_json)
        .unwrap_or_default();
    Ok(CardRow { name, oracle_id, sets, legalities })
}

fn load_season_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SeasonRule> {
    Ok(SeasonRule {
        id: row.get(0)?,
        code: row.get(1)?,
        name: row.get(2)?,
        number: row.get(3)?,
        starts: row.get(4)?,
        ends: row.get(5)?,
        rotation_date: row.get(6)?,
        legal_sets: json_vec(&row.get::<_, String>(7)?),
        supplemental_sets: json_vec(&row.get::<_, String>(8)?),
        bans: json_vec(&row.get::<_, String>(9)?),
        additions: json_vec(&row.get::<_, String>(10)?),
        base_formats: json_vec(&row.get::<_, String>(11)?),
    })
}

/// Derive a card's legality in a season by rule.
/// Returns `(legal, reason)`: a season ban wins; additions are legal; then a printing
/// in the season's rotating set window or supplemental sets; then base-format legality.
pub fn evaluate_card(card: &CardRow, season: &SeasonRule) -> (bool, String) {
    if contains_ci(&season.bans, &card.name) {
        return (false, "banned".to_string());
    }
    if contains_ci(&season.additions, &card.name) {
        return (true, "addition".to_string());
    }
    for set in &season.legal_sets {
        if contains_ci(&card.sets, set) {
            return (true, format!("printing:{}", set.to_uppercase()));
        }
    }
    for set in &season.supplemental_sets {
        if contains_ci(&card.sets, set) {
            return (true, format!("printing:{}", set.to_uppercase()));
        }
    }
    for fmt in &season.base_formats {
        if let Some((_, status)) = card
            .legalities
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(fmt))
        {
            if status.eq_ignore_ascii_case("legal") {
                return (true, format!("format:{}", fmt.to_lowercase()));
            }
            if status.eq_ignore_ascii_case("restricted") {
                return (true, format!("restricted:{}", fmt.to_lowercase()));
            }
        }
    }
    (false, "not_in_legal_pool".to_string())
}

impl App {
    pub fn open(data_dir: &Path, admin_token: &str) -> Result<App> {
        fs::create_dir_all(data_dir)?;
        let migrations = [("0001_init", MIGRATION_INIT)];
        let conn = open_db(data_dir, &migrations)?;
        let mut app = App {
            conn,
            data_dir: data_dir.to_path_buf(),
            admin_token: admin_token.to_string(),
        };
        app.seed_if_empty()?;
        let log_text = std::str::from_utf8(FIXTURE_LOG).context("embedded log fixture is UTF-8")?;
        app.import_log_text(log_text, "embedded:fixtures/mtgo-fixture.log")?;
        Ok(app)
    }

    fn meta_get(&self, key: &str) -> Option<String> {
        self.conn
            .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
            .optional()
            .ok()
            .flatten()
    }


    fn seed_if_empty(&mut self) -> Result<()> {
        if self.meta_get("seeded").as_deref() == Some("1") {
            return Ok(());
        }
        let seasons_doc: Value =
            serde_json::from_slice(FIXTURE_SEASONS).context("parse seasons fixture")?;
        let leagues_doc: Value =
            serde_json::from_slice(FIXTURE_LEAGUES).context("parse leagues fixture")?;
        let archetypes_doc: Value =
            serde_json::from_slice(FIXTURE_ARCHETYPES).context("parse archetypes fixture")?;
        let achievements_doc: Value =
            serde_json::from_slice(FIXTURE_ACHIEVEMENTS).context("parse achievements fixture")?;
        let tx = self.conn.transaction()?;
        for s in seasons_doc["seasons"].as_array().cloned().unwrap_or_default() {
            tx.execute(
                "INSERT OR REPLACE INTO seasons(id, code, name, number, starts, ends, rotation_date, legal_sets, supplemental_sets, bans, additions, base_formats)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    s["id"].as_i64().unwrap_or(0),
                    s["code"].as_str().unwrap_or(""),
                    s["name"].as_str().unwrap_or(""),
                    s["number"].as_i64().unwrap_or(0),
                    s["starts"].as_str().unwrap_or(""),
                    s["ends"].as_str().unwrap_or(""),
                    s["rotation_date"].as_str().unwrap_or(""),
                    s["legal_sets"].to_string(),
                    s["supplemental_sets"].to_string(),
                    s["bans"].to_string(),
                    s["additions"].to_string(),
                    s["base_formats"].to_string(),
                ],
            )?;
        }
        for c in seasons_doc["cards"].as_array().cloned().unwrap_or_default() {
            let name = c["name"].as_str().unwrap_or("");
            if name.is_empty() {
                continue;
            }
            tx.execute(
                "INSERT OR REPLACE INTO cards(name, oracle_id, sets_json, legalities_json) VALUES (?1, ?2, ?3, ?4)",
                params![
                    name,
                    c["oracle_id"].as_str().unwrap_or(""),
                    c["sets"].to_string(),
                    c["legalities"].to_string(),
                ],
            )?;
        }
        for a in archetypes_doc["archetypes"].as_array().cloned().unwrap_or_default() {
            tx.execute(
                "INSERT OR REPLACE INTO archetypes(id, name, key_cards, colors, description) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    a["id"].as_str().unwrap_or(""),
                    a["name"].as_str().unwrap_or(""),
                    a["key_cards"].to_string(),
                    a["colors"].to_string(),
                    a["description"].as_str().unwrap_or(""),
                ],
            )?;
        }
        for a in achievements_doc["achievements"].as_array().cloned().unwrap_or_default() {
            tx.execute(
                "INSERT OR REPLACE INTO achievement_defs(key, name, description) VALUES (?1, ?2, ?3)",
                params![
                    a["key"].as_str().unwrap_or(""),
                    a["name"].as_str().unwrap_or(""),
                    a["description"].as_str().unwrap_or(""),
                ],
            )?;
        }
        for p in leagues_doc["people"].as_array().cloned().unwrap_or_default() {
            tx.execute(
                "INSERT OR REPLACE INTO people(name, discord_id, mtgo_username) VALUES (?1, ?2, ?3)",
                params![
                    p["name"].as_str().unwrap_or(""),
                    p["discord_id"].as_str(),
                    p["mtgo_username"].as_str(),
                ],
            )?;
        }
        for c in leagues_doc["competitions"].as_array().cloned().unwrap_or_default() {
            tx.execute(
                "INSERT OR REPLACE INTO competitions(id, name, type, season_id, format, starts) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    c["id"].as_i64().unwrap_or(0),
                    c["name"].as_str().unwrap_or(""),
                    c["type"].as_str().unwrap_or(""),
                    c["season_id"].as_i64().unwrap_or(0),
                    c["format"].as_str().unwrap_or("Penny Dreadful"),
                    c["starts"].as_str().unwrap_or(""),
                ],
            )?;
        }
        for d in leagues_doc["decks"].as_array().cloned().unwrap_or_default() {
            tx.execute(
                "INSERT OR REPLACE INTO decks(id, person, name, archetype_id, competition_id, format, cards_json, sideboard_json, votes, status)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, 'active')",
                params![
                    d["id"].as_i64().unwrap_or(0),
                    d["person"].as_str().unwrap_or(""),
                    d["name"].as_str().unwrap_or(""),
                    d["archetype_id"].as_str(),
                    d["competition_id"].as_i64(),
                    d["format"].as_str().unwrap_or("Penny Dreadful"),
                    d["cards"].to_string(),
                    d["sideboard"].to_string(),
                ],
            )?;
        }
        for m in leagues_doc["matches"].as_array().cloned().unwrap_or_default() {
            tx.execute(
                "INSERT OR REPLACE INTO matches(id, competition_id, season_id, left_person, right_person, left_deck_id, right_deck_id, left_games, right_games, round, played_at, source)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    m["id"].as_i64().unwrap_or(0),
                    m["competition_id"].as_i64(),
                    m["season_id"].as_i64().unwrap_or(0),
                    m["left_person"].as_str().unwrap_or(""),
                    m["right_person"].as_str().unwrap_or(""),
                    m["left_deck_id"].as_i64(),
                    m["right_deck_id"].as_i64(),
                    m["left_games"].as_i64().unwrap_or(0),
                    m["right_games"].as_i64().unwrap_or(0),
                    m["round"].as_i64().unwrap_or(1),
                    m["played_at"].as_str().unwrap_or(""),
                    m["source"].as_str().unwrap_or("fixture"),
                ],
            )?;
        }
        tx.execute("INSERT INTO meta(key, value) VALUES ('seeded', '1') ON CONFLICT(key) DO UPDATE SET value = excluded.value", [])?;
        tx.commit()?;
        for (name, sha, bytes) in fixture_hashes() {
            record_provenance(
                &self.data_dir,
                &format!("embedded:{name}"),
                &sha,
                bytes,
            )?;
        }
        Ok(())
    }

    // ---------------------------------------------------------------- seasons

    pub fn seasons(&self) -> Result<Vec<SeasonRule>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, code, name, number, starts, ends, rotation_date, legal_sets, supplemental_sets, bans, additions, base_formats FROM seasons ORDER BY id",
        )?;
        let rows = stmt.query_map([], load_season_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn cards(&self) -> Result<Vec<CardRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT name, oracle_id, sets_json, legalities_json FROM cards ORDER BY name COLLATE NOCASE",
        )?;
        let rows = stmt.query_map([], load_card_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn find_season(&self, season_ref: &str) -> Result<SeasonRule> {
        if season_ref.eq_ignore_ascii_case("current") {
            return self.current_season();
        }
        let seasons = self.seasons()?;
        for s in seasons {
            if let Ok(id) = season_ref.parse::<i64>() {
                if s.id == id {
                    return Ok(s);
                }
            }
            if s.code.eq_ignore_ascii_case(season_ref)
                || s.name.eq_ignore_ascii_case(season_ref)
                || s.number.to_string() == season_ref
            {
                return Ok(s);
            }
        }
        bail!("season_not_found: {season_ref}")
    }

    pub fn current_season_for(&self, date: &str) -> Result<SeasonRule> {
        let seasons = self.seasons()?;
        if seasons.is_empty() {
            bail!("no_seasons");
        }
        let mut chosen = seasons[0].clone();
        for s in &seasons {
            if s.starts.as_str() <= date {
                chosen = s.clone();
            }
        }
        Ok(chosen)
    }

    pub fn current_season(&self) -> Result<SeasonRule> {
        self.current_season_for(&today_iso())
    }

    pub fn derive_legal(&self, season: &SeasonRule) -> Result<Value> {
        let cards = self.cards()?;
        let mut legal_cards: Vec<Value> = Vec::new();
        let mut names: Vec<String> = Vec::new();
        for card in &cards {
            let (legal, because) = evaluate_card(card, season);
            if legal {
                names.push(card.name.clone());
                legal_cards.push(json!({
                    "name": card.name,
                    "oracle_id": card.oracle_id,
                    "because": because,
                }));
            }
        }
        legal_cards.sort_by(|a, b| {
            a["name"]
                .as_str()
                .unwrap_or("")
                .to_lowercase()
                .cmp(&b["name"].as_str().unwrap_or("").to_lowercase())
        });
        names.sort_by_key(|n| n.to_lowercase());
        let hash = sha256_hex(names.join("\n").as_bytes());
        Ok(json!({
            "season_id": season.id,
            "code": season.code,
            "name": season.name,
            "rotation_date": season.rotation_date,
            "legal_sets": season.legal_sets,
            "supplemental_sets": season.supplemental_sets,
            "bans": season.bans,
            "additions": season.additions,
            "base_formats": season.base_formats,
            "count": legal_cards.len(),
            "hash": hash,
            "cards": legal_cards,
        }))
    }

    pub fn seasons_summary(&self) -> Result<Value> {
        let mut list = Vec::new();
        for season in self.seasons()? {
            let legal = self.derive_legal(&season)?;
            list.push(json!({
                "id": season.id,
                "code": season.code,
                "name": season.name,
                "starts": season.starts,
                "ends": season.ends,
                "legal_sets": season.legal_sets,
                "bans": season.bans,
                "legal_count": legal["count"],
                "hash": legal["hash"],
            }));
        }
        Ok(json!({"format": "Penny Dreadful", "count": list.len(), "seasons": list}))
    }

    pub fn season_detail(&self, season_ref: &str) -> Result<Value> {
        let season = self.find_season(season_ref)?;
        let legal = self.derive_legal(&season)?;
        Ok(json!({"season": season.to_json(), "legal": legal}))
    }

    pub fn card_status(&self, season_ref: &str, card_name: &str) -> Result<Value> {
        let season = self.find_season(season_ref)?;
        let cards = self.cards()?;
        let Some(card) = cards
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(card_name.trim()))
        else {
            bail!("card_not_found: {card_name}");
        };
        let (legal, because) = evaluate_card(card, &season);
        let legal_doc = self.derive_legal(&season)?;
        Ok(json!({
            "card": card.name,
            "oracle_id": card.oracle_id,
            "season_id": season.id,
            "code": season.code,
            "season": season.name,
            "legal": legal,
            "because": because,
            "legal_count": legal_doc["count"],
            "hash": legal_doc["hash"],
        }))
    }

    pub fn card_history(&self, card_name: &str) -> Result<Value> {
        let cards = self.cards()?;
        let Some(card) = cards
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(card_name.trim()))
        else {
            bail!("card_not_found: {card_name}");
        };
        let mut history = Vec::new();
        let mut changes = 0i64;
        let mut prev_legal: Option<bool> = None;
        for season in self.seasons()? {
            let (legal, because) = evaluate_card(card, &season);
            if let Some(prev) = prev_legal {
                if prev != legal {
                    changes += 1;
                }
            }
            prev_legal = Some(legal);
            history.push(json!({
                "season_id": season.id,
                "code": season.code,
                "season": season.name,
                "starts": season.starts,
                "legal": legal,
                "because": because,
            }));
        }
        Ok(json!({
            "card": card.name,
            "oracle_id": card.oracle_id,
            "seasons": history,
            "changes": changes,
        }))
    }

    pub fn rotation(&self, date: Option<&str>) -> Result<Value> {
        let date_owned = date.map(|s| s.to_string()).unwrap_or_else(today_iso);
        let date = date_owned.as_str();
        let current = self.current_season_for(date)?;
        let seasons = self.seasons()?;
        let next = seasons
            .iter()
            .find(|s| s.starts.as_str() > current.starts.as_str())
            .cloned();
        let days_until_next = next.as_ref().and_then(|n| {
            let a = days_from_date(&date)?;
            let b = days_from_date(&n.starts)?;
            Some(b - a)
        });
        let legal = self.derive_legal(&current)?;
        let next_json = next.as_ref().map(|n| n.to_json());
        Ok(json!({
            "date": date,
            "current": current.to_json(),
            "next": next_json,
            "next_rotation": next.as_ref().map(|n| n.starts.clone()),
            "days_until_next": days_until_next,
            "legal_count": legal["count"],
            "hash": legal["hash"],
            "rotation_model": "rotating set window with supplemental sets, season bans and additions",
        }))
    }

    pub fn rotation_changes(&self, season_ref: Option<&str>) -> Result<Value> {
        let target = match season_ref {
            Some(r) => self.find_season(r)?,
            None => self.current_season()?,
        };
        let seasons = self.seasons()?;
        let previous = seasons
            .iter()
            .filter(|s| s.id < target.id)
            .cloned()
            .last();
        let cards = self.cards()?;
        let mut additions = Vec::new();
        let mut removals = Vec::new();
        if let Some(ref prev) = previous {
            for card in &cards {
                let (old_legal, old_reason) = evaluate_card(card, prev);
                let (new_legal, new_reason) = evaluate_card(card, &target);
                if !old_legal && new_legal {
                    additions.push(json!({"name": card.name, "because": new_reason}));
                } else if old_legal && !new_legal {
                    removals.push(json!({"name": card.name, "from": old_reason, "to": new_reason}));
                }
            }
        }
        Ok(json!({
            "season_id": target.id,
            "code": target.code,
            "previous": previous.as_ref().map(|p| json!({"id": p.id, "code": p.code})),
            "added": additions,
            "removed": removals,
        }))
    }

    // ---------------------------------------------------------------- leagues

    fn load_matches_raw(&self, season: Option<i64>, competition: Option<i64>) -> Result<Vec<Value>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, competition_id, season_id, left_person, right_person, left_deck_id, right_deck_id, left_games, right_games, round, played_at, source FROM matches ORDER BY id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(json!({
                "id": row.get::<_, i64>(0)?,
                "competition_id": row.get::<_, Option<i64>>(1)?,
                "season_id": row.get::<_, i64>(2)?,
                "left_person": row.get::<_, String>(3)?,
                "right_person": row.get::<_, String>(4)?,
                "left_deck_id": row.get::<_, Option<i64>>(5)?,
                "right_deck_id": row.get::<_, Option<i64>>(6)?,
                "left_games": row.get::<_, i64>(7)?,
                "right_games": row.get::<_, i64>(8)?,
                "round": row.get::<_, i64>(9)?,
                "played_at": row.get::<_, String>(10)?,
                "source": row.get::<_, String>(11)?,
            }))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let m = r?;
            if let Some(s) = season {
                if m["season_id"].as_i64() != Some(s) {
                    continue;
                }
            }
            if let Some(c) = competition {
                if m["competition_id"].as_i64() != Some(c) {
                    continue;
                }
            }
            out.push(m);
        }
        Ok(out)
    }

    pub fn competitions(&self) -> Result<Value> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, type, season_id, format, starts FROM competitions ORDER BY id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(json!({
                "id": row.get::<_, i64>(0)?,
                "name": row.get::<_, String>(1)?,
                "type": row.get::<_, String>(2)?,
                "season_id": row.get::<_, i64>(3)?,
                "format": row.get::<_, String>(4)?,
                "starts": row.get::<_, String>(5)?,
            }))
        })?;
        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(json!({"count": list.len(), "competitions": list}))
    }

    pub fn deck_league_record(&self, deck_id: i64) -> Result<Value> {
        let matches = self.load_matches_raw(None, None)?;
        let mut wins = 0i64;
        let mut losses = 0i64;
        let mut draws = 0i64;
        let mut games_won = 0i64;
        let mut games_lost = 0i64;
        for m in &matches {
            let left = m["left_deck_id"].as_i64();
            let right = m["right_deck_id"].as_i64();
            let lg = m["left_games"].as_i64().unwrap_or(0);
            let rg = m["right_games"].as_i64().unwrap_or(0);
            let (my_games, opp_games, is_left) = if left == Some(deck_id) {
                (lg, rg, true)
            } else if right == Some(deck_id) {
                (rg, lg, false)
            } else {
                continue;
            };
            games_won += my_games;
            games_lost += opp_games;
            let _ = is_left;
            if my_games > opp_games {
                wins += 1;
            } else if my_games < opp_games {
                losses += 1;
            } else {
                draws += 1;
            }
        }
        let points = wins * 3 + draws;
        let trophy = wins == 5 && losses == 0 && draws == 0;
        Ok(json!({
            "deck_id": deck_id,
            "wins": wins,
            "losses": losses,
            "draws": draws,
            "games_won": games_won,
            "games_lost": games_lost,
            "points": points,
            "record": format!("{wins}-{losses}"),
            "trophy": trophy,
        }))
    }

    pub fn competition_detail(&self, id: i64) -> Result<Value> {
        let comp = self
            .conn
            .query_row(
                "SELECT id, name, type, season_id, format, starts FROM competitions WHERE id = ?1",
                [id],
                |row| {
                    Ok(json!({
                        "id": row.get::<_, i64>(0)?,
                        "name": row.get::<_, String>(1)?,
                        "type": row.get::<_, String>(2)?,
                        "season_id": row.get::<_, i64>(3)?,
                        "format": row.get::<_, String>(4)?,
                        "starts": row.get::<_, String>(5)?,
                    }))
                },
            )
            .optional()?
            .ok_or_else(|| anyhow!("competition_not_found: {id}"))?;
        let mut stmt = self.conn.prepare(
            "SELECT id, person, name, archetype_id, votes, status, cards_json, created_at FROM decks WHERE competition_id = ?1 AND status != 'retired' ORDER BY id",
        )?;
        let rows = stmt.query_map([id], |row| {
            Ok(json!({
                "id": row.get::<_, i64>(0)?,
                "person": row.get::<_, String>(1)?,
                "name": row.get::<_, String>(2)?,
                "archetype_id": row.get::<_, Option<String>>(3)?,
                "votes": row.get::<_, i64>(4)?,
                "status": row.get::<_, String>(5)?,
                "cards": json_vec(&row.get::<_, String>(6)?),
                "created_at": row.get::<_, String>(7)?,
            }))
        })?;
        let mut entries = Vec::new();
        for r in rows {
            let mut deck = r?;
            let deck_id = deck["id"].as_i64().unwrap_or(0);
            let rec = self.deck_league_record(deck_id)?;
            deck["wins"] = rec["wins"].clone();
            deck["losses"] = rec["losses"].clone();
            deck["draws"] = rec["draws"].clone();
            deck["points"] = rec["points"].clone();
            deck["record"] = rec["record"].clone();
            deck["trophy"] = rec["trophy"].clone();
            entries.push(deck);
        }
        entries.sort_by(|a, b| {
            b["points"]
                .as_i64()
                .cmp(&a["points"].as_i64())
                .then(b["wins"].as_i64().cmp(&a["wins"].as_i64()))
                .then(
                    a["name"]
                        .as_str()
                        .unwrap_or("")
                        .cmp(b["name"].as_str().unwrap_or("")),
                )
        });
        let matches = self.load_matches_raw(None, Some(id))?;
        Ok(json!({
            "competition": comp,
            "entries": entries,
            "matches": matches,
        }))
    }

    pub fn leaderboard(&self, season: Option<i64>, competition: Option<i64>) -> Result<Value> {
        let matches = self.load_matches_raw(season, competition)?;
        let mut rows_map: BTreeMap<String, (i64, i64, i64, i64, i64)> = BTreeMap::new();
        for m in &matches {
            let lp = m["left_person"].as_str().unwrap_or("").to_string();
            let rp = m["right_person"].as_str().unwrap_or("").to_string();
            let lg = m["left_games"].as_i64().unwrap_or(0);
            let rg = m["right_games"].as_i64().unwrap_or(0);
            for (name, mine, theirs) in [(&lp, lg, rg), (&rp, rg, lg)] {
                let e = rows_map.entry(name.clone()).or_default();
                e.0 += 1;
                e.3 += mine;
                e.4 += theirs;
                if mine > theirs {
                    e.1 += 1;
                } else if mine < theirs {
                    e.2 += 1;
                }
            }
        }
        let trophies = self.trophy_counts(season, competition)?;
        let mut rows: Vec<Value> = rows_map
            .into_iter()
            .map(|(person, (played, wins, losses, gw, gl))| {
                let draws = played - wins - losses;
                let points = wins * 3 + draws;
                let win_rate = if played > 0 {
                    ((wins as f64 / played as f64) * 10_000.0).round() / 10_000.0
                } else {
                    0.0
                };
                json!({
                    "person": person,
                    "matches": played,
                    "wins": wins,
                    "losses": losses,
                    "draws": draws,
                    "points": points,
                    "games_won": gw,
                    "games_lost": gl,
                    "win_rate": win_rate,
                    "trophies": trophies.get(&person.to_lowercase()).copied().unwrap_or(0),
                })
            })
            .collect();
        rows.sort_by(|a, b| {
            b["points"]
                .as_i64()
                .cmp(&a["points"].as_i64())
                .then(b["wins"].as_i64().cmp(&a["wins"].as_i64()))
                .then(
                    a["person"]
                        .as_str()
                        .unwrap_or("")
                        .cmp(b["person"].as_str().unwrap_or("")),
                )
        });
        for (i, row) in rows.iter_mut().enumerate() {
            row["rank"] = json!(i + 1);
        }
        Ok(json!({
            "season": season,
            "competition": competition,
            "count": rows.len(),
            "rows": rows,
        }))
    }

    fn trophy_counts(
        &self,
        season: Option<i64>,
        competition: Option<i64>,
    ) -> Result<HashMap<String, i64>> {
        let mut counts: HashMap<String, i64> = HashMap::new();
        let decks = self.trophy_entries(season, competition)?;
        for d in decks {
            let person = d["person"].as_str().unwrap_or("").to_lowercase();
            *counts.entry(person).or_default() += 1;
        }
        Ok(counts)
    }

    fn trophy_entries(&self, season: Option<i64>, competition: Option<i64>) -> Result<Vec<Value>> {
        let mut stmt = self.conn.prepare(
            "SELECT d.id, d.person, d.name, d.competition_id, c.name, c.season_id, c.type
             FROM decks d JOIN competitions c ON c.id = d.competition_id
             WHERE c.type = 'league' AND d.status != 'retired' ORDER BY d.id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, String>(6)?,
            ))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (deck_id, person, deck_name, comp_id, comp_name, s_id, _ctype) = r?;
            if let Some(s) = season {
                if s_id != s {
                    continue;
                }
            }
            if let Some(c) = competition {
                if comp_id != c {
                    continue;
                }
            }
            let rec = self.deck_league_record(deck_id)?;
            if rec["trophy"].as_bool() == Some(true) {
                out.push(json!({
                    "deck_id": deck_id,
                    "person": person,
                    "deck": deck_name,
                    "competition_id": comp_id,
                    "competition": comp_name,
                    "wins": rec["wins"],
                    "losses": rec["losses"],
                    "points": rec["points"],
                    "record": rec["record"],
                }));
            }
        }
        Ok(out)
    }

    pub fn trophies(
        &self,
        season: Option<i64>,
        competition: Option<i64>,
        person: Option<&str>,
    ) -> Result<Value> {
        let mut entries = self.trophy_entries(season, competition)?;
        if let Some(p) = person {
            entries.retain(|e| {
                e["person"]
                    .as_str()
                    .map(|v| v.eq_ignore_ascii_case(p))
                    .unwrap_or(false)
            });
        }
        let mut counts: BTreeMap<String, i64> = BTreeMap::new();
        for e in &entries {
            *counts
                .entry(e["person"].as_str().unwrap_or("").to_string())
                .or_default() += 1;
        }
        let counts_list: Vec<Value> = counts
            .into_iter()
            .map(|(person, trophies)| json!({"person": person, "trophies": trophies}))
            .collect();
        Ok(json!({"count": entries.len(), "entries": entries, "counts": counts_list}))
    }

    pub fn matches(&self, season: Option<i64>, competition: Option<i64>) -> Result<Value> {
        let matches = self.load_matches_raw(season, competition)?;
        Ok(json!({"count": matches.len(), "matches": matches}))
    }

    pub fn match_detail(&self, id: i64) -> Result<Value> {
        let matches = self.load_matches_raw(None, None)?;
        let Some(m) = matches.into_iter().find(|m| m["id"].as_i64() == Some(id)) else {
            bail!("match_not_found: {id}");
        };
        let deck_info = |deck_id: Option<i64>| -> Option<Value> {
            let id = deck_id?;
            self.conn
                .query_row(
                    "SELECT id, name, person, archetype_id FROM decks WHERE id = ?1",
                    [id],
                    |row| {
                        Ok(json!({
                            "id": row.get::<_, i64>(0)?,
                            "name": row.get::<_, String>(1)?,
                            "person": row.get::<_, String>(2)?,
                            "archetype_id": row.get::<_, Option<String>>(3)?,
                        }))
                    },
                )
                .optional()
                .ok()
                .flatten()
        };
        let mut doc = m.clone();
        doc["left_deck"] = deck_info(m["left_deck_id"].as_i64()).unwrap_or(Value::Null);
        doc["right_deck"] = deck_info(m["right_deck_id"].as_i64()).unwrap_or(Value::Null);
        Ok(doc)
    }

    pub fn scoreboard(&self) -> Result<Value> {
        let lb = self.leaderboard(None, None)?;
        let tr = self.trophies(None, None, None)?;
        Ok(json!({
            "leaderboard": lb["rows"],
            "trophies": tr["entries"],
            "recent_matches": self.matches(None, None)?["matches"],
        }))
    }

    // ---------------------------------------------------------------- metagame

    pub fn archetypes(&self) -> Result<Value> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, key_cards, colors, description FROM archetypes ORDER BY id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(json!({
                "id": row.get::<_, String>(0)?,
                "name": row.get::<_, String>(1)?,
                "key_cards": json_vec(&row.get::<_, String>(2)?),
                "colors": json_vec(&row.get::<_, String>(3)?),
                "description": row.get::<_, String>(4)?,
            }))
        })?;
        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(json!({"count": list.len(), "archetypes": list}))
    }

    /// Classify a deck's cards by the archetype with the most key-card matches.
    /// Requires at least two key cards; otherwise the deck is unclassified (None).
    pub fn classify_cards(&self, cards: &[String]) -> Result<Option<String>> {
        let norms: BTreeSet<String> = cards
            .iter()
            .map(|c| c.trim().to_lowercase())
            .filter(|c| !c.is_empty())
            .collect();
        let archs = self.archetypes()?;
        let mut best: Option<(String, usize)> = None;
        for a in archs["archetypes"].as_array().cloned().unwrap_or_default() {
            let id = a["id"].as_str().unwrap_or("").to_string();
            let key_cards: Vec<String> = a["key_cards"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .filter_map(|v| v.as_str().map(|s| s.to_lowercase()))
                .collect();
            let score = key_cards.iter().filter(|k| norms.contains(*k)).count();
            let better = match &best {
                None => true,
                Some((bid, bscore)) => score > *bscore || (score == *bscore && id < *bid),
            };
            if better {
                best = Some((id, score));
            }
        }
        match best {
            Some((id, score)) if score >= 2 => Ok(Some(id)),
            _ => Ok(None),
        }
    }

    pub fn metagame(&self, season: Option<i64>) -> Result<Value> {
        let mut stmt = self.conn.prepare(
            "SELECT COALESCE(d.archetype_id, 'unclassified') AS aid, COUNT(*)
             FROM decks d LEFT JOIN competitions c ON c.id = d.competition_id
             WHERE d.status != 'retired' GROUP BY aid ORDER BY COUNT(*) DESC, aid",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        let mut counts: BTreeMap<String, i64> = BTreeMap::new();
        let mut total = 0i64;
        for r in rows {
            let (aid, count) = r?;
            counts.insert(aid, count);
            total += count;
        }
        if let Some(s) = season {
            let mut stmt = self.conn.prepare(
                "SELECT COALESCE(d.archetype_id, 'unclassified') AS aid, COUNT(*)
                 FROM decks d JOIN competitions c ON c.id = d.competition_id
                 WHERE d.status != 'retired' AND c.season_id = ?1 GROUP BY aid ORDER BY COUNT(*) DESC, aid",
            )?;
            let rows = stmt.query_map([s], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })?;
            counts.clear();
            total = 0;
            for r in rows {
                let (aid, count) = r?;
                counts.insert(aid, count);
                total += count;
            }
        }
        let archs = self.archetypes()?;
        let mut names: HashMap<String, Value> = HashMap::new();
        for a in archs["archetypes"].as_array().cloned().unwrap_or_default() {
            names.insert(a["id"].as_str().unwrap_or("").to_string(), a);
        }
        let mut list = Vec::new();
        for (aid, count) in &counts {
            let share = if total > 0 {
                ((*count as f64 / total as f64) * 10_000.0).round() / 10_000.0
            } else {
                0.0
            };
            let meta = names.get(aid);
            list.push(json!({
                "id": aid,
                "name": meta.and_then(|m| m["name"].as_str()).unwrap_or(aid),
                "colors": meta.map(|m| m["colors"].clone()).unwrap_or(json!([])),
                "key_cards": meta.map(|m| m["key_cards"].clone()).unwrap_or(json!([])),
                "description": meta.and_then(|m| m["description"].as_str()).unwrap_or(""),
                "decks": count,
                "share": share,
            }));
        }
        Ok(json!({
            "season": season,
            "decks_total": total,
            "count": list.len(),
            "archetypes": list,
        }))
    }

    pub fn archetype_detail(&self, id: &str) -> Result<Value> {
        let archs = self.archetypes()?;
        let Some(arch) = archs["archetypes"]
            .as_array()
            .and_then(|a| a.iter().find(|x| x["id"].as_str() == Some(id)))
            .cloned()
        else {
            bail!("archetype_not_found: {id}");
        };
        let meta = self.metagame(None)?;
        let share = meta["archetypes"]
            .as_array()
            .and_then(|a| a.iter().find(|x| x["id"].as_str() == Some(id)))
            .cloned()
            .unwrap_or(Value::Null);
        let mut stmt = self.conn.prepare(
            "SELECT id, person, name, competition_id, votes, cards_json FROM decks WHERE archetype_id = ?1 AND status != 'retired' ORDER BY id",
        )?;
        let rows = stmt.query_map([id], |row| {
            Ok(json!({
                "id": row.get::<_, i64>(0)?,
                "person": row.get::<_, String>(1)?,
                "name": row.get::<_, String>(2)?,
                "competition_id": row.get::<_, Option<i64>>(3)?,
                "votes": row.get::<_, i64>(4)?,
                "cards": json_vec(&row.get::<_, String>(5)?),
            }))
        })?;
        let mut decks = Vec::new();
        for r in rows {
            decks.push(r?);
        }
        let mu = self.matchups(None)?;
        let row: Vec<Value> = mu["rows"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|r| r["archetype"].as_str() == Some(id))
            .collect();
        Ok(json!({
            "archetype": arch,
            "share": share,
            "decks": decks,
            "matchups": row,
        }))
    }

    pub fn matchups(&self, season: Option<i64>) -> Result<Value> {
        let matches = self.load_matches_raw(season, None)?;
        let arch_of_deck = |deck_id: Option<i64>| -> String {
            let Some(id) = deck_id else {
                return "unclassified".to_string();
            };
            self.conn
                .query_row(
                    "SELECT COALESCE(archetype_id, 'unclassified') FROM decks WHERE id = ?1",
                    [id],
                    |r| r.get::<_, String>(0),
                )
                .optional()
                .ok()
                .flatten()
                .unwrap_or_else(|| "unclassified".to_string())
        };
        let mut wins: HashMap<(String, String), i64> = HashMap::new();
        let mut ids: BTreeSet<String> = BTreeSet::new();
        for a in self.archetypes()?["archetypes"].as_array().cloned().unwrap_or_default() {
            if let Some(id) = a["id"].as_str() {
                ids.insert(id.to_string());
            }
        }
        for m in &matches {
            let la = arch_of_deck(m["left_deck_id"].as_i64());
            let ra = arch_of_deck(m["right_deck_id"].as_i64());
            ids.insert(la.clone());
            ids.insert(ra.clone());
            let lg = m["left_games"].as_i64().unwrap_or(0);
            let rg = m["right_games"].as_i64().unwrap_or(0);
            if lg > rg {
                *wins.entry((la, ra)).or_default() += 1;
            } else if rg > lg {
                *wins.entry((ra, la)).or_default() += 1;
            }
        }
        let id_list: Vec<String> = ids.into_iter().collect();
        let mut matrix = Map::new();
        let mut rows = Vec::new();
        for a in &id_list {
            let mut row = Map::new();
            for b in &id_list {
                let w = *wins.get(&(a.clone(), b.clone())).unwrap_or(&0);
                let l = *wins.get(&(b.clone(), a.clone())).unwrap_or(&0);
                if a == b {
                    // Mirror match wins counted once; present as one win for a vs a.
                    let w = *wins.get(&(a.clone(), b.clone())).unwrap_or(&0);
                    let decided = w;
                    let win_rate = if decided > 0 { 0.5 } else { 0.0 };
                    // For mirror rows report wins/losses as recorded in each side; keep wins.
                    row.insert(
                        b.clone(),
                        json!({"wins": w, "losses": 0, "decided": decided, "win_rate": win_rate}),
                    );
                    rows.push(json!({"archetype": a, "opponent": b, "wins": w, "losses": 0, "decided": decided, "win_rate": win_rate}));
                    continue;
                }
                let decided = w + l;
                let win_rate = if decided > 0 {
                    ((w as f64 / decided as f64) * 10_000.0).round() / 10_000.0
                } else {
                    0.0
                };
                row.insert(
                    b.clone(),
                    json!({"wins": w, "losses": l, "decided": decided, "win_rate": win_rate}),
                );
                rows.push(json!({"archetype": a, "opponent": b, "wins": w, "losses": l, "decided": decided, "win_rate": win_rate}));
            }
            matrix.insert(a.clone(), Value::Object(row));
        }
        Ok(json!({
            "season": season,
            "archetypes": id_list,
            "matrix": Value::Object(matrix),
            "rows": rows,
        }))
    }

    // ---------------------------------------------------------------- people

    fn trophies_for_person(
        &self,
        person: &str,
        season: Option<i64>,
    ) -> Result<Vec<Value>> {
        let entries = self.trophy_entries(season, None)?;
        Ok(entries
            .into_iter()
            .filter(|e| {
                e["person"]
                    .as_str()
                    .map(|p| p.eq_ignore_ascii_case(person))
                    .unwrap_or(false)
            })
            .collect())
    }

    pub fn people(&self) -> Result<Value> {
        let mut stmt = self
            .conn
            .prepare("SELECT name, discord_id, mtgo_username FROM people ORDER BY name COLLATE NOCASE")?;
        let rows = stmt.query_map([], |row| {
            Ok(json!({
                "name": row.get::<_, String>(0)?,
                "discord_id": row.get::<_, Option<String>>(1)?,
                "mtgo_username": row.get::<_, Option<String>>(2)?,
            }))
        })?;
        let mut list = Vec::new();
        for r in rows {
            let mut p = r?;
            let name = p["name"].as_str().unwrap_or("").to_string();
            let deck_count: i64 = self.conn.query_row(
                "SELECT COUNT(*) FROM decks WHERE person = ?1 AND status != 'retired'",
                [&name],
                |r| r.get(0),
            )?;
            let trophies = self.trophies_for_person(&name, None)?.len() as i64;
            p["decks"] = json!(deck_count);
            p["trophies"] = json!(trophies);
            list.push(p);
        }
        Ok(json!({"count": list.len(), "people": list}))
    }

    pub fn person_achievements(&self, person: &str, season: Option<i64>) -> Result<Vec<Value>> {
        let mut stmt = self.conn.prepare(
            "SELECT d.archetype_id, c.type, c.season_id, d.id FROM decks d LEFT JOIN competitions c ON c.id = d.competition_id WHERE d.person = ?1 COLLATE NOCASE AND d.status != 'retired'",
        )?;
        let rows = stmt.query_map([person], |row| {
            Ok((
                row.get::<_, Option<String>>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<i64>>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })?;
        let mut league_entries = 0i64;
        let mut tournament_entries = 0i64;
        let mut red = 0i64;
        let mut blue = 0i64;
        let mut black = 0i64;
        let mut five_win = 0i64;
        for r in rows {
            let (arch, ctype, s_id, deck_id) = r?;
            if let Some(s) = season {
                if s_id != Some(s) {
                    continue;
                }
            }
            match ctype.as_deref() {
                Some("league") => {
                    league_entries += 1;
                    let rec = self.deck_league_record(deck_id)?;
                    if rec["trophy"].as_bool() == Some(true) {
                        five_win += 1;
                    }
                }
                Some("tournament") => tournament_entries += 1,
                _ => {}
            }
            match arch.as_deref() {
                Some("red-burn") => red += 1,
                Some("blue-control") => blue += 1,
                Some("mono-black-control") => black += 1,
                _ => {}
            }
        }
        let trophies = self.trophies_for_person(person, season)?.len() as i64;
        let matches = self.matches_for_person_matches(person, season)?;
        let veteran = matches.len() as i64;
        let mut defs_stmt = self
            .conn
            .prepare("SELECT key, name, description FROM achievement_defs ORDER BY rowid")?;
        let defs = defs_stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        for d in defs {
            let (key, name, description) = d?;
            let (value, threshold) = match key.as_str() {
                "league_entries" => (league_entries, 1),
                "tournament_entries" => (tournament_entries, 1),
                "trophy_winner" => (trophies, 1),
                "five_win_league" => (five_win, 1),
                "red_mage" => (red, 1),
                "blue_mage" => (blue, 1),
                "black_mage" => (black, 1),
                "veteran" => (veteran, 3),
                _ => (0, 1),
            };
            out.push(json!({
                "key": key,
                "name": name,
                "description": description,
                "value": value,
                "threshold": threshold,
                "unlocked": value >= threshold,
            }));
        }
        Ok(out)
    }

    fn matches_for_person_matches(&self, person: &str, season: Option<i64>) -> Result<Vec<Value>> {
        let matches = self.load_matches_raw(season, None)?;
        Ok(matches
            .into_iter()
            .filter(|m| {
                m["left_person"]
                    .as_str()
                    .map(|p| p.eq_ignore_ascii_case(person))
                    .unwrap_or(false)
                    || m["right_person"]
                        .as_str()
                        .map(|p| p.eq_ignore_ascii_case(person))
                        .unwrap_or(false)
            })
            .collect())
    }

    pub fn person_detail(&self, name: &str) -> Result<Value> {
        let person: Option<Value> = self
            .conn
            .query_row(
                "SELECT name, discord_id, mtgo_username FROM people WHERE name = ?1 COLLATE NOCASE",
                [name],
                |row| {
                    Ok(json!({
                        "name": row.get::<_, String>(0)?,
                        "discord_id": row.get::<_, Option<String>>(1)?,
                        "mtgo_username": row.get::<_, Option<String>>(2)?,
                    }))
                },
            )
            .optional()?;
        let Some(person) = person else {
            bail!("person_not_found: {name}");
        };
        let canonical = person["name"].as_str().unwrap_or(name).to_string();
        let mut stmt = self.conn.prepare(
            "SELECT id, name, archetype_id, competition_id, votes, status, cards_json FROM decks WHERE person = ?1 COLLATE NOCASE ORDER BY id",
        )?;
        let rows = stmt.query_map([&canonical], |row| {
            let id: i64 = row.get(0)?;
            Ok(json!({
                "id": id,
                "name": row.get::<_, String>(1)?,
                "archetype_id": row.get::<_, Option<String>>(2)?,
                "competition_id": row.get::<_, Option<i64>>(3)?,
                "votes": row.get::<_, i64>(4)?,
                "status": row.get::<_, String>(5)?,
                "cards": json_vec(&row.get::<_, String>(6)?),
            }))
        })?;
        let mut decks = Vec::new();
        for r in rows {
            let mut d = r?;
            if d["status"].as_str() != Some("retired") {
                let rec = self.deck_league_record(d["id"].as_i64().unwrap_or(0))?;
                d["wins"] = rec["wins"].clone();
                d["losses"] = rec["losses"].clone();
                d["points"] = rec["points"].clone();
                d["trophy"] = rec["trophy"].clone();
                d["record"] = rec["record"].clone();
            }
            decks.push(d);
        }
        let matches = self.matches_for_person_matches(&canonical, None)?;
        let trophies = self.trophies_for_person(&canonical, None)?;
        let achievements = self.person_achievements(&canonical, None)?;
        let mut wins = 0i64;
        let mut losses = 0i64;
        let mut draws = 0i64;
        for m in &matches {
            let is_left = m["left_person"]
                .as_str()
                .map(|p| p.eq_ignore_ascii_case(&canonical))
                .unwrap_or(false);
            let (mine, theirs) = if is_left {
                (
                    m["left_games"].as_i64().unwrap_or(0),
                    m["right_games"].as_i64().unwrap_or(0),
                )
            } else {
                (
                    m["right_games"].as_i64().unwrap_or(0),
                    m["left_games"].as_i64().unwrap_or(0),
                )
            };
            if mine > theirs {
                wins += 1;
            } else if mine < theirs {
                losses += 1;
            } else {
                draws += 1;
            }
        }
        Ok(json!({
            "person": person,
            "decks": decks,
            "matches": matches,
            "trophies": trophies,
            "achievements": achievements,
            "record": {
                "matches": matches.len(),
                "wins": wins,
                "losses": losses,
                "draws": draws,
                "points": wins * 3 + draws,
            },
        }))
    }

    pub fn achievements(&self, season: Option<i64>) -> Result<Value> {
        let people = self.people()?["people"].as_array().cloned().unwrap_or_default();
        let mut defs_stmt = self
            .conn
            .prepare("SELECT key, name, description FROM achievement_defs ORDER BY rowid")?;
        let defs: Vec<(String, String, String)> = defs_stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut counts: BTreeMap<String, i64> = BTreeMap::new();
        let mut unlocked_by_person: Vec<Value> = Vec::new();
        for p in &people {
            let name = p["name"].as_str().unwrap_or("").to_string();
            let list = self.person_achievements(&name, season)?;
            let mut keys = Vec::new();
            for a in &list {
                if a["unlocked"].as_bool() == Some(true) {
                    let key = a["key"].as_str().unwrap_or("").to_string();
                    *counts.entry(key.clone()).or_default() += 1;
                    keys.push(key);
                }
            }
            unlocked_by_person.push(json!({"person": name, "achievements": keys}));
        }
        let defs_json: Vec<Value> = defs
            .into_iter()
            .map(|(key, name, description)| {
                let count = counts.get(&key).copied().unwrap_or(0);
                json!({
                    "key": key,
                    "name": name,
                    "description": description,
                    "unlocked_by": count,
                    "total_people": people.len(),
                })
            })
            .collect();
        Ok(json!({
            "season": season,
            "definitions": defs_json,
            "people": unlocked_by_person,
        }))
    }

    // ---------------------------------------------------------------- decks

    fn deck_row(&self, id: i64) -> Result<Value> {
        let deck: Option<Value> = self
            .conn
            .query_row(
                "SELECT d.id, d.person, d.name, d.archetype_id, d.competition_id, c.name, d.format, d.cards_json, d.sideboard_json, d.votes, d.status, d.created_at
                 FROM decks d LEFT JOIN competitions c ON c.id = d.competition_id WHERE d.id = ?1",
                [id],
                |row| {
                    Ok(json!({
                        "id": row.get::<_, i64>(0)?,
                        "person": row.get::<_, String>(1)?,
                        "name": row.get::<_, String>(2)?,
                        "archetype_id": row.get::<_, Option<String>>(3)?,
                        "competition_id": row.get::<_, Option<i64>>(4)?,
                        "competition": row.get::<_, Option<String>>(5)?,
                        "format": row.get::<_, String>(6)?,
                        "cards": json_vec(&row.get::<_, String>(7)?),
                        "sideboard": json_vec(&row.get::<_, String>(8)?),
                        "votes": row.get::<_, i64>(9)?,
                        "status": row.get::<_, String>(10)?,
                        "created_at": row.get::<_, String>(11)?,
                    }))
                },
            )
            .optional()?;
        deck.ok_or_else(|| anyhow!("deck_not_found: {id}"))
    }

    pub fn list_decks(&self) -> Result<Value> {
        let mut stmt = self.conn.prepare(
            "SELECT d.id, d.person, d.name, d.archetype_id, d.competition_id, d.votes, d.status, d.cards_json,
                    (SELECT COUNT(*) FROM comments cm WHERE cm.deck_id = d.id AND cm.deleted = 0)
             FROM decks d ORDER BY d.id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(json!({
                "id": row.get::<_, i64>(0)?,
                "person": row.get::<_, String>(1)?,
                "name": row.get::<_, String>(2)?,
                "archetype_id": row.get::<_, Option<String>>(3)?,
                "competition_id": row.get::<_, Option<i64>>(4)?,
                "votes": row.get::<_, i64>(5)?,
                "status": row.get::<_, String>(6)?,
                "cards": json_vec(&row.get::<_, String>(7)?),
                "comment_count": row.get::<_, i64>(8)?,
            }))
        })?;
        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(json!({"count": list.len(), "decks": list}))
    }

    pub fn deck_detail(&self, id: i64) -> Result<Value> {
        let mut deck = self.deck_row(id)?;
        let comments = self.comments(id)?;
        let rec = self.deck_league_record(id)?;
        deck["league"] = rec;
        deck["comments"] = json!(comments);
        Ok(deck)
    }

    pub fn submit_deck(
        &mut self,
        person: &str,
        name: &str,
        cards: &[String],
        competition_id: Option<i64>,
        format: Option<&str>,
    ) -> Result<Value> {
        let person = person.trim();
        let name = name.trim();
        if person.is_empty() {
            bail!("bad_request: person is required");
        }
        if name.is_empty() {
            bail!("bad_request: deck name is required");
        }
        let cards: Vec<String> = cards
            .iter()
            .map(|c| c.trim().to_string())
            .filter(|c| !c.is_empty())
            .collect();
        if cards.is_empty() {
            bail!("bad_request: at least one card is required");
        }
        if let Some(cid) = competition_id {
            let exists: Option<i64> = self
                .conn
                .query_row("SELECT id FROM competitions WHERE id = ?1", [cid], |r| r.get(0))
                .optional()?;
            if exists.is_none() {
                bail!("competition_not_found: {cid}");
            }
        }
        let arch = self.classify_cards(&cards)?;
        self.conn.execute(
            "INSERT INTO people(name, discord_id, mtgo_username) VALUES (?1, NULL, ?1) ON CONFLICT(name) DO NOTHING",
            [person],
        )?;
        self.conn.execute(
            "INSERT INTO decks(person, name, archetype_id, competition_id, format, cards_json, sideboard_json, votes, status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, '[]', 0, 'active')",
            params![
                person,
                name,
                arch,
                competition_id,
                format.unwrap_or("Penny Dreadful"),
                json!(cards).to_string(),
            ],
        )?;
        let id = self.conn.last_insert_rowid();
        self.deck_detail(id)
    }

    pub fn vote_deck(&mut self, id: i64, person: &str) -> Result<Value> {
        let person = person.trim();
        if person.is_empty() {
            bail!("bad_request: person is required");
        }
        let deck = self.deck_row(id)?;
        if deck["status"].as_str() == Some("retired") {
            bail!("bad_request: deck is retired");
        }
        self.conn
            .execute("UPDATE decks SET votes = votes + 1 WHERE id = ?1", [id])?;
        let votes: i64 = self.conn.query_row(
            "SELECT votes FROM decks WHERE id = ?1",
            [id],
            |r| r.get(0),
        )?;
        Ok(json!({"deck_id": id, "person": person, "votes": votes}))
    }

    pub fn add_comment(&mut self, id: i64, person: &str, body: &str) -> Result<Value> {
        let person = person.trim();
        let body = body.trim();
        if person.is_empty() {
            bail!("bad_request: person is required");
        }
        if body.is_empty() {
            bail!("bad_request: comment body is required");
        }
        let _ = self.deck_row(id)?;
        self.conn.execute(
            "INSERT INTO comments(deck_id, person, body) VALUES (?1, ?2, ?3)",
            params![id, person, body],
        )?;
        let cid = self.conn.last_insert_rowid();
        Ok(json!({
            "id": cid,
            "deck_id": id,
            "person": person,
            "body": body,
            "deleted": false,
        }))
    }

    pub fn comments(&self, deck_id: i64) -> Result<Vec<Value>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, deck_id, person, body, created_at FROM comments WHERE deck_id = ?1 AND deleted = 0 ORDER BY id",
        )?;
        let rows = stmt.query_map([deck_id], |row| {
            Ok(json!({
                "id": row.get::<_, i64>(0)?,
                "deck_id": row.get::<_, i64>(1)?,
                "person": row.get::<_, String>(2)?,
                "body": row.get::<_, String>(3)?,
                "created_at": row.get::<_, String>(4)?,
                "deleted": false,
            }))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn delete_comment(&mut self, id: i64) -> Result<Value> {
        let exists: Option<i64> = self
            .conn
            .query_row("SELECT id FROM comments WHERE id = ?1", [id], |r| r.get(0))
            .optional()?;
        if exists.is_none() {
            bail!("comment_not_found: {id}");
        }
        self.conn
            .execute("UPDATE comments SET deleted = 1 WHERE id = ?1", [id])?;
        Ok(json!({"id": id, "deleted": true}))
    }

    // ------------------------------------------------------------------ logs

    pub fn log_matches(&self) -> Result<Value> {
        let mut stmt = self.conn.prepare(
            "SELECT id, format, comment, players_json, games_json, winner, score, tournament, source_sha256, source, imported_at FROM log_matches ORDER BY id",
        )?;
        let rows = stmt.query_map([], |row| {
            let players: Vec<String> = json_vec(&row.get::<_, String>(3)?);
            let games: Value = serde_json::from_str(&row.get::<_, String>(4)?).unwrap_or(json!([]));
            Ok(json!({
                "id": row.get::<_, i64>(0)?,
                "format": row.get::<_, String>(1)?,
                "comment": row.get::<_, String>(2)?,
                "players": players,
                "games": games,
                "game_count": games.as_array().map(|a| a.len()).unwrap_or(0),
                "winner": row.get::<_, Option<String>>(5)?,
                "score": row.get::<_, Option<String>>(6)?,
                "tournament": row.get::<_, Option<String>>(7)?,
                "source_sha256": row.get::<_, String>(8)?,
                "source": row.get::<_, String>(9)?,
                "imported_at": row.get::<_, String>(10)?,
            }))
        })?;
        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(json!({"count": list.len(), "matches": list}))
    }

    pub fn log_match_detail(&self, id: i64) -> Result<Value> {
        let list = self.log_matches()?;
        let Some(m) = list["matches"]
            .as_array()
            .and_then(|a| a.iter().find(|x| x["id"].as_i64() == Some(id)))
            .cloned()
        else {
            bail!("log_match_not_found: {id}");
        };
        Ok(m)
    }

    fn aggregate_logs(&self) -> Result<Value> {
        let list = self.log_matches()?;
        let mut players: BTreeSet<String> = BTreeSet::new();
        let mut game_wins: BTreeMap<String, i64> = BTreeMap::new();
        let mut cards_cast: BTreeMap<String, i64> = BTreeMap::new();
        let mut lands_played: BTreeMap<String, i64> = BTreeMap::new();
        let mut mulligans: BTreeMap<String, i64> = BTreeMap::new();
        let mut total_games = 0i64;
        for m in list["matches"].as_array().cloned().unwrap_or_default() {
            for p in m["players"].as_array().cloned().unwrap_or_default() {
                if let Some(name) = p.as_str() {
                    players.insert(name.to_string());
                }
            }
            for g in m["games"].as_array().cloned().unwrap_or_default() {
                total_games += 1;
                if let Some(w) = g["winner"].as_str() {
                    *game_wins.entry(w.to_string()).or_default() += 1;
                }
                if let Some(cs) = g["cast"].as_array() {
                    for c in cs {
                        if let Some(spell) = c["spell"].as_str() {
                            *cards_cast.entry(spell.to_string()).or_default() += 1;
                        }
                    }
                }
                if let Some(ps) = g["played"].as_array() {
                    for p in ps {
                        if let Some(card) = p["card"].as_str() {
                            *lands_played.entry(card.to_string()).or_default() += 1;
                        }
                    }
                }
                if let Some(ms) = g["mulligans"].as_object() {
                    for (p, n) in ms {
                        *mulligans.entry(p.clone()).or_default() += n.as_i64().unwrap_or(0);
                    }
                }
            }
        }
        Ok(json!({
            "matches": list["count"],
            "games": total_games,
            "players": players.into_iter().collect::<Vec<_>>(),
            "game_wins": game_wins,
            "cards_cast": cards_cast,
            "lands_played": lands_played,
            "mulligans": mulligans,
        }))
    }

    pub fn log_stats(&self) -> Result<Value> {
        self.aggregate_logs()
    }

    pub fn log_player(&self, name: &str) -> Result<Value> {
        let list = self.log_matches()?;
        let mut matches = Vec::new();
        let mut game_wins = 0i64;
        let mut games = 0i64;
        let mut cards_cast: BTreeMap<String, i64> = BTreeMap::new();
        let mut lands_played: BTreeMap<String, i64> = BTreeMap::new();
        let mut mulligans = 0i64;
        let mut keeps = 0i64;
        for m in list["matches"].as_array().cloned().unwrap_or_default() {
            let involved = m["players"]
                .as_array()
                .map(|a| a.iter().any(|p| p.as_str() == Some(name)))
                .unwrap_or(false);
            if !involved {
                continue;
            }
            matches.push(m["id"].clone());
            for g in m["games"].as_array().cloned().unwrap_or_default() {
                games += 1;
                if g["winner"].as_str() == Some(name) {
                    game_wins += 1;
                }
                if let Some(cs) = g["cast"].as_array() {
                    for c in cs {
                        if c["player"].as_str() == Some(name) {
                            if let Some(spell) = c["spell"].as_str() {
                                *cards_cast.entry(spell.to_string()).or_default() += 1;
                            }
                        }
                    }
                }
                if let Some(ps) = g["played"].as_array() {
                    for p in ps {
                        if p["player"].as_str() == Some(name) {
                            if let Some(card) = p["card"].as_str() {
                                *lands_played.entry(card.to_string()).or_default() += 1;
                            }
                        }
                    }
                }
                if let Some(v) = g["mulligans"].get(name).and_then(|v| v.as_i64()) {
                    mulligans += v;
                }
                if let Some(v) = g["keeps"].get(name).and_then(|v| v.as_i64()) {
                    keeps += v;
                }
            }
        }
        Ok(json!({
            "player": name,
            "matches": matches,
            "games": games,
            "game_wins": game_wins,
            "cards_cast": cards_cast,
            "lands_played": lands_played,
            "mulligans": mulligans,
            "keeps": keeps,
        }))
    }

    pub fn import_log_text(&mut self, text: &str, source: &str) -> Result<Value> {
        let parsed = parse_mtgo_log(text);
        let sha = sha256_hex(text.as_bytes());
        let bytes = text.len();
        let matches = parsed["matches"].as_array().cloned().unwrap_or_default();
        if matches.is_empty() {
            bail!("bad_request: no MTGO match headers found in log");
        }
        let mut inserted_ids: Vec<i64> = Vec::new();
        let mut duplicate = true;
        for (idx, m) in matches.iter().enumerate() {
            let match_sha = if matches.len() == 1 {
                sha.clone()
            } else {
                sha256_hex(format!("{sha}#{idx}").as_bytes())
            };
            let existing: Option<i64> = self
                .conn
                .query_row(
                    "SELECT id FROM log_matches WHERE source_sha256 = ?1",
                    [&match_sha],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(id) = existing {
                inserted_ids.push(id);
                continue;
            }
            duplicate = false;
            self.conn.execute(
                "INSERT INTO log_matches(format, comment, players_json, games_json, winner, score, tournament, source_sha256, source)
                 VALUES ('MTGO', '', ?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    m["players"].to_string(),
                    m["games"].to_string(),
                    m["winner"].as_str(),
                    m["score"].as_str(),
                    m["tournament"].as_str(),
                    match_sha,
                    source,
                ],
            )?;
            inserted_ids.push(self.conn.last_insert_rowid());
        }
        if !duplicate {
            record_provenance(&self.data_dir, &format!("import:log:{source}"), &sha, bytes)?;
            self.conn.execute(
                "INSERT INTO imports(kind, source, sha256, bytes) VALUES ('mtgo-log', ?1, ?2, ?3)",
                params![source, sha, bytes as i64],
            )?;
        }
        Ok(json!({
            "source": source,
            "sha256": sha,
            "bytes": bytes,
            "duplicate": duplicate,
            "inserted": if duplicate { 0 } else { inserted_ids.len() },
            "match_ids": inserted_ids,
            "stats": parsed["stats"],
        }))
    }

    // ----------------------------------------------------------------- bot

    fn glossary_term(&self, term: &str) -> Option<Value> {
        let doc: Value = serde_json::from_slice(FIXTURE_GLOSSARY).ok()?;
        doc["terms"]
            .as_array()?
            .iter()
            .find(|t| {
                t["term"]
                    .as_str()
                    .map(|v| v.eq_ignore_ascii_case(term))
                    .unwrap_or(false)
            })
            .cloned()
    }

    pub fn bot_command(&mut self, verb: &str, args: &[String]) -> Result<Value> {
        let verb = verb.trim().to_lowercase();
        if !BOT_VERBS.contains(&verb.as_str()) {
            bail!("unknown_verb: {verb}");
        }
        let argtext = args.join(" ");
        let (response, data): (String, Value) = match verb.as_str() {
            "help" => (
                format!("Penny Dreadful bot verbs: {}", BOT_VERBS.join(", ")),
                json!({"verbs": BOT_VERBS}),
            ),
            "version" => (
                format!("port-p09-penny-dreadful {VERSION} (clean-room Penny Dreadful Tools single-binary port)"),
                json!({"version": VERSION, "port": PORT_ID}),
            ),
            "legal" => {
                if argtext.trim().is_empty() {
                    ("Usage: legal <card name>".to_string(), json!({"usage": "legal <card>"}))
                } else {
                    let season = self.current_season()?;
                    match self.card_status(&season.code, &argtext) {
                        Ok(doc) => {
                            let legal = doc["legal"].as_bool().unwrap_or(false);
                            let code = doc["code"].as_str().unwrap_or("");
                            let because = doc["because"].as_str().unwrap_or("");
                            let text = if legal {
                                format!("{} is legal in Penny Dreadful {code} ({}).", doc["card"].as_str().unwrap_or(&argtext), because)
                            } else {
                                format!("{} is not legal in Penny Dreadful {code} ({}).", doc["card"].as_str().unwrap_or(&argtext), because)
                            };
                            (text, doc)
                        }
                        Err(_) => (
                            format!("No card named '{}' in the embedded catalogue.", argtext.trim()),
                            json!({"card": argtext.trim(), "known": false}),
                        ),
                    }
                }
            }
            "rotation" => {
                let doc = self.rotation(None)?;
                let current = &doc["current"];
                let text = match doc["next"]["starts"].as_str() {
                    Some(next) => format!(
                        "Penny Dreadful {} ({}) is current; next rotation {next} ({} days). {} legal cards, hash {}.",
                        current["code"].as_str().unwrap_or(""),
                        current["name"].as_str().unwrap_or(""),
                        doc["days_until_next"].as_i64().unwrap_or(0),
                        doc["legal_count"].as_i64().unwrap_or(0),
                        doc["hash"].as_str().unwrap_or("")
                    ),
                    None => format!(
                        "Penny Dreadful {} ({}) is current; no future rotation in fixture. {} legal cards.",
                        current["code"].as_str().unwrap_or(""),
                        current["name"].as_str().unwrap_or(""),
                        doc["legal_count"].as_i64().unwrap_or(0)
                    ),
                };
                (text, doc)
            }
            "history" => {
                if argtext.trim().is_empty() {
                    ("Usage: history <card>".to_string(), json!({"usage": "history <card>"}))
                } else {
                    match self.card_history(&argtext) {
                        Ok(doc) => {
                            let parts: Vec<String> = doc["seasons"]
                                .as_array()
                                .cloned()
                                .unwrap_or_default()
                                .iter()
                                .map(|s| {
                                    format!(
                                        "{}{}",
                                        s["code"].as_str().unwrap_or(""),
                                        if s["legal"].as_bool().unwrap_or(false) { "+" } else { "-" }
                                    )
                                })
                                .collect();
                            (
                                format!(
                                    "{} legality history: {} ({} changes)",
                                    doc["card"].as_str().unwrap_or(&argtext),
                                    parts.join(", "),
                                    doc["changes"].as_i64().unwrap_or(0)
                                ),
                                doc,
                            )
                        }
                        Err(_) => (
                            format!("No card named '{}' in the embedded catalogue.", argtext.trim()),
                            json!({"card": argtext.trim(), "known": false}),
                        ),
                    }
                }
            }
            "whois" => {
                if argtext.trim().is_empty() {
                    ("Usage: whois <person>".to_string(), json!({"usage": "whois <person>"}))
                } else {
                    match self.person_detail(&argtext) {
                        Ok(doc) => {
                            let rec = &doc["record"];
                            let unlocked = doc["achievements"]
                                .as_array()
                                .cloned()
                                .unwrap_or_default()
                                .iter()
                                .filter(|a| a["unlocked"].as_bool() == Some(true))
                                .count();
                            (
                                format!(
                                    "{}: {}-{} ({}) in {} matches, {} trophies, {} achievements unlocked, {} decks.",
                                    doc["person"]["name"].as_str().unwrap_or(&argtext),
                                    rec["wins"].as_i64().unwrap_or(0),
                                    rec["losses"].as_i64().unwrap_or(0),
                                    rec["points"].as_i64().unwrap_or(0),
                                    rec["matches"].as_i64().unwrap_or(0),
                                    doc["trophies"].as_array().map(|a| a.len()).unwrap_or(0),
                                    unlocked,
                                    doc["decks"].as_array().map(|a| a.len()).unwrap_or(0)
                                ),
                                doc,
                            )
                        }
                        Err(_) => (
                            format!("No player named '{}'.", argtext.trim()),
                            json!({"person": argtext.trim(), "known": false}),
                        ),
                    }
                }
            }
            "status" => {
                let seasons = self.seasons()?.len();
                let decks = self.list_decks()?["count"].as_i64().unwrap_or(0);
                let matches = self.load_matches_raw(None, None)?.len();
                let logs = self.log_matches()?["count"].as_i64().unwrap_or(0);
                let text = format!("PDT port status: {seasons} seasons, {decks} decks, {matches} matches, {logs} imported MTGO log matches.");
                (text, json!({"seasons": seasons, "decks": decks, "matches": matches, "log_matches": logs}))
            }
            "explain" => {
                if argtext.trim().is_empty() {
                    ("Usage: explain <term> (rotation, trophy, league, archetype, matchup, penny dreadful)".to_string(), json!({"usage": "explain <term>"}))
                } else if let Some(t) = self.glossary_term(argtext.trim()) {
                    (format!("{}: {}", t["term"].as_str().unwrap_or(""), t["definition"].as_str().unwrap_or("")), t)
                } else {
                    (format!("No glossary entry for '{}'.", argtext.trim()), json!({"term": argtext.trim(), "known": false}))
                }
            }
            "randomcard" => {
                let cards = self.cards()?;
                if cards.is_empty() {
                    ("No cards in the embedded catalogue.".to_string(), json!(null))
                } else {
                    let seed: usize = args
                        .first()
                        .and_then(|a| a.parse::<usize>().ok())
                        .unwrap_or_else(|| {
                            SystemTime::now()
                                .duration_since(UNIX_EPOCH)
                                .map(|d| d.subsec_nanos() as usize)
                                .unwrap_or(0)
                        });
                    let card = &cards[seed % cards.len()];
                    (format!("{}", card.name), json!({"card": card.name, "oracle_id": card.oracle_id}))
                }
            }
            "randomdeck" => {
                let decks = self.list_decks()?;
                let list = decks["decks"].as_array().cloned().unwrap_or_default();
                if list.is_empty() {
                    ("No decks recorded.".to_string(), json!(null))
                } else {
                    let seed: usize = args
                        .first()
                        .and_then(|a| a.parse::<usize>().ok())
                        .unwrap_or_else(|| {
                            SystemTime::now()
                                .duration_since(UNIX_EPOCH)
                                .map(|d| d.subsec_nanos() as usize)
                                .unwrap_or(0)
                        });
                    let d = &list[seed % list.len()];
                    (
                        format!(
                            "#{} {} by {} ({} votes)",
                            d["id"].as_i64().unwrap_or(0),
                            d["name"].as_str().unwrap_or(""),
                            d["person"].as_str().unwrap_or(""),
                            d["votes"].as_i64().unwrap_or(0)
                        ),
                        d.clone(),
                    )
                }
            }
            "odds" => {
                let nums: Vec<i64> = args.iter().filter_map(|a| a.parse::<i64>().ok()).collect();
                if nums.len() >= 2 && (nums[0] + nums[1]) > 0 {
                    let pct = (nums[0] as f64 / (nums[0] + nums[1]) as f64) * 100.0;
                    (
                        format!("Win rate over {}-{}: {:.1}%.", nums[0], nums[1], pct),
                        json!({"wins": nums[0], "losses": nums[1], "win_rate": (pct / 100.0 * 10_000.0).round() / 10_000.0}),
                    )
                } else {
                    ("Usage: odds <wins> <losses>".to_string(), json!({"usage": "odds <wins> <losses>"}))
                }
            }
            "quality" => {
                let season = self.current_season()?;
                let legal = self.derive_legal(&season)?;
                (
                    format!(
                        "{} ({}): {} legal cards, {} bans, hash {}.",
                        season.name,
                        season.code,
                        legal["count"].as_i64().unwrap_or(0),
                        season.bans.len(),
                        legal["hash"].as_str().unwrap_or("")
                    ),
                    json!({"season": season.to_json(), "legal_count": legal["count"], "hash": legal["hash"]}),
                )
            }
            "pd500" => {
                let lb = self.leaderboard(None, None)?;
                let rows = lb["rows"].as_array().cloned().unwrap_or_default();
                let top: Vec<String> = rows
                    .iter()
                    .take(5)
                    .map(|r| {
                        format!(
                            "{} ({} pts, {} trophies)",
                            r["person"].as_str().unwrap_or(""),
                            r["points"].as_i64().unwrap_or(0),
                            r["trophies"].as_i64().unwrap_or(0)
                        )
                    })
                    .collect();
                (format!("PD500 leaderboard top 5: {}.", top.join("; ")), json!({"rows": rows.into_iter().take(5).collect::<Vec<_>>() }))
            }
            "swiss" => {
                let names: Vec<String> = args
                    .iter()
                    .flat_map(|a| a.split(',').map(|s| s.trim().to_string()))
                    .filter(|s| !s.is_empty())
                    .collect();
                if names.len() < 2 {
                    ("Usage: swiss <player1> <player2> [player3 ...]".to_string(), json!({"usage": "swiss <players>"}))
                } else {
                    let mut pairings = Vec::new();
                    let mut lines = Vec::new();
                    let mut i = 0;
                    let mut board = 1;
                    while i + 1 < names.len() {
                        pairings.push(json!({"board": board, "left": names[i], "right": names[i + 1]}));
                        lines.push(format!("Board {board}: {} vs {}", names[i], names[i + 1]));
                        i += 2;
                        board += 1;
                    }
                    if i < names.len() {
                        pairings.push(json!({"board": board, "left": names[i], "right": "BYE"}));
                        lines.push(format!("Board {board}: {} BYE", names[i]));
                    }
                    (format!("Swiss round 1 pairings: {}.", lines.join("; ")), json!({"pairings": pairings}))
                }
            }
            "tournament" => {
                let comps = self.competitions()?;
                let list = comps["competitions"].as_array().cloned().unwrap_or_default();
                if let Some(id_str) = args.first() {
                    if let Ok(id) = id_str.parse::<i64>() {
                        match self.competition_detail(id) {
                            Ok(doc) => {
                                let name = doc["competition"]["name"].as_str().unwrap_or("").to_string();
                                let n = doc["entries"].as_array().map(|a| a.len()).unwrap_or(0);
                                (
                                    format!("{name}: {n} entries, {} matches.", doc["matches"].as_array().map(|a| a.len()).unwrap_or(0)),
                                    doc,
                                )
                            }
                            Err(_) => (format!("No competition with id {id}."), json!({"competition_id": id, "known": false})),
                        }
                    } else {
                        let found = list.iter().find(|c| {
                            c["name"].as_str().map(|n| n.eq_ignore_ascii_case(id_str)).unwrap_or(false)
                        });
                        match found {
                            Some(c) => (format!("{} ({}, season {}).", c["name"].as_str().unwrap_or(""), c["type"].as_str().unwrap_or(""), c["season_id"].as_i64().unwrap_or(0)), c.clone()),
                            None => (format!("No competition named '{id_str}'."), json!({"name": id_str, "known": false})),
                        }
                    }
                } else {
                    let names: Vec<String> = list.iter().map(|c| format!("{} [{}]", c["name"].as_str().unwrap_or(""), c["id"].as_i64().unwrap_or(0))).collect();
                    (format!("Competitions: {}.", names.join("; ")), comps)
                }
            }
            "hype" => {
                let doc = self.rotation(None)?;
                (
                    format!(
                        "{} rotation checks are represented by the fixture; current season {} with {} legal cards, next rotation {}.",
                        doc["current"]["name"].as_str().unwrap_or(""),
                        doc["current"]["code"].as_str().unwrap_or(""),
                        doc["legal_count"].as_i64().unwrap_or(0),
                        doc["next_rotation"].as_str().unwrap_or("none")
                    ),
                    doc,
                )
            }
            "time" => {
                let now: String = self.conn.query_row("SELECT datetime('now')", [], |r| r.get(0))?;
                (format!("Current database time: {now}."), json!({"time": now}))
            }
            other => (
                format!(
                    "Verb '{other}' is recognized in the upstream command inventory, but this fixture-only port has no snapshot for it; no data invented."
                ),
                json!({"verb": other, "available": false, "reason": "no fixture snapshot supplied"}),
            ),
        };
        self.conn.execute(
            "INSERT INTO bot_log(verb, args_json, response) VALUES (?1, ?2, ?3)",
            params![verb, json!(args).to_string(), response],
        )?;
        Ok(json!({"verb": verb, "args": args, "response": response, "data": data}))
    }

    pub fn bot_verbs(&self) -> Value {
        json!({"count": BOT_VERBS.len(), "verbs": BOT_VERBS})
    }

    // --------------------------------------------------------------- search

    pub fn search(&self, q: &str) -> Result<Value> {
        let query = q.trim();
        if query.is_empty() {
            bail!("bad_query: q is required");
        }
        let needle = query.to_lowercase();
        let mut cards = Vec::new();
        for c in self.cards()? {
            if c.name.to_lowercase().contains(&needle) {
                cards.push(json!({"name": c.name, "oracle_id": c.oracle_id, "sets": c.sets}));
            }
        }
        let mut decks = Vec::new();
        for d in self.list_decks()?["decks"].as_array().cloned().unwrap_or_default() {
            let hay = format!(
                "{} {} {}",
                d["name"].as_str().unwrap_or(""),
                d["person"].as_str().unwrap_or(""),
                d["archetype_id"].as_str().unwrap_or("")
            )
            .to_lowercase();
            if hay.contains(&needle) {
                decks.push(d);
            }
        }
        let mut people = Vec::new();
        for p in self.people()?["people"].as_array().cloned().unwrap_or_default() {
            if p["name"].as_str().unwrap_or("").to_lowercase().contains(&needle) {
                people.push(p);
            }
        }
        let mut archetypes = Vec::new();
        for a in self.archetypes()?["archetypes"].as_array().cloned().unwrap_or_default() {
            let hay = format!(
                "{} {} {} {}",
                a["id"].as_str().unwrap_or(""),
                a["name"].as_str().unwrap_or(""),
                a["description"].as_str().unwrap_or(""),
                a["key_cards"].to_string()
            )
            .to_lowercase();
            if hay.contains(&needle) {
                archetypes.push(a);
            }
        }
        let mut seasons = Vec::new();
        for s in self.seasons()? {
            if s.code.to_lowercase().contains(&needle)
                || s.name.to_lowercase().contains(&needle)
                || s.legal_sets.iter().any(|set| set.to_lowercase().contains(&needle))
            {
                seasons.push(json!({"id": s.id, "code": s.code, "name": s.name}));
            }
        }
        let total = cards.len() + decks.len() + people.len() + archetypes.len() + seasons.len();
        Ok(json!({
            "query": query,
            "count": total,
            "results": {
                "cards": cards,
                "decks": decks,
                "people": people,
                "archetypes": archetypes,
                "seasons": seasons,
            }
        }))
    }

    pub fn formats(&self) -> Result<Value> {
        let current = self.current_season()?;
        let legal = self.derive_legal(&current)?;
        let seasons = self.seasons()?;
        let season_list: Vec<Value> = seasons
            .iter()
            .map(|s| json!({"id": s.id, "code": s.code, "name": s.name, "starts": s.starts, "ends": s.ends}))
            .collect();
        Ok(json!({
            "count": 1,
            "formats": [{
                "id": "penny-dreadful",
                "name": "Penny Dreadful",
                "description": "Cards with a printing in the rotating Penny Dreadful set window, minus season bans, plus season additions; derived by rule and hashed per season.",
                "current_season": current.to_json(),
                "legal_sets": current.legal_sets,
                "supplemental_sets": current.supplemental_sets,
                "bans": current.bans,
                "additions": current.additions,
                "legal_count": legal["count"],
                "hash": legal["hash"],
                "seasons": season_list,
            }]
        }))
    }

    pub fn format_detail(&self, id: &str) -> Result<Value> {
        if !(id.eq_ignore_ascii_case("penny-dreadful") || id.eq_ignore_ascii_case("pd") || id.eq_ignore_ascii_case("penny")) {
            bail!("format_not_found: {id}");
        }
        let current = self.current_season()?;
        let legal = self.derive_legal(&current)?;
        Ok(json!({
            "id": "penny-dreadful",
            "name": "Penny Dreadful",
            "current_season": current.to_json(),
            "legal_sets": current.legal_sets,
            "supplemental_sets": current.supplemental_sets,
            "bans": current.bans,
            "additions": current.additions,
            "legal_count": legal["count"],
            "hash": legal["hash"],
            "cards": legal["cards"],
        }))
    }

    // --------------------------------------------------------- admin/import/export

    fn log_admin(&self, action: &str, actor: &str, payload: &Value) -> Result<()> {
        self.conn.execute(
            "INSERT INTO admin_actions(action, actor, payload_json) VALUES (?1, ?2, ?3)",
            params![action, actor, payload.to_string()],
        )?;
        Ok(())
    }

    pub fn admin_ban(&mut self, season_ref: &str, card: &str, actor: &str) -> Result<Value> {
        let card_name = card.trim();
        let cards = self.cards()?;
        let Some(card_row) = cards.iter().find(|c| c.name.eq_ignore_ascii_case(card_name)) else {
            bail!("card_not_found: {card_name}");
        };
        let season = self.find_season(season_ref)?;
        let mut bans = season.bans.clone();
        if !contains_ci(&bans, &card_row.name) {
            bans.push(card_row.name.clone());
        }
        self.conn.execute(
            "UPDATE seasons SET bans = ?1 WHERE id = ?2",
            params![json!(bans).to_string(), season.id],
        )?;
        let detail = self.season_detail(&season.id.to_string())?;
        self.log_admin(
            "ban_card",
            actor,
            &json!({"season_id": season.id, "card": card_row.name, "bans": bans, "hash": detail["legal"]["hash"]}),
        )?;
        Ok(json!({"action": "ban_card", "season_id": season.id, "card": card_row.name, "hash": detail["legal"]["hash"], "legal_count": detail["legal"]["count"]}))
    }

    pub fn admin_retire_deck(&mut self, id: i64, actor: &str) -> Result<Value> {
        let deck = self.deck_row(id)?;
        self.conn
            .execute("UPDATE decks SET status = 'retired' WHERE id = ?1", [id])?;
        self.log_admin("retire_deck", actor, &json!({"deck_id": id, "name": deck["name"]}))?;
        Ok(json!({"action": "retire_deck", "deck_id": id, "status": "retired"}))
    }

    pub fn admin_delete_comment(&mut self, id: i64, actor: &str) -> Result<Value> {
        let res = self.delete_comment(id)?;
        self.log_admin("delete_comment", actor, &json!({"comment_id": id}))?;
        Ok(json!({"action": "delete_comment", "comment_id": id, "deleted": res["deleted"]}))
    }

    pub fn admin_actions(&self) -> Result<Value> {
        let mut stmt = self.conn.prepare(
            "SELECT id, action, actor, payload_json, created_at FROM admin_actions ORDER BY id DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            let payload: Value = serde_json::from_str(&row.get::<_, String>(3)?).unwrap_or(json!({}));
            Ok(json!({
                "id": row.get::<_, i64>(0)?,
                "action": row.get::<_, String>(1)?,
                "actor": row.get::<_, String>(2)?,
                "payload": payload,
                "created_at": row.get::<_, String>(4)?,
            }))
        })?;
        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(json!({"count": list.len(), "actions": list}))
    }

    pub fn export_state(&self) -> Result<Value> {
        let seasons: Vec<Value> = self.seasons()?.iter().map(|s| s.to_json()).collect();
        let cards: Vec<Value> = self
            .cards()?
            .iter()
            .map(|c| json!({"name": c.name, "oracle_id": c.oracle_id, "sets": c.sets, "legalities": c.legalities}))
            .collect();
        let archetypes = self.archetypes()?["archetypes"].clone();
        let people = self.people()?["people"].clone();
        let competitions = self.competitions()?["competitions"].clone();
        let decks = self.list_decks()?["decks"].clone();
        let matches = self.load_matches_raw(None, None)?;
        let logs = self.log_matches()?["matches"].clone();
        let achievements: Vec<Value> = {
            let mut stmt = self.conn.prepare("SELECT key, name, description FROM achievement_defs ORDER BY rowid")?;
            let rows = stmt.query_map([], |row| {
                Ok(json!({
                    "key": row.get::<_, String>(0)?,
                    "name": row.get::<_, String>(1)?,
                    "description": row.get::<_, String>(2)?,
                }))
            })?;
            let mut out = Vec::new();
            for r in rows {
                out.push(r?);
            }
            out
        };
        let admin_actions = self.admin_actions()?["actions"].clone();
        let mut comments = Vec::new();
        {
            let mut stmt = self.conn.prepare("SELECT id, deck_id, person, body, deleted FROM comments ORDER BY id")?;
            let rows = stmt.query_map([], |row| {
                Ok(json!({
                    "id": row.get::<_, i64>(0)?,
                    "deck_id": row.get::<_, i64>(1)?,
                    "person": row.get::<_, String>(2)?,
                    "body": row.get::<_, String>(3)?,
                    "deleted": row.get::<_, i64>(4)? != 0,
                }))
            })?;
            for r in rows {
                comments.push(r?);
            }
        }
        Ok(json!({
            "port": PORT_ID,
            "version": VERSION,
            "seasons": seasons,
            "cards": cards,
            "archetypes": archetypes,
            "people": people,
            "competitions": competitions,
            "decks": decks,
            "matches": matches,
            "comments": comments,
            "achievements": achievements,
            "logs": logs,
            "admin_actions": admin_actions,
        }))
    }

    pub fn import_snapshot(&mut self, text: &str, source: &str) -> Result<Value> {
        let doc: Value = serde_json::from_str(text).context("parse import JSON")?;
        let sha = sha256_hex(text.as_bytes());
        let bytes = text.len();
        if doc.get("seasons").is_some() && doc.get("cards").is_some() {
            let tx = self.conn.transaction()?;
            let mut season_count = 0usize;
            for s in doc["seasons"].as_array().cloned().unwrap_or_default() {
                tx.execute(
                    "INSERT OR REPLACE INTO seasons(id, code, name, number, starts, ends, rotation_date, legal_sets, supplemental_sets, bans, additions, base_formats)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                    params![
                        s["id"].as_i64().unwrap_or(0),
                        s["code"].as_str().unwrap_or(""),
                        s["name"].as_str().unwrap_or(""),
                        s["number"].as_i64().unwrap_or(0),
                        s["starts"].as_str().unwrap_or(""),
                        s["ends"].as_str().unwrap_or(""),
                        s["rotation_date"].as_str().unwrap_or(""),
                        s["legal_sets"].to_string(),
                        s["supplemental_sets"].to_string(),
                        s["bans"].to_string(),
                        s["additions"].to_string(),
                        s["base_formats"].to_string(),
                    ],
                )?;
                season_count += 1;
            }
            let mut card_count = 0usize;
            for c in doc["cards"].as_array().cloned().unwrap_or_default() {
                let name = c["name"].as_str().unwrap_or("");
                if name.is_empty() {
                    continue;
                }
                tx.execute(
                    "INSERT OR REPLACE INTO cards(name, oracle_id, sets_json, legalities_json) VALUES (?1, ?2, ?3, ?4)",
                    params![
                        name,
                        c["oracle_id"].as_str().unwrap_or(""),
                        c["sets"].to_string(),
                        c["legalities"].to_string(),
                    ],
                )?;
                card_count += 1;
            }
            if let Some(archetypes) = doc.get("archetypes").and_then(|v| v.as_array()) {
                for a in archetypes {
                    tx.execute(
                        "INSERT OR REPLACE INTO archetypes(id, name, key_cards, colors, description) VALUES (?1, ?2, ?3, ?4, ?5)",
                        params![
                            a["id"].as_str().unwrap_or(""),
                            a["name"].as_str().unwrap_or(""),
                            a["key_cards"].to_string(),
                            a["colors"].to_string(),
                            a["description"].as_str().unwrap_or(""),
                        ],
                    )?;
                }
            }
            if let Some(achievements) = doc.get("achievements").and_then(|v| v.as_array()) {
                for a in achievements {
                    tx.execute(
                        "INSERT OR REPLACE INTO achievement_defs(key, name, description) VALUES (?1, ?2, ?3)",
                        params![
                            a["key"].as_str().unwrap_or(""),
                            a["name"].as_str().unwrap_or(""),
                            a["description"].as_str().unwrap_or(""),
                        ],
                    )?;
                }
            }
            tx.commit()?;
            self.log_admin("import_snapshot", "import", &json!({"source": source, "sha256": sha, "seasons": season_count, "cards": card_count}))?;
            record_provenance(&self.data_dir, &format!("import:snapshot:{source}"), &sha, bytes)?;
            self.conn.execute(
                "INSERT INTO imports(kind, source, sha256, bytes) VALUES ('state-snapshot', ?1, ?2, ?3)",
                params![source, sha, bytes as i64],
            )?;
            Ok(json!({"imported": true, "kind": "state-snapshot", "source": source, "sha256": sha, "bytes": bytes, "seasons": season_count, "cards": card_count}))
        } else {
            // Legality snapshot: {season_id|code, bans?, additions?, legal_sets?, supplemental_sets?}
            let season_ref = doc["season_id"]
                .as_i64()
                .map(|v| v.to_string())
                .or_else(|| doc["code"].as_str().map(|s| s.to_string()))
                .ok_or_else(|| anyhow!("bad_request: season_id or code is required"))?;
            let season = self.find_season(&season_ref)?;
            let bans = doc
                .get("bans")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect::<Vec<_>>())
                .unwrap_or_else(|| season.bans.clone());
            let additions = doc
                .get("additions")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect::<Vec<_>>())
                .unwrap_or_else(|| season.additions.clone());
            let legal_sets = doc
                .get("legal_sets")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect::<Vec<_>>())
                .unwrap_or_else(|| season.legal_sets.clone());
            let supplemental_sets = doc
                .get("supplemental_sets")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect::<Vec<_>>())
                .unwrap_or_else(|| season.supplemental_sets.clone());
            if legal_sets.is_empty() {
                bail!("bad_request: legal_sets must not be empty");
            }
            self.conn.execute(
                "UPDATE seasons SET bans = ?1, additions = ?2, legal_sets = ?3, supplemental_sets = ?4 WHERE id = ?5",
                params![
                    json!(bans).to_string(),
                    json!(additions).to_string(),
                    json!(legal_sets).to_string(),
                    json!(supplemental_sets).to_string(),
                    season.id,
                ],
            )?;
            let detail = self.season_detail(&season.id.to_string())?;
            self.log_admin(
                "import_legality",
                "import",
                &json!({"season_id": season.id, "source": source, "sha256": sha, "hash": detail["legal"]["hash"]}),
            )?;
            record_provenance(&self.data_dir, &format!("import:legality:{source}"), &sha, bytes)?;
            self.conn.execute(
                "INSERT INTO imports(kind, source, sha256, bytes) VALUES ('legality-snapshot', ?1, ?2, ?3)",
                params![source, sha, bytes as i64],
            )?;
            Ok(json!({
                "imported": true,
                "kind": "legality-snapshot",
                "source": source,
                "sha256": sha,
                "bytes": bytes,
                "season_id": season.id,
                "code": season.code,
                "bans": bans,
                "additions": additions,
                "legal_sets": legal_sets,
                "legal_count": detail["legal"]["count"],
                "hash": detail["legal"]["hash"],
            }))
        }
    }

    pub fn status_summary(&self) -> Result<Value> {
        let seasons = self.seasons()?.len();
        let decks = self.list_decks()?["count"].as_i64().unwrap_or(0);
        let matches = self.load_matches_raw(None, None)?.len();
        let log_matches = self.log_matches()?["count"].as_i64().unwrap_or(0);
        let current = self.current_season()?;
        Ok(json!({
            "port": PORT_ID,
            "version": VERSION,
            "seasons": seasons,
            "current_season": current.code,
            "decks": decks,
            "matches": matches,
            "log_matches": log_matches,
            "provenance": "fixtures + imports hashed in provenance.jsonl",
        }))
    }

    // ------------------------------------------------------------------- UI

    /// Home dashboard modelled on the original's section order (top decks,
    /// tournament top 8, latest decks, metagame, top cards, competitions,
    /// activity, season and community stats) using only local fixture data.
    fn render_home(&self) -> Result<String> {
        let status = self.status_summary()?;
        let rotation = self.rotation(None)?;
        let comps_doc = self.competitions()?;
        let comps = comps_doc["competitions"].as_array().cloned().unwrap_or_default();
        let mut comp_names: HashMap<i64, String> = HashMap::new();
        for c in &comps {
            comp_names.insert(
                c["id"].as_i64().unwrap_or(0),
                c["name"].as_str().unwrap_or("").to_string(),
            );
        }
        let meta = self.metagame(None)?;
        let mut arch_names: HashMap<String, String> = HashMap::new();
        for a in meta["archetypes"].as_array().cloned().unwrap_or_default() {
            arch_names.insert(
                a["id"].as_str().unwrap_or("").to_string(),
                a["name"].as_str().unwrap_or("").to_string(),
            );
        }
        let mut html = String::new();
        html.push_str(r##"<section class="intro-card" id="intro-card" aria-label="Introduction to this Penny Dreadful port">
<button class="intro-close" type="button" aria-label="Close introduction" onclick="dismissIntro(event)">×</button>
<p class="intro-lead"><strong>Penny Dreadful.</strong> A budget Magic Online format with a rotating legal card pool, free weekly leagues and tournaments, deck sharing, and a community-run metagame.</p>
<ul class="intro-faq">
<li><a href="/formats/penny-dreadful">Which cards are legal this season?</a></li>
<li><a href="/search">How do I search cards, decks and people?</a></li>
<li><a href="/metagame">How do I find or brew a decklist?</a></li>
<li><a href="/league">How do I enter the league?</a></li>
<li><a href="/logs">How do MTGO log imports work?</a></li>
<li><a href="/rotation">What happens when the format rotates?</a></li>
</ul>
<div class="intro-actions"><a class="intro-more" href="/formats/penny-dreadful">Learn more</a><a class="intro-again" href="#" onclick="dismissIntro(event)">Don't show me this again</a></div>
</section>"##);

        // Recent Top League Decks (5-0 trophy runs recorded in this snapshot).
        html.push_str(r#"<section class="section"><div class="section-head"><h2>Recent Top League Decks</h2><a class="section-more" href="/league">Current league…</a></div><div class="table-wrap"><table><thead><tr><th>Deck</th><th>Person</th><th>Competition</th><th>Record</th><th>Points</th></tr></thead><tbody>"#);
        let trophies = self.trophies(None, None, None)?;
        let trophy_entries = trophies["entries"].as_array().cloned().unwrap_or_default();
        if trophy_entries.is_empty() {
            html.push_str(r#"<tr><td colspan="5">No 5-0 league runs recorded yet.</td></tr>"#);
        }
        for e in trophy_entries {
            let cid = e["competition_id"].as_i64().unwrap_or(0);
            html.push_str(&format!(
                r#"<tr><td><a href="/deck/{deck_id}">{deck}</a></td><td><a href="/person/{person}">{person}</a></td><td><a href="/league/{cid}">{comp}</a></td><td class="num">{record}</td><td class="num">{points}</td></tr>"#,
                deck_id = e["deck_id"],
                deck = escape_html(e["deck"].as_str().unwrap_or("")),
                person = escape_html(e["person"].as_str().unwrap_or("")),
                cid = cid,
                comp = escape_html(comp_names.get(&cid).map(|s| s.as_str()).unwrap_or("Competition")),
                record = escape_html(e["record"].as_str().unwrap_or("")),
                points = e["points"],
            ));
        }
        html.push_str("</tbody></table></div></section>");

        // Latest tournament top 8.
        if let Some(t) = comps
            .iter()
            .filter(|c| c["type"].as_str() == Some("tournament"))
            .max_by_key(|c| c["id"].as_i64().unwrap_or(0))
        {
            let tid = t["id"].as_i64().unwrap_or(0);
            let tname = escape_html(t["name"].as_str().unwrap_or(""));
            let detail = self.competition_detail(tid)?;
            let mut entries = detail["entries"].as_array().cloned().unwrap_or_default();
            entries.sort_by(|a, b| {
                let pa = a["points"].as_i64().unwrap_or(0);
                let pb = b["points"].as_i64().unwrap_or(0);
                let wa = a["wins"].as_i64().unwrap_or(0);
                let wb = b["wins"].as_i64().unwrap_or(0);
                pb.cmp(&pa).then(wb.cmp(&wa))
            });
            html.push_str(&format!(
                r#"<section class="section"><div class="section-head"><h2>Latest Tournament Top 8<span class="section-sub">{tname}</span></h2><a class="section-more" href="/league/{tid}">View tournament…</a></div><div class="table-wrap"><table><thead><tr><th>Rank</th><th>Deck</th><th>Person</th><th>Record</th><th>Points</th></tr></thead><tbody>"#,
                tname = tname,
                tid = tid
            ));
            if entries.is_empty() {
                html.push_str(r#"<tr><td colspan="5">No tournament entries recorded yet.</td></tr>"#);
            }
            for (i, e) in entries.iter().take(8).enumerate() {
                html.push_str(&format!(
                    r#"<tr><td class="num">{rank}</td><td><a href="/deck/{id}">{name}</a></td><td><a href="/person/{person}">{person}</a></td><td class="num">{record}</td><td class="num">{points}</td></tr>"#,
                    rank = i + 1,
                    id = e["id"],
                    name = escape_html(e["name"].as_str().unwrap_or("")),
                    person = escape_html(e["person"].as_str().unwrap_or("")),
                    record = escape_html(e["record"].as_str().unwrap_or("")),
                    points = e["points"],
                ));
            }
            html.push_str("</tbody></table></div></section>");
        }

        // Latest decks.
        let decks_doc = self.list_decks()?;
        let decks = decks_doc["decks"].as_array().cloned().unwrap_or_default();
        html.push_str(r#"<section class="section"><div class="section-head"><h2>Latest Decks</h2><a class="section-more" href="/decks">More decks…</a></div><div class="table-wrap"><table><thead><tr><th>Deck</th><th>Person</th><th>Archetype</th><th>Competition</th><th>Votes</th><th>Status</th></tr></thead><tbody>"#);
        if decks.is_empty() {
            html.push_str(r#"<tr><td colspan="6">No decks recorded yet.</td></tr>"#);
        }
        for d in decks.iter().take(8) {
            let did = d["id"].as_i64().unwrap_or(0);
            let cid = d["competition_id"].as_i64().unwrap_or(0);
            let arch_id = d["archetype_id"].as_str().unwrap_or("unclassified");
            let arch_name = arch_names.get(arch_id).cloned().unwrap_or_else(|| arch_id.to_string());
            html.push_str(&format!(
                r#"<tr><td><a href="/deck/{did}">{name}</a></td><td><a href="/person/{person}">{person}</a></td><td><a href="/archetype/{arch_id}">{arch_name}</a></td><td>{comp}</td><td class="num">{votes}</td><td>{status}</td></tr>"#,
                did = did,
                name = escape_html(d["name"].as_str().unwrap_or("")),
                person = escape_html(d["person"].as_str().unwrap_or("")),
                arch_id = escape_html(arch_id),
                arch_name = escape_html(&arch_name),
                comp = escape_html(comp_names.get(&cid).map(|s| s.as_str()).unwrap_or("—")),
                votes = d["votes"],
                status = escape_html(d["status"].as_str().unwrap_or("")),
            ));
        }
        html.push_str("</tbody></table></div></section>");

        // Metagame shares.
        html.push_str(r#"<section class="section"><div class="section-head"><h2>Metagame</h2><a class="section-more" href="/metagame">More metagame…</a></div><div class="table-wrap"><table class="meta-table"><thead><tr><th>Colors</th><th>Archetype</th><th>Meta share</th><th>Decks</th><th>Description</th></tr></thead><tbody>"#);
        let archetypes = meta["archetypes"].as_array().cloned().unwrap_or_default();
        if archetypes.is_empty() {
            html.push_str(r#"<tr><td colspan="5">No archetypes classified yet.</td></tr>"#);
        }
        for a in archetypes {
            let colors: Vec<String> = a["colors"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect();
            html.push_str(&format!(
                r#"<tr><td>{}<span class="sr-only">Colors: {}</span></td><td><a href="/archetype/{id}">{name}</a></td><td class="num">{share:.1}%</td><td class="num">{decks}</td><td>{desc}</td></tr>"#,
                mana_bar(&colors),
                escape_html(&colors.join("")),
                id = escape_html(a["id"].as_str().unwrap_or("")),
                name = escape_html(a["name"].as_str().unwrap_or("")),
                share = a["share"].as_f64().unwrap_or(0.0) * 100.0,
                decks = a["decks"],
                desc = escape_html(a["description"].as_str().unwrap_or("")),
            ));
        }
        html.push_str("</tbody></table></div></section>");

        // Top cards, derived from deck card lists and recorded match results.
        let matches_doc = self.matches(None, None)?;
        let matches = matches_doc["matches"].as_array().cloned().unwrap_or_default();
        let mut deck_cards: HashMap<i64, Vec<String>> = HashMap::new();
        let mut card_stats: BTreeMap<String, (BTreeSet<i64>, i64, i64)> = BTreeMap::new();
        for d in &decks {
            let did = d["id"].as_i64().unwrap_or(0);
            let cards: Vec<String> = d["cards"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect();
            for c in &cards {
                card_stats.entry(c.clone()).or_insert_with(|| (BTreeSet::new(), 0, 0)).0.insert(did);
            }
            deck_cards.insert(did, cards);
        }
        for m in &matches {
            let lg = m["left_games"].as_i64().unwrap_or(0);
            let rg = m["right_games"].as_i64().unwrap_or(0);
            if lg == rg {
                continue;
            }
            let (win_id, lose_id) = if lg > rg {
                (m["left_deck_id"].as_i64(), m["right_deck_id"].as_i64())
            } else {
                (m["right_deck_id"].as_i64(), m["left_deck_id"].as_i64())
            };
            if let Some(id) = win_id {
                if let Some(cards) = deck_cards.get(&id) {
                    for c in cards {
                        if let Some(stats) = card_stats.get_mut(c) {
                            stats.1 += 1;
                        }
                    }
                }
            }
            if let Some(id) = lose_id {
                if let Some(cards) = deck_cards.get(&id) {
                    for c in cards {
                        if let Some(stats) = card_stats.get_mut(c) {
                            stats.2 += 1;
                        }
                    }
                }
            }
        }
        let mut top_cards: Vec<(String, usize, i64, i64)> = card_stats
            .into_iter()
            .map(|(card, (dids, w, l))| (card, dids.len(), w, l))
            .collect();
        top_cards.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then(b.2.cmp(&a.2))
                .then(a.0.cmp(&b.0))
        });
        html.push_str(r#"<section class="section"><div class="section-head"><h2>Top Cards</h2><a class="section-more" href="/search">More cards…</a></div><div class="table-wrap"><table><thead><tr><th>Card</th><th># decks</th><th>Win %</th></tr></thead><tbody>"#);
        if top_cards.is_empty() {
            html.push_str(r#"<tr><td colspan="3">No card records yet.</td></tr>"#);
        }
        for (card, count, wins, losses) in top_cards.iter().take(8) {
            let pct = if wins + losses > 0 {
                format!("{:.1}", (*wins as f64 / (*wins + *losses) as f64) * 100.0)
            } else {
                "—".to_string()
            };
            let q = card.replace(' ', "%20");
            html.push_str(&format!(
                r#"<tr><td><a href="/search?q={q}">{card}</a></td><td class="num">{count}</td><td class="num">{pct}</td></tr>"#,
                q = escape_html(&q),
                card = escape_html(card),
                count = count,
                pct = pct,
            ));
        }
        html.push_str("</tbody></table></div></section>");

        // Competitions (league and tournament schedule in this snapshot).
        html.push_str(r#"<section class="section"><div class="section-head"><h2>League &amp; Tournaments</h2><a class="section-more" href="/league">All competitions…</a></div><div class="table-wrap"><table><thead><tr><th>Date</th><th>Competition</th><th>Type</th><th>Season</th></tr></thead><tbody>"#);
        if comps.is_empty() {
            html.push_str(r#"<tr><td colspan="4">No competitions recorded yet.</td></tr>"#);
        }
        for c in &comps {
            html.push_str(&format!(
                r#"<tr><td class="num">{starts}</td><td><a href="/league/{id}">{name}</a></td><td>{ctype}</td><td>Season {season}</td></tr>"#,
                starts = escape_html(c["starts"].as_str().unwrap_or("")),
                id = c["id"],
                name = escape_html(c["name"].as_str().unwrap_or("")),
                ctype = escape_html(c["type"].as_str().unwrap_or("")),
                season = c["season_id"],
            ));
        }
        html.push_str("</tbody></table></div></section>");

        // Recent activity from recorded matches.
        let mut recent = matches.clone();
        recent.sort_by(|a, b| {
            b["played_at"]
                .as_str()
                .unwrap_or("")
                .cmp(a["played_at"].as_str().unwrap_or(""))
        });
        html.push_str(r#"<section class="section"><div class="section-head"><h2>Recent Activity</h2><a class="section-more" href="/leaderboard">Leaderboard</a></div><ul class="stat-list">"#);
        if recent.is_empty() {
            html.push_str(r#"<li class="muted">No matches recorded yet.</li>"#);
        }
        for m in recent.iter().take(6) {
            let left = escape_html(m["left_person"].as_str().unwrap_or(""));
            let right = escape_html(m["right_person"].as_str().unwrap_or(""));
            let lg = m["left_games"].as_i64().unwrap_or(0);
            let rg = m["right_games"].as_i64().unwrap_or(0);
            let cid = m["competition_id"].as_i64().unwrap_or(0);
            let comp = escape_html(comp_names.get(&cid).map(|s| s.as_str()).unwrap_or("Competition"));
            let date = escape_html(m["played_at"].as_str().unwrap_or("").split('T').next().unwrap_or(""));
            let line = if lg > rg {
                format!(r#"<strong>{left}</strong> defeated {right} {lg}–{rg}"#)
            } else if rg > lg {
                format!(r#"<strong>{right}</strong> defeated {left} {rg}–{lg}"#)
            } else {
                format!(r#"<strong>{left}</strong> drew with {right} {lg}–{rg}"#)
            };
            html.push_str(&format!(
                r#"<li>{line} <span class="muted">· {comp} · {date}</span></li>"#,
                line = line,
                comp = comp,
                date = date,
            ));
        }
        html.push_str("</ul></section>");

        // Season summary and community stats.
        let cur = &rotation["current"];
        let cur_id = cur["id"].as_i64().unwrap_or(0);
        let cur_number = cur["number"].as_i64().unwrap_or(0);
        let cur_code = escape_html(cur["code"].as_str().unwrap_or(""));
        let sets: Vec<String> = cur["legal_sets"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter_map(|v| v.as_str().map(|s| escape_html(s)))
            .collect();
        let people_count = self.people()?["count"].as_i64().unwrap_or(0);
        let trophy_count = trophies["count"].as_i64().unwrap_or(0);
        html.push_str(&format!(
            r#"<div class="grid-2"><section class="info-card"><h2>Season {cur_number} · {cur_code}</h2><p class="muted">{starts} → {ends}</p><ul class="stat-list"><li><strong>{legal}</strong> legal cards in the current pool</li><li><strong>{days}</strong> days until next rotation ({next})</li><li>Legal sets: {sets}</li><li>Hash: <code>{hash}</code></li></ul><p><a href="/season/{cur_id}">Season page</a> · <a href="/rotation/changes">Rotation changes</a> · <a href="/formats/penny-dreadful">Format page</a></p></section>"#,
            cur_number = cur_number,
            cur_code = cur_code,
            starts = escape_html(cur["starts"].as_str().unwrap_or("")),
            ends = escape_html(cur["ends"].as_str().unwrap_or("")),
            legal = rotation["legal_count"],
            days = rotation["days_until_next"],
            next = escape_html(rotation["next_rotation"].as_str().unwrap_or("")),
            sets = escape_html(&sets.join(", ")),
            hash = escape_html(rotation["hash"].as_str().unwrap_or("")),
            cur_id = cur_id,
        ));
        html.push_str(&format!(
            r#"<section class="info-card"><h2>Community Stats</h2><ul class="stat-list"><li><strong>{seasons}</strong> seasons in this snapshot</li><li><strong>{decks}</strong> decks submitted</li><li><strong>{matches}</strong> league and tournament matches</li><li><strong>{logs}</strong> imported MTGO log matches</li><li><strong>{people}</strong> players</li><li><strong>{trophies}</strong> trophies awarded</li></ul><p><a href="/leaderboard">Leaderboard</a> · <a href="/trophies">Trophies</a> · <a href="/achievements">Achievements</a></p></section></div>"#,
            seasons = status["seasons"],
            decks = status["decks"],
            matches = status["matches"],
            logs = status["log_matches"],
            people = people_count,
            trophies = trophy_count,
        ));
        Ok(html)
    }

    fn page(&self, title: &str, body: &str, path: &str) -> String {
        let trimmed = path.trim_matches('/');
        let first = trimmed.split('/').next().unwrap_or("");
        let active = match first {
            "" => "home",
            "metagame" | "archetypes" | "archetype" | "decks" | "deck" | "people" | "person"
            | "matchups" | "seasons" | "season" | "rotation" => "metagame",
            "league" | "submit" => "league",
            "leaderboard" | "trophies" => "competitions",
            "formats" | "search" | "logs" | "bot" => "resources",
            "achievements" | "admin" => "about",
            _ => "home",
        };
        let item = |id: &str| if active == id { "nav-item current" } else { "nav-item" };
        let cur = |id: &str| if active == id { r#" aria-current="page""# } else { "" };
        let nav = format!(
            r#"<nav class="side-nav" id="primary-nav" aria-label="Primary">
<button class="close-menu" id="nav-close" type="button" aria-label="Close menu">✕</button>
<ul class="menu">
<li class="nav-entry"><a class="{c_home}" href="/"{a_home}><span class="nav-icon" aria-hidden="true"><svg viewBox="0 0 24 24"><path d="M3 11l9-8 9 8"/><path d="M5 10v10h14V10"/></svg></span><span class="nav-label">Home</span></a></li>
<li class="nav-entry"><a class="{c_meta}" href="/metagame"{a_meta}><span class="nav-icon" aria-hidden="true"><svg viewBox="0 0 24 24"><path d="M12 3l9 18H3z"/></svg></span><span class="nav-label">Metagame</span></a>
<div class="submenu"><ul><li><a href="/metagame">Meta</a></li><li><a href="/decks">Decks</a></li><li><a href="/archetypes">Archetypes</a></li><li><a href="/people">People</a></li><li><a href="/matchups">Matchups</a></li><li><a href="/seasons">Past Seasons</a></li><li><a href="/rotation">Rotation</a></li></ul></div></li>
<li class="nav-entry"><a class="{c_league}" href="/league"{a_league}><span class="nav-icon" aria-hidden="true"><svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="8"/><path d="M12 2v4M12 18v4M2 12h4M18 12h4"/></svg></span><span class="nav-label">League</span></a>
<div class="submenu"><ul><li><a href="/league">League Info</a></li><li><a href="/submit">Submit Deck</a></li><li><a href="/leaderboard">Leaderboard</a></li><li><a href="/trophies">Trophies</a></li></ul></div></li>
<li class="nav-entry"><a class="{c_comp}" href="/trophies"{a_comp}><span class="nav-icon" aria-hidden="true"><svg viewBox="0 0 24 24"><path d="M7 4h10v4a5 5 0 0 1-10 0z"/><path d="M12 13v4M8 21h8M7 6H4a3 3 0 0 0 3 3M17 6h3a3 3 0 0 1-3 3"/></svg></span><span class="nav-label">Competitions</span></a>
<div class="submenu"><ul><li><a href="/leaderboard">Leaderboard</a></li><li><a href="/trophies">Trophies</a></li><li><a href="/matchups">Matchups</a></li><li><a href="/achievements">Achievements</a></li></ul></div></li>
<li class="nav-entry"><a class="{c_res}" href="/formats"{a_res}><span class="nav-icon" aria-hidden="true"><svg viewBox="0 0 24 24"><path d="M12 20V4M5 11l7-7 7 7"/></svg></span><span class="nav-label">Resources</span></a>
<div class="submenu"><ul><li><a href="/formats">Formats</a></li><li><a href="/rotation">Rotation</a></li><li><a href="/rotation/changes">Rotation Changes</a></li><li><a href="/logs">MTGO Logs</a></li><li><a href="/search">Search</a></li><li><a href="/bot">Bot</a></li></ul></div></li>
<li class="nav-entry"><a class="{c_about}" href="/achievements"{a_about}><span class="nav-icon" aria-hidden="true"><svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="9"/><path d="M12 11v6M12 7v.01"/></svg></span><span class="nav-label">About</span></a>
<div class="submenu"><ul><li><a href="/achievements">Achievements</a></li><li><a href="/admin">Admin</a></li></ul></div></li>
</ul>
<button class="theme-toggle" id="theme-toggle" type="button" aria-label="Dark mode" aria-pressed="false"><span class="nav-icon" aria-hidden="true"><svg viewBox="0 0 24 24"><path d="M20 14.5A8.5 8.5 0 1 1 9.5 4a7 7 0 0 0 10.5 10.5z"/></svg></span><span class="nav-label">Dark mode</span></button>
</nav>"#,
            c_home = item("home"), a_home = cur("home"),
            c_meta = item("metagame"), a_meta = cur("metagame"),
            c_league = item("league"), a_league = cur("league"),
            c_comp = item("competitions"), a_comp = cur("competitions"),
            c_res = item("resources"), a_res = cur("resources"),
            c_about = item("about"), a_about = cur("about"),
        );
        let footer = r#"<footer class="site-footer">
<div class="footer-grid">
<div class="footer-col"><h2>Home</h2><p><a class="footer-top" href="/">Home</a></p><p><a href="/formats/penny-dreadful">Format</a></p><p><a href="/search">Search</a></p></div>
<div class="footer-col"><h2>Metagame</h2><p><a href="/metagame">Meta</a></p><p><a href="/decks">Decks</a></p><p><a href="/archetypes">Archetypes</a></p><p><a href="/people">People</a></p><p><a href="/matchups">Matchups</a></p><p><a href="/seasons">Past Seasons</a></p></div>
<div class="footer-col"><h2>League</h2><p><a href="/league">League Info</a></p><p><a href="/submit">Submit Deck</a></p><p><a href="/leaderboard">Leaderboard</a></p><p><a href="/trophies">Trophies</a></p></div>
<div class="footer-col"><h2>Competitions</h2><p><a href="/league">Competitions</a></p><p><a href="/trophies">Trophy Runs</a></p><p><a href="/matchups">Matchups</a></p><p><a href="/achievements">Achievements</a></p></div>
<div class="footer-col"><h2>Resources</h2><p><a href="/rotation">Rotation</a></p><p><a href="/rotation/changes">Rotation Changes</a></p><p><a href="/formats">Formats</a></p><p><a href="/logs">MTGO Logs</a></p><p><a href="/bot">Bot</a></p><p><a href="/admin">Admin</a></p></div>
</div>
<div class="footer-note">
<p>Clean-room, local-first Penny Dreadful Tools port. Data comes only from committed fixtures and imports recorded with SHA-256 provenance in <code>provenance.jsonl</code>; nothing is fetched from the network at runtime.</p>
<p>Unofficial fan project. Not affiliated with or endorsed by Wizards of the Coast or the original Penny Dreadful site operators.</p>
</div>
</footer>"#;
        let lead = if title == "Penny Dreadful Magic" {
            r#"<p class="hero-lead">Seasons, legality, league results and deck tools from the local Penny Dreadful snapshot.</p>"#
        } else {
            ""
        };
        format!(
            r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>{title} — Penny Dreadful Tools port</title><script>try{{var t=localStorage.getItem('pd-theme');if(t)document.documentElement.setAttribute('data-theme',t);if(localStorage.getItem('pd-intro-dismissed')==='1')document.documentElement.classList.add('intro-dismissed');}}catch(e){{}}</script><link rel="stylesheet" href="/static/app.css"><script src="/static/app.js" defer></script></head><body><div class="app"><aside class="sidebar" id="primary-sidebar">{nav}</aside><div class="scrim" id="nav-scrim"></div><div class="main-col"><div class="utility-bar"><div class="utility-inner"><span><span class="utility-strong">Local snapshot</span> · clean-room port</span><span>Penny Dreadful</span></div></div><header class="banner"><div class="banner-inner"><button class="nav-toggle" id="nav-toggle" type="button" aria-label="Open menu" aria-expanded="false" aria-controls="primary-sidebar">☰</button><div><a class="wordmark" href="/">Penny Dreadful Magic</a><p class="tagline">Clean-room local tools for the Penny Dreadful format</p></div><div class="banner-art" aria-hidden="true"><span></span><span></span><span></span></div><form class="banner-search" action="/search" method="get"><label class="sr-only" for="topq">Search cards, decks, people</label><input id="topq" name="q" type="search" placeholder="Search"><button type="submit">Search</button></form></div></header><main><section class="hero"><h1>{title}</h1>{lead}</section>{body}</main>{footer}</div></div></body></html>"#,
            title = title, body = body, nav = nav, footer = footer, lead = lead
        )
    }

    pub fn render_page(&self, path: &str, query: &HashMap<String, String>) -> Result<Option<String>> {
        let trimmed = path.trim_matches('/');
        let parts: Vec<&str> = if trimmed.is_empty() { vec![] } else { trimmed.split('/').collect() };
        let html = match parts.as_slice() {
            [] => self.render_home()?,
            ["seasons"] => {
                let doc = self.seasons_summary()?;
                let mut rows = String::new();
                for s in doc["seasons"].as_array().cloned().unwrap_or_default() {
                    rows.push_str(&format!(
                        "<tr><td><a href=\"/season/{id}\">{id}</a></td><td>{code}</td><td>{name}</td><td>{starts}</td><td>{ends}</td><td>{count}</td><td><code>{hash}</code></td></tr>",
                        id = s["id"],
                        code = escape_html(s["code"].as_str().unwrap_or("")),
                        name = escape_html(s["name"].as_str().unwrap_or("")),
                        starts = escape_html(s["starts"].as_str().unwrap_or("")),
                        ends = escape_html(s["ends"].as_str().unwrap_or("")),
                        count = s["legal_count"],
                        hash = escape_html(s["hash"].as_str().unwrap_or("")),
                    ));
                }
                format!("<table><thead><tr><th>Season</th><th>Code</th><th>Name</th><th>Starts</th><th>Ends</th><th>Legal cards</th><th>Hash</th></tr></thead><tbody>{rows}</tbody></table>")
            }
            ["season", id] => {
                let doc = self.season_detail(id)?;
                let season = &doc["season"];
                let legal = &doc["legal"];
                let sets = season["legal_sets"].as_array().cloned().unwrap_or_default().iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", ");
                let bans = season["bans"].as_array().cloned().unwrap_or_default().iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", ");
                let adds = season["additions"].as_array().cloned().unwrap_or_default().iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", ");
                let mut rows = String::new();
                for c in legal["cards"].as_array().cloned().unwrap_or_default() {
                    rows.push_str(&format!(
                        "<tr><td>{name}</td><td><span class=\"badge legal\">legal</span></td><td>{because}</td></tr>",
                        name = escape_html(c["name"].as_str().unwrap_or("")),
                        because = escape_html(c["because"].as_str().unwrap_or("")),
                    ));
                }
                format!(
                    "<div class=\"card\"><p>Code <strong>{code}</strong> · {starts} → {ends} · {count} legal cards · hash <code>{hash}</code></p><p>Legal sets: {sets}</p><p>Supplemental: {supp}</p><p>Bans: {bans}</p><p>Additions: {adds}</p><p><a href=\"/rotation\">Rotation</a> · <a href=\"/season/{id}/changes\">Rotation changes</a></p></div><table><thead><tr><th>Card</th><th>Status</th><th>Reason</th></tr></thead><tbody>{rows}</tbody></table>",
                    code = escape_html(season["code"].as_str().unwrap_or("")),
                    starts = escape_html(season["starts"].as_str().unwrap_or("")),
                    ends = escape_html(season["ends"].as_str().unwrap_or("")),
                    count = legal["count"],
                    hash = escape_html(legal["hash"].as_str().unwrap_or("")),
                    sets = escape_html(&sets),
                    supp = escape_html(&season["supplemental_sets"].as_array().cloned().unwrap_or_default().iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", ")),
                    bans = escape_html(&bans),
                    adds = escape_html(&adds),
                    id = season["id"],
                )
            }
            ["season", id, "changes"] => return self.render_rotation_changes(Some(id)),
            ["rotation"] => {
                let doc = self.rotation(None)?;
                let current = &doc["current"];
                let sets = current["legal_sets"].as_array().cloned().unwrap_or_default().iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", ");
                let bans = current["bans"].as_array().cloned().unwrap_or_default().iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", ");
                format!(
                    "<div class=\"card\"><p>Date <strong>{date}</strong></p><p>Current season <strong>{name} ({code})</strong>, {legal} legal cards, hash <code>{hash}</code>.</p><p>Next rotation: <strong>{next}</strong> ({days} days).</p><p>Legal sets: {sets}</p><p>Bans: {bans}</p><p><a href=\"/rotation/changes\">Rotation changes</a></p></div>",
                    date = escape_html(doc["date"].as_str().unwrap_or("")),
                    name = escape_html(current["name"].as_str().unwrap_or("")),
                    code = escape_html(current["code"].as_str().unwrap_or("")),
                    legal = doc["legal_count"],
                    hash = escape_html(doc["hash"].as_str().unwrap_or("")),
                    next = escape_html(doc["next_rotation"].as_str().unwrap_or("none")),
                    days = doc["days_until_next"].as_i64().map(|v| v.to_string()).unwrap_or_else(|| "n/a".to_string()),
                    sets = escape_html(&sets),
                    bans = escape_html(&bans),
                )
            }
            ["rotation", "changes"] => return self.render_rotation_changes(None),
            ["league"] => {
                let doc = self.competitions()?;
                let mut rows = String::new();
                for c in doc["competitions"].as_array().cloned().unwrap_or_default() {
                    rows.push_str(&format!(
                        "<tr><td><a href=\"/league/{id}\">{id}</a></td><td>{name}</td><td>{ctype}</td><td>Season {season}</td><td>{starts}</td></tr>",
                        id = c["id"],
                        name = escape_html(c["name"].as_str().unwrap_or("")),
                        ctype = escape_html(c["type"].as_str().unwrap_or("")),
                        season = c["season_id"],
                        starts = escape_html(c["starts"].as_str().unwrap_or("")),
                    ));
                }
                format!("<p><a href=\"/leaderboard\">Leaderboard</a> · <a href=\"/trophies\">Trophies</a></p><table><thead><tr><th>ID</th><th>Name</th><th>Type</th><th>Season</th><th>Starts</th></tr></thead><tbody>{rows}</tbody></table>")
            }
            ["league", id] => {
                let cid: i64 = id.parse().map_err(|_| anyhow!("competition_not_found: {id}"))?;
                let doc = self.competition_detail(cid)?;
                let comp = &doc["competition"];
                let mut rows = String::new();
                for e in doc["entries"].as_array().cloned().unwrap_or_default() {
                    rows.push_str(&format!(
                        "<tr><td>{person}</td><td><a href=\"/deck/{id}\">{name}</a></td><td>{record}</td><td>{points}</td><td>{trophy}</td></tr>",
                        person = escape_html(e["person"].as_str().unwrap_or("")),
                        id = e["id"],
                        name = escape_html(e["name"].as_str().unwrap_or("")),
                        record = escape_html(e["record"].as_str().unwrap_or("")),
                        points = e["points"],
                        trophy = if e["trophy"].as_bool() == Some(true) { "🏆" } else { "" },
                    ));
                }
                format!(
                    "<div class=\"card\"><p>{name} ({ctype}), season {season}, starts {starts}.</p></div><h2>Entries</h2><table><thead><tr><th>Person</th><th>Deck</th><th>Record</th><th>Points</th><th>Trophy</th></tr></thead><tbody>{rows}</tbody></table>",
                    name = escape_html(comp["name"].as_str().unwrap_or("")),
                    ctype = escape_html(comp["type"].as_str().unwrap_or("")),
                    season = comp["season_id"],
                    starts = escape_html(comp["starts"].as_str().unwrap_or("")),
                )
            }
            ["leaderboard"] => {
                let doc = self.leaderboard(None, None)?;
                let mut rows = String::new();
                for r in doc["rows"].as_array().cloned().unwrap_or_default() {
                    rows.push_str(&format!(
                        "<tr><td>{rank}</td><td><a href=\"/person/{person}\">{person}</a></td><td>{matches}</td><td>{wins}</td><td>{losses}</td><td>{points}</td><td>{trophies}</td></tr>",
                        rank = r["rank"],
                        person = escape_html(r["person"].as_str().unwrap_or("")),
                        matches = r["matches"],
                        wins = r["wins"],
                        losses = r["losses"],
                        points = r["points"],
                        trophies = r["trophies"],
                    ));
                }
                format!("<table><thead><tr><th>Rank</th><th>Person</th><th>Matches</th><th>Wins</th><th>Losses</th><th>Points</th><th>Trophies</th></tr></thead><tbody>{rows}</tbody></table>")
            }
            ["trophies"] => {
                let doc = self.trophies(None, None, None)?;
                let mut rows = String::new();
                for e in doc["entries"].as_array().cloned().unwrap_or_default() {
                    rows.push_str(&format!(
                        "<tr><td><a href=\"/person/{person}\">{person}</a></td><td><a href=\"/deck/{deck_id}\">{deck}</a></td><td>{comp}</td><td>{record}</td></tr>",
                        person = escape_html(e["person"].as_str().unwrap_or("")),
                        deck_id = e["deck_id"],
                        deck = escape_html(e["deck"].as_str().unwrap_or("")),
                        comp = escape_html(e["competition"].as_str().unwrap_or("")),
                        record = escape_html(e["record"].as_str().unwrap_or("")),
                    ));
                }
                format!("<p>{} trophies awarded.</p><table><thead><tr><th>Person</th><th>Deck</th><th>Competition</th><th>Record</th></tr></thead><tbody>{rows}</tbody></table>", doc["count"])
            }
            ["metagame"] => {
                let doc = self.metagame(None)?;
                let mut cards = String::new();
                for a in doc["archetypes"].as_array().cloned().unwrap_or_default() {
                    let colors: Vec<String> = a["colors"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default()
                        .iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string()))
                        .collect();
                    let keys: Vec<String> = a["key_cards"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default()
                        .iter()
                        .filter_map(|v| v.as_str().map(|s| escape_html(s)))
                        .collect();
                    let color_label = escape_html(&colors.join(""));
                    cards.push_str(&format!(
                        r#"<a class="archetype-card" href="/archetype/{id}"><h2>{name}</h2><p class="share">{share:.1}%<small> meta share</small></p><p>{bar}<span class="sr-only">Colors: {color_label}</span></p><p class="stats">{decks} decks</p><p class="desc">{desc}</p><p class="keys">Key cards: {keys}</p></a>"#,
                        id = escape_html(a["id"].as_str().unwrap_or("")),
                        name = escape_html(a["name"].as_str().unwrap_or("")),
                        share = a["share"].as_f64().unwrap_or(0.0) * 100.0,
                        bar = mana_bar(&colors),
                        color_label = color_label,
                        decks = a["decks"],
                        desc = escape_html(a["description"].as_str().unwrap_or("")),
                        keys = escape_html(&keys.join(", ")),
                    ));
                }
                format!(
                    r#"<p class="muted">{} decks across {} archetypes. <a href="/matchups">Matchup matrix</a>.</p><div class="archetype-grid">{cards}</div>"#,
                    doc["decks_total"], doc["count"], cards = cards
                )
            }
            ["archetypes"] => {
                let doc = self.archetypes()?;
                let mut rows = String::new();
                for a in doc["archetypes"].as_array().cloned().unwrap_or_default() {
                    rows.push_str(&format!(
                        "<tr><td><a href=\"/archetype/{id}\">{name}</a></td><td>{keys}</td><td>{desc}</td></tr>",
                        id = escape_html(a["id"].as_str().unwrap_or("")),
                        name = escape_html(a["name"].as_str().unwrap_or("")),
                        keys = escape_html(&a["key_cards"].as_array().cloned().unwrap_or_default().iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", ")),
                        desc = escape_html(a["description"].as_str().unwrap_or("")),
                    ));
                }
                format!("<table><thead><tr><th>Archetype</th><th>Key cards</th><th>Description</th></tr></thead><tbody>{rows}</tbody></table>")
            }
            ["archetype", id] => {
                let doc = self.archetype_detail(id)?;
                let a = &doc["archetype"];
                let mut deck_rows = String::new();
                for d in doc["decks"].as_array().cloned().unwrap_or_default() {
                    deck_rows.push_str(&format!(
                        "<tr><td><a href=\"/deck/{id}\">{name}</a></td><td>{person}</td><td>{votes}</td></tr>",
                        id = d["id"],
                        name = escape_html(d["name"].as_str().unwrap_or("")),
                        person = escape_html(d["person"].as_str().unwrap_or("")),
                        votes = d["votes"],
                    ));
                }
                let mut mu_rows = String::new();
                for m in doc["matchups"].as_array().cloned().unwrap_or_default() {
                    mu_rows.push_str(&format!(
                        "<tr><td>{opp}</td><td>{w}</td><td>{l}</td><td>{rate:.1}%</td></tr>",
                        opp = escape_html(m["opponent"].as_str().unwrap_or("")),
                        w = m["wins"],
                        l = m["losses"],
                        rate = m["win_rate"].as_f64().unwrap_or(0.0) * 100.0,
                    ));
                }
                format!(
                    "<div class=\"card\"><p>{desc}</p><p>Key cards: {keys}</p><p>Decks: {decks}</p></div><h2>Decks</h2><table><thead><tr><th>Deck</th><th>Person</th><th>Votes</th></tr></thead><tbody>{deck_rows}</tbody></table><h2>Matchups</h2><table><thead><tr><th>Opponent</th><th>Wins</th><th>Losses</th><th>Win rate</th></tr></thead><tbody>{mu_rows}</tbody></table>",
                    desc = escape_html(a["description"].as_str().unwrap_or("")),
                    keys = escape_html(&a["key_cards"].as_array().cloned().unwrap_or_default().iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", ")),
                    decks = doc["decks"].as_array().map(|v| v.len()).unwrap_or(0),
                    deck_rows = deck_rows,
                    mu_rows = mu_rows,
                )
            }
            ["matchups"] => {
                let doc = self.matchups(None)?;
                let ids: Vec<String> = doc["archetypes"].as_array().cloned().unwrap_or_default().iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect();
                let mut head = String::new();
                for id in &ids {
                    head.push_str(&format!("<th>{}</th>", escape_html(id)));
                }
                let mut rows = String::new();
                for a in &ids {
                    rows.push_str(&format!("<tr><th>{}</th>", escape_html(a)));
                    for b in &ids {
                        let cell = &doc["matrix"][a][b];
                        rows.push_str(&format!(
                            "<td>{}-{} ({:.0}%)</td>",
                            cell["wins"].as_i64().unwrap_or(0),
                            cell["losses"].as_i64().unwrap_or(0),
                            cell["win_rate"].as_f64().unwrap_or(0.0) * 100.0
                        ));
                    }
                    rows.push_str("</tr>");
                }
                format!("<div class=\"table-wrap\"><table class=\"matchup-table\"><thead><tr><th>Archetype</th>{head}</tr></thead><tbody>{rows}</tbody></table></div>")
            }
            ["people"] => {
                let doc = self.people()?;
                let mut rows = String::new();
                for p in doc["people"].as_array().cloned().unwrap_or_default() {
                    rows.push_str(&format!(
                        "<tr><td><a href=\"/person/{name}\">{name}</a></td><td>{decks}</td><td>{trophies}</td></tr>",
                        name = escape_html(p["name"].as_str().unwrap_or("")),
                        decks = p["decks"],
                        trophies = p["trophies"],
                    ));
                }
                format!("<table><thead><tr><th>Person</th><th>Decks</th><th>Trophies</th></tr></thead><tbody>{rows}</tbody></table>")
            }
            ["person", name] => {
                let doc = self.person_detail(name)?;
                let rec = &doc["record"];
                let mut ach = String::new();
                for a in doc["achievements"].as_array().cloned().unwrap_or_default() {
                    ach.push_str(&format!(
                        "<li><span class=\"badge {cls}\">{state}</span> <strong>{name}</strong> — {desc} ({value})</li>",
                        cls = if a["unlocked"].as_bool() == Some(true) { "legal" } else { "" },
                        state = if a["unlocked"].as_bool() == Some(true) { "unlocked" } else { "locked" },
                        name = escape_html(a["name"].as_str().unwrap_or("")),
                        desc = escape_html(a["description"].as_str().unwrap_or("")),
                        value = a["value"],
                    ));
                }
                let mut decks = String::new();
                for d in doc["decks"].as_array().cloned().unwrap_or_default() {
                    decks.push_str(&format!(
                        "<tr><td><a href=\"/deck/{id}\">{name}</a></td><td>{arch}</td><td>{record}</td><td>{status}</td></tr>",
                        id = d["id"],
                        name = escape_html(d["name"].as_str().unwrap_or("")),
                        arch = escape_html(d["archetype_id"].as_str().unwrap_or("unclassified")),
                        record = escape_html(d.get("record").and_then(|v| v.as_str()).unwrap_or("")),
                        status = escape_html(d["status"].as_str().unwrap_or("")),
                    ));
                }
                format!(
                    "<div class=\"card\"><p>Record: {wins}-{losses} ({points} pts) in {matches} matches · {trophies} trophies</p></div><h2>Achievements</h2><ul>{ach}</ul><h2>Decks</h2><table><thead><tr><th>Deck</th><th>Archetype</th><th>Record</th><th>Status</th></tr></thead><tbody>{decks}</tbody></table>",
                    wins = rec["wins"],
                    losses = rec["losses"],
                    points = rec["points"],
                    matches = rec["matches"],
                    trophies = doc["trophies"].as_array().map(|v| v.len()).unwrap_or(0),
                    ach = ach,
                    decks = decks,
                )
            }
            ["achievements"] => {
                let doc = self.achievements(None)?;
                let mut rows = String::new();
                for a in doc["definitions"].as_array().cloned().unwrap_or_default() {
                    rows.push_str(&format!(
                        "<tr><td><strong>{name}</strong></td><td>{desc}</td><td>{u}/{t}</td></tr>",
                        name = escape_html(a["name"].as_str().unwrap_or("")),
                        desc = escape_html(a["description"].as_str().unwrap_or("")),
                        u = a["unlocked_by"],
                        t = a["total_people"],
                    ));
                }
                format!("<table><thead><tr><th>Achievement</th><th>Description</th><th>Unlocked</th></tr></thead><tbody>{rows}</tbody></table>")
            }
            ["decks"] => {
                let doc = self.list_decks()?;
                let mut rows = String::new();
                for d in doc["decks"].as_array().cloned().unwrap_or_default() {
                    rows.push_str(&format!(
                        "<tr><td><a href=\"/deck/{id}\">{name}</a></td><td>{person}</td><td>{arch}</td><td>{votes}</td><td>{comments}</td><td>{status}</td></tr>",
                        id = d["id"],
                        name = escape_html(d["name"].as_str().unwrap_or("")),
                        person = escape_html(d["person"].as_str().unwrap_or("")),
                        arch = escape_html(d["archetype_id"].as_str().unwrap_or("unclassified")),
                        votes = d["votes"],
                        comments = d["comment_count"],
                        status = escape_html(d["status"].as_str().unwrap_or("")),
                    ));
                }
                format!("<p><a href=\"/submit\">Submit a deck</a></p><table><thead><tr><th>Deck</th><th>Person</th><th>Archetype</th><th>Votes</th><th>Comments</th><th>Status</th></tr></thead><tbody>{rows}</tbody></table>")
            }
            ["deck", id] => {
                let did: i64 = id.parse().map_err(|_| anyhow!("deck_not_found: {id}"))?;
                let doc = self.deck_detail(did)?;
                let cards = doc["cards"].as_array().cloned().unwrap_or_default().iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", ");
                let mut comments = String::new();
                for c in doc["comments"].as_array().cloned().unwrap_or_default() {
                    comments.push_str(&format!(
                        "<li><strong>{person}</strong>: {body}</li>",
                        person = escape_html(c["person"].as_str().unwrap_or("")),
                        body = escape_html(c["body"].as_str().unwrap_or("")),
                    ));
                }
                let script = format!(
                    "<script>async function vote(){{const p=document.getElementById('voter').value;const r=await fetch('/api/decks/{did}/vote',{{method:'POST',headers:{{'Content-Type':'application/json'}},body:JSON.stringify({{person:p}})}});const j=await r.json();document.getElementById('votes').textContent=j.votes;}}async function comment(){{const p=document.getElementById('commenter').value;const b=document.getElementById('body').value;const r=await fetch('/api/decks/{did}/comments',{{method:'POST',headers:{{'Content-Type':'application/json'}},body:JSON.stringify({{person:p,body:b}})}});const j=await r.json();const li=document.createElement('li');li.innerHTML='<strong>'+j.person+'</strong>: '+j.body;document.getElementById('comments').appendChild(li);}}</script>"
                );
                format!(
                    "<div class=\"card\"><p>By <a href=\"/person/{person}\">{person}</a> · Archetype: <a href=\"/archetype/{arch}\">{arch}</a> · Status: {status}</p><p>Cards: {cards}</p><p>Votes: <span id=\"votes\">{votes}</span></p><p><label for=\"voter\">Your name</label><input id=\"voter\" value=\"viewer\"> <button type=\"button\" onclick=\"vote()\">Vote</button></p></div><h2>Comments</h2><ul id=\"comments\">{comments}</ul><p><label for=\"commenter\">Name</label><input id=\"commenter\" value=\"viewer\"> <label for=\"body\">Comment</label><input id=\"body\" required> <button type=\"button\" onclick=\"comment()\">Post comment</button></p>{script}",
                    person = escape_html(doc["person"].as_str().unwrap_or("")),
                    arch = escape_html(doc["archetype_id"].as_str().unwrap_or("unclassified")),
                    status = escape_html(doc["status"].as_str().unwrap_or("")),
                    cards = escape_html(&cards),
                    votes = doc["votes"],
                    comments = comments,
                    script = script,
                )
            }
            ["submit"] => {
                let script = "<script>async function submitDeck(){const cards=document.getElementById('cards').value.split(',').map(s=>s.trim()).filter(Boolean);const body={person:document.getElementById('person').value,name:document.getElementById('name').value,cards:cards};const comp=document.getElementById('competition').value;if(comp)body.competition_id=Number(comp);const r=await fetch('/api/decks',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(body)});const j=await r.json();document.getElementById('result').textContent=JSON.stringify(j);if(j.id)location.href='/deck/'+j.id;}</script>";
                format!(
                    "<form onsubmit=\"event.preventDefault();submitDeck()\"><p><label for=\"person\">Person</label><input id=\"person\" required></p><p><label for=\"name\">Deck name</label><input id=\"name\" required></p><p><label for=\"cards\">Cards (comma separated)</label><textarea id=\"cards\" rows=\"3\" cols=\"60\" required></textarea></p><p><label for=\"competition\">Competition (optional)</label><input id=\"competition\" type=\"number\"></p><button type=\"submit\">Submit deck</button></form><pre id=\"result\"></pre>{script}"
                )
            }
            ["search"] => {
                let q = query.get("q").map(|s| s.as_str()).unwrap_or("");
                let form = "<form method=\"get\" action=\"/search\"><label for=\"q\">Search</label><input id=\"q\" name=\"q\" value=\"".to_string() + &escape_html(q) + "\"> <button type=\"submit\">Search</button></form>";
                if q.trim().is_empty() {
                    format!("{form}<p class=\"muted\">Enter a card, deck, person, archetype or season.</p>")
                } else {
                    let doc = self.search(q)?;
                    let mut html = form;
                    for (key, label) in [("cards", "Cards"), ("decks", "Decks"), ("people", "People"), ("archetypes", "Archetypes"), ("seasons", "Seasons")] {
                        let list = doc["results"][key].as_array().cloned().unwrap_or_default();
                        html.push_str(&format!("<h2>{label} ({})</h2><ul>", list.len()));
                        for item in list {
                            if key == "people" {
                                html.push_str(&format!("<li><a href=\"/person/{n}\">{n}</a></li>", n = escape_html(item["name"].as_str().unwrap_or(""))));
                            } else if key == "decks" {
                                html.push_str(&format!("<li><a href=\"/deck/{id}\">{n}</a> — {p}</li>", id = item["id"], n = escape_html(item["name"].as_str().unwrap_or("")), p = escape_html(item["person"].as_str().unwrap_or(""))));
                            } else if key == "archetypes" {
                                html.push_str(&format!("<li><a href=\"/archetype/{id}\">{n}</a></li>", id = escape_html(item["id"].as_str().unwrap_or("")), n = escape_html(item["name"].as_str().unwrap_or(""))));
                            } else if key == "seasons" {
                                html.push_str(&format!("<li><a href=\"/season/{id}\">{n} ({c})</a></li>", id = item["id"], n = escape_html(item["name"].as_str().unwrap_or("")), c = escape_html(item["code"].as_str().unwrap_or(""))));
                            } else {
                                html.push_str(&format!("<li>{n}</li>", n = escape_html(item["name"].as_str().unwrap_or(""))));
                            }
                        }
                        html.push_str("</ul>");
                    }
                    html
                }
            }
            ["formats"] => {
                let doc = self.formats()?;
                let f = &doc["formats"][0];
                let sets = f["legal_sets"].as_array().cloned().unwrap_or_default().iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", ");
                let bans = f["bans"].as_array().cloned().unwrap_or_default().iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", ");
                format!(
                    "<div class=\"card\"><p><a href=\"/formats/penny-dreadful\">Penny Dreadful</a>: {desc}</p><p>Current season {code}, {count} legal cards, hash <code>{hash}</code>.</p><p>Legal sets: {sets}</p><p>Bans: {bans}</p><p><a href=\"/season/{id}\">Season page</a></p></div>",
                    desc = escape_html(f["description"].as_str().unwrap_or("")),
                    code = escape_html(f["current_season"]["code"].as_str().unwrap_or("")),
                    count = f["legal_count"],
                    hash = escape_html(f["hash"].as_str().unwrap_or("")),
                    sets = escape_html(&sets),
                    bans = escape_html(&bans),
                    id = f["current_season"]["id"],
                )
            }
            ["formats", id] => {
                let doc = self.format_detail(id)?;
                let sets = doc["legal_sets"].as_array().cloned().unwrap_or_default().iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", ");
                let bans = doc["bans"].as_array().cloned().unwrap_or_default().iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", ");
                let mut rows = String::new();
                for c in doc["cards"].as_array().cloned().unwrap_or_default() {
                    rows.push_str(&format!(
                        "<tr><td>{n}</td><td>{b}</td></tr>",
                        n = escape_html(c["name"].as_str().unwrap_or("")),
                        b = escape_html(c["because"].as_str().unwrap_or("")),
                    ));
                }
                format!(
                    "<div class=\"card\"><p>{name}: {count} legal cards · hash <code>{hash}</code></p><p>Legal sets: {sets}</p><p>Bans: {bans}</p></div><table><thead><tr><th>Card</th><th>Reason</th></tr></thead><tbody>{rows}</tbody></table>",
                    name = escape_html(doc["name"].as_str().unwrap_or("")),
                    count = doc["legal_count"],
                    hash = escape_html(doc["hash"].as_str().unwrap_or("")),
                    sets = escape_html(&sets),
                    bans = escape_html(&bans),
                )
            }
            ["logs"] => {
                let doc = self.log_matches()?;
                let mut rows = String::new();
                for m in doc["matches"].as_array().cloned().unwrap_or_default() {
                    rows.push_str(&format!(
                        "<tr><td><a href=\"/logs/{id}\">{id}</a></td><td>{players}</td><td>{winner}</td><td>{score}</td><td>{games}</td></tr>",
                        id = m["id"],
                        players = escape_html(&m["players"].as_array().cloned().unwrap_or_default().iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(" vs ")),
                        winner = escape_html(m["winner"].as_str().unwrap_or("")),
                        score = escape_html(m["score"].as_str().unwrap_or("")),
                        games = m["game_count"],
                    ));
                }
                let form = "<div class=\"card\"><label for=\"log\">Import MTGO log text (local only)</label><br><textarea id=\"log\" rows=\"5\" cols=\"70\"></textarea><br><button type=\"button\" onclick=\"importLog()\">Import log</button><pre id=\"logresult\"></pre></div><script>async function importLog(){const r=await fetch('/api/logs/import',{method:'POST',headers:{'Content-Type':'text/plain'},body:document.getElementById('log').value});document.getElementById('logresult').textContent=await r.text();}</script>";
                format!("{form}<table><thead><tr><th>ID</th><th>Players</th><th>Winner</th><th>Score</th><th>Games</th></tr></thead><tbody>{rows}</tbody></table>")
            }
            ["logs", id] => {
                let lid: i64 = id.parse().map_err(|_| anyhow!("log_match_not_found: {id}"))?;
                let doc = self.log_match_detail(lid)?;
                let mut games = String::new();
                for g in doc["games"].as_array().cloned().unwrap_or_default() {
                    let casts = g["cast"].as_array().cloned().unwrap_or_default().iter().map(|c| format!("{} casts {}{}", c["player"].as_str().unwrap_or(""), c["spell"].as_str().unwrap_or(""), c["target"].as_str().map(|t| format!(" -> {t}")).unwrap_or_default())).collect::<Vec<_>>().join("; ");
                    let played = g["played"].as_array().cloned().unwrap_or_default().iter().map(|p| format!("{} plays {}", p["player"].as_str().unwrap_or(""), p["card"].as_str().unwrap_or(""))).collect::<Vec<_>>().join("; ");
                    games.push_str(&format!(
                        "<div class=\"card\"><h3>Game {n}</h3><p>Winner: <strong>{w}</strong></p><p>Mulligans: <code>{m}</code> · Keeps: <code>{k}</code></p><p>Lands: {p}</p><p>Casts: {c}</p></div>",
                        n = g["game_no"],
                        w = escape_html(g["winner"].as_str().unwrap_or("unknown")),
                        m = escape_html(&g["mulligans"].to_string()),
                        k = escape_html(&g["keeps"].to_string()),
                        p = escape_html(&played),
                        c = escape_html(&casts),
                    ));
                }
                format!(
                    "<div class=\"card\"><p>{players} · Winner: <strong>{winner}</strong> {score}</p><p>Source: <code>{source}</code> · SHA-256 <code>{sha}</code></p></div>{games}",
                    players = escape_html(&doc["players"].as_array().cloned().unwrap_or_default().iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(" vs ")),
                    winner = escape_html(doc["winner"].as_str().unwrap_or("")),
                    score = escape_html(doc["score"].as_str().unwrap_or("")),
                    source = escape_html(doc["source"].as_str().unwrap_or("")),
                    sha = escape_html(doc["source_sha256"].as_str().unwrap_or("")),
                    games = games,
                )
            }
            ["bot"] => {
                let form = "<div class=\"card\"><label for=\"verb\">Verb</label><input id=\"verb\" value=\"legal\"> <label for=\"args\">Arguments</label><input id=\"args\" value=\"Lightning Bolt\"> <button type=\"button\" onclick=\"runBot()\">Run</button><pre id=\"botout\"></pre></div><script>async function runBot(){const r=await fetch('/api/bot/command',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({verb:document.getElementById('verb').value,args:document.getElementById('args').value.split(/\\s+/).filter(Boolean)})});document.getElementById('botout').textContent=await r.text();}</script>";
                let verbs = BOT_VERBS.iter().map(|v| format!("<code>{v}</code>")).collect::<Vec<_>>().join(" ");
                format!("{form}<p>Verbs: {verbs}</p>")
            }
            ["admin"] => {
                let acts = self.admin_actions()?;
                let mut rows = String::new();
                for a in acts["actions"].as_array().cloned().unwrap_or_default() {
                    rows.push_str(&format!(
                        "<tr><td>{id}</td><td>{action}</td><td>{actor}</td><td><code>{payload}</code></td><td>{at}</td></tr>",
                        id = a["id"],
                        action = escape_html(a["action"].as_str().unwrap_or("")),
                        actor = escape_html(a["actor"].as_str().unwrap_or("")),
                        payload = escape_html(&a["payload"].to_string()),
                        at = escape_html(a["created_at"].as_str().unwrap_or("")),
                    ));
                }
                let form = "<div class=\"card\"><p>Local moderation panel. Admin token is required by the API via <code>x-admin-token</code>.</p><p><label for=\"token\">Admin token</label><input id=\"token\" value=\"pdt-admin-local\"></p><p><label for=\"season\">Season</label><input id=\"season\" value=\"44\"> <label for=\"card\">Card to ban</label><input id=\"card\" value=\"Lightning Bolt\"> <button type=\"button\" onclick=\"banCard()\">Ban card</button></p><pre id=\"adminout\"></pre></div><script>async function banCard(){const r=await fetch('/api/admin/ban',{method:'POST',headers:{'Content-Type':'application/json','x-admin-token':document.getElementById('token').value},body:JSON.stringify({season:document.getElementById('season').value,card:document.getElementById('card').value})});document.getElementById('adminout').textContent=await r.text();}</script>";
                format!("{form}<h2>Admin actions</h2><table><thead><tr><th>ID</th><th>Action</th><th>Actor</th><th>Payload</th><th>When</th></tr></thead><tbody>{rows}</tbody></table>")
            }
            _ => return Ok(None),
        };
        Ok(Some(self.page(&path_title(path), &html, path)))
    }

    fn render_rotation_changes(&self, season_ref: Option<&str>) -> Result<Option<String>> {
        let doc = self.rotation_changes(season_ref)?;
        let added = doc["added"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .map(|c| format!("{} ({})", c["name"].as_str().unwrap_or(""), c["because"].as_str().unwrap_or("")))
            .collect::<Vec<_>>()
            .join(", ");
        let removed = doc["removed"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .map(|c| format!("{} ({} -> {})", c["name"].as_str().unwrap_or(""), c["from"].as_str().unwrap_or(""), c["to"].as_str().unwrap_or("")))
            .collect::<Vec<_>>()
            .join(", ");
        let body = format!(
            "<div class=\"card\"><p>Season {code} changes from {prev}.</p><p><strong>Added:</strong> {added}</p><p><strong>Removed:</strong> {removed}</p></div>",
            code = escape_html(doc["code"].as_str().unwrap_or("")),
            prev = escape_html(doc["previous"]["code"].as_str().unwrap_or("base")),
            added = escape_html(&added),
            removed = escape_html(&removed),
        );
        let page_path = match season_ref {
            Some(id) => format!("/season/{id}/changes"),
            None => "/rotation/changes".to_string(),
        };
        Ok(Some(self.page("Rotation changes", &body, &page_path)))
    }
}

fn path_title(path: &str) -> &str {
    let trimmed = path.trim_matches('/');
    if trimmed.starts_with("deck/") {
        return "Deck";
    }
    if let Some(rest) = trimmed.strip_prefix("season/") {
        return if rest.ends_with("/changes") { "Rotation changes" } else { "Season" };
    }
    if trimmed.starts_with("league/") {
        return "Competition";
    }
    if trimmed.starts_with("archetype/") {
        return "Archetype";
    }
    if trimmed.starts_with("person/") {
        return "Person";
    }
    if trimmed.starts_with("logs/") {
        return "MTGO log match";
    }
    if trimmed.starts_with("formats/") {
        return "Format";
    }
    match trimmed {
        "" => "Penny Dreadful Magic",
        "seasons" => "Seasons",
        "rotation" => "Rotation",
        "rotation/changes" => "Rotation changes",
        "league" => "Leagues",
        "leaderboard" => "Leaderboard",
        "trophies" => "Trophies",
        "metagame" => "Metagame",
        "archetypes" => "Archetypes",
        "matchups" => "Matchup matrix",
        "people" => "People",
        "achievements" => "Achievements",
        "decks" => "Decks",
        "submit" => "Submit a deck",
        "search" => "Search",
        "formats" => "Formats",
        "logs" => "MTGO logs",
        "bot" => "Bot commands",
        "admin" => "Admin panel",
        _ => "Penny Dreadful",
    }
}

// ------------------------------------------------------------ MTGO log parser

#[derive(Debug, Default, Clone)]
struct ParsedGame {
    game_no: i64,
    winner: Option<String>,
    lines: Vec<String>,
    mulligans: BTreeMap<String, i64>,
    keeps: BTreeMap<String, i64>,
    played: Vec<(String, String)>,
    cast: Vec<(String, String, Option<String>)>,
}

#[derive(Debug, Default, Clone)]
struct ParsedMatchRaw {
    match_no: i64,
    players: Vec<String>,
    games: Vec<ParsedGame>,
    winner: Option<String>,
    score: Option<String>,
    tournament: Option<String>,
}

fn add_unique(list: &mut Vec<String>, name: &str) {
    if !name.is_empty() && !list.iter().any(|p| p == name) {
        list.push(name.to_string());
    }
}

fn parse_match_header(line: &str) -> Option<(i64, i64)> {
    if !line.starts_with("***** Match #") {
        return None;
    }
    let rest = line.strip_prefix("***** Match #")?;
    let (m, g) = rest.split_once(" Game #")?;
    let g = g.trim_end_matches("*****").trim();
    Some((m.trim().parse().ok()?, g.trim().parse().ok()?))
}

pub fn parse_mtgo_log(text: &str) -> Value {
    let mut matches: Vec<ParsedMatchRaw> = Vec::new();
    let mut current: Option<ParsedMatchRaw> = None;
    let mut pending_tournament: Option<String> = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some((mno, gno)) = parse_match_header(line) {
            let need_new = match &current {
                Some(c) => c.match_no != mno,
                None => true,
            };
            if need_new {
                if let Some(c) = current.take() {
                    matches.push(c);
                }
                current = Some(ParsedMatchRaw {
                    match_no: mno,
                    players: Vec::new(),
                    games: Vec::new(),
                    winner: None,
                    score: None,
                    tournament: pending_tournament.take(),
                });
            }
            let c = current.as_mut().expect("match exists");
            c.games.push(ParsedGame {
                game_no: gno,
                ..Default::default()
            });
            continue;
        }
        if let Some(t) = line.strip_prefix("Tournament:") {
            if let Some(c) = current.as_mut() {
                c.tournament = Some(t.trim().to_string());
            } else {
                pending_tournament = Some(t.trim().to_string());
            }
            continue;
        }
        let Some(m) = current.as_mut() else {
            continue;
        };
        let Some(game) = m.games.last_mut() else {
            continue;
        };
        game.lines.push(line.to_string());
        if let Some((player, _)) = line.split_once(" rolled ") {
            add_unique(&mut m.players, player.trim());
        } else if let Some(player) = line.strip_suffix(" chooses to play first.") {
            add_unique(&mut m.players, player.trim());
        } else if let Some((player, _rest)) = line.split_once(" mulligans to ") {
            add_unique(&mut m.players, player.trim());
            *game.mulligans.entry(player.trim().to_string()).or_default() += 1;
        } else if let Some((player, _rest)) = line.split_once(" keeps a hand of ") {
            add_unique(&mut m.players, player.trim());
            *game.keeps.entry(player.trim().to_string()).or_default() += 1;
        } else if let Some((player, rest)) = line.split_once(" plays ") {
            let card = rest.trim_end_matches('.').trim();
            add_unique(&mut m.players, player.trim());
            game.played.push((player.trim().to_string(), card.to_string()));
        } else if let Some((player, rest)) = line.split_once(" casts ") {
            let rest = rest.trim_end_matches('.').trim();
            add_unique(&mut m.players, player.trim());
            if let Some((spell, target)) = rest.split_once(" targeting ") {
                add_unique(&mut m.players, target.trim());
                game.cast.push((
                    player.trim().to_string(),
                    spell.trim().to_string(),
                    Some(target.trim().to_string()),
                ));
            } else {
                game.cast.push((
                    player.trim().to_string(),
                    rest.to_string(),
                    None,
                ));
            }
        } else if let Some(winner) = line.strip_suffix(" wins the game.") {
            add_unique(&mut m.players, winner.trim());
            game.winner = Some(winner.trim().to_string());
        } else if let Some((winner, score)) = line.split_once(" has won the match ") {
            add_unique(&mut m.players, winner.trim());
            m.winner = Some(winner.trim().to_string());
            m.score = Some(score.trim_end_matches('.').trim().to_string());
        }
    }
    if let Some(c) = current.take() {
        matches.push(c);
    }
    let mut out_matches = Vec::new();
    let mut total_games = 0i64;
    let mut all_players: BTreeSet<String> = BTreeSet::new();
    let mut game_wins: BTreeMap<String, i64> = BTreeMap::new();
    let mut match_wins: BTreeMap<String, i64> = BTreeMap::new();
    let mut cards_cast: BTreeMap<String, i64> = BTreeMap::new();
    let mut lands_played: BTreeMap<String, i64> = BTreeMap::new();
    let mut mulligans_total: BTreeMap<String, i64> = BTreeMap::new();
    for m in matches {
        for p in &m.players {
            all_players.insert(p.clone());
        }
        if let Some(w) = &m.winner {
            *match_wins.entry(w.clone()).or_default() += 1;
        }
        let mut games_json = Vec::new();
        for g in &m.games {
            total_games += 1;
            if let Some(w) = &g.winner {
                *game_wins.entry(w.clone()).or_default() += 1;
            }
            for (_, spell, _) in &g.cast {
                *cards_cast.entry(spell.clone()).or_default() += 1;
            }
            for (_, card) in &g.played {
                *lands_played.entry(card.clone()).or_default() += 1;
            }
            for (p, n) in &g.mulligans {
                *mulligans_total.entry(p.clone()).or_default() += n;
            }
            let played: Vec<Value> = g
                .played
                .iter()
                .map(|(p, c)| json!({"player": p, "card": c}))
                .collect();
            let cast: Vec<Value> = g
                .cast
                .iter()
                .map(|(p, s, t)| json!({"player": p, "spell": s, "target": t}))
                .collect();
            games_json.push(json!({
                "game_no": g.game_no,
                "winner": g.winner,
                "mulligans": g.mulligans,
                "keeps": g.keeps,
                "played": played,
                "cast": cast,
                "log": g.lines,
            }));
        }
        out_matches.push(json!({
            "match_no": m.match_no,
            "players": m.players,
            "games": games_json,
            "winner": m.winner,
            "score": m.score,
            "tournament": m.tournament,
        }));
    }
    json!({
        "matches": out_matches,
        "stats": {
            "matches": out_matches.len(),
            "games": total_games,
            "players": all_players.into_iter().collect::<Vec<_>>(),
            "match_wins": match_wins,
            "game_wins": game_wins,
            "cards_cast": cards_cast,
            "lands_played": lands_played,
            "mulligans": mulligans_total,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> (tempfile::TempDir, App) {
        let dir = tempfile::tempdir().unwrap();
        let app = App::open(dir.path(), ADMIN_DEFAULT_TOKEN).unwrap();
        (dir, app)
    }

    #[test]
    fn fixture_hashes_and_provenance_recorded() {
        let (dir, _app) = app();
        let prov = fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap();
        for (name, sha, _) in fixture_hashes() {
            if name.ends_with("mtgo-fixture.log") {
                assert!(prov.contains(&sha), "log fixture provenance missing {sha}");
            } else {
                assert!(
                    prov.contains(&format!("embedded:{name}")) && prov.contains(&sha),
                    "provenance missing {name}"
                );
            }
        }
    }

    #[test]
    fn seasons_rotation_and_legal_derivation() {
        let (_dir, app) = app();
        let seasons = app.seasons().unwrap();
        assert_eq!(seasons.len(), 6);
        assert_eq!(seasons[0].code, "TLA");
        let current = app.current_season_for("2026-12-22").unwrap();
        assert_eq!(current.code, "TRK");
        let detail = app.season_detail("42").unwrap();
        assert_eq!(detail["season"]["code"], "SOS");
        let legal = &detail["legal"];
        let names: Vec<&str> = legal["cards"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|c| c["name"].as_str())
            .collect();
        assert!(names.contains(&"Lightning Bolt"));
        assert!(!names.contains(&"Duress"), "Duress banned in SOS");
        assert!(!names.contains(&"Brainstorm"), "Brainstorm not in SOS pool");
        let lb = app.card_status("42", "Lightning Bolt").unwrap();
        assert_eq!(lb["legal"], json!(true));
        assert_eq!(lb["because"], json!("printing:FDN"));
        let duress = app.card_status("42", "Duress").unwrap();
        assert_eq!(duress["legal"], json!(false));
        assert_eq!(duress["because"], json!("banned"));
        let bs41 = app.card_status("41", "Brainstorm").unwrap();
        assert_eq!(bs41["legal"], json!(true));
        assert_eq!(bs41["because"], json!("addition"));
        let bolt41 = app.card_status("41", "Lightning Bolt").unwrap();
        assert_eq!(bolt41["legal"], json!(false));
    }

    #[test]
    fn legal_hash_is_deterministic_and_changes_with_ban() {
        let (_dir, mut app) = app();
        let before = app.season_detail("44").unwrap()["legal"]["hash"]
            .as_str()
            .unwrap()
            .to_string();
        let again = app.season_detail("44").unwrap()["legal"]["hash"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(before, again);
        assert_eq!(before.len(), 64);
        app.admin_ban("44", "Lightning Bolt", "test-admin").unwrap();
        let after = app.season_detail("44").unwrap()["legal"]["hash"]
            .as_str()
            .unwrap()
            .to_string();
        assert_ne!(before, after);
        let status = app.card_status("44", "Lightning Bolt").unwrap();
        assert_eq!(status["legal"], json!(false));
        assert_eq!(status["because"], json!("banned"));
    }

    #[test]
    fn card_history_spans_seasons() {
        let (_dir, app) = app();
        let hist = app.card_history("Brainstorm").unwrap();
        let rows = hist["seasons"].as_array().unwrap();
        assert_eq!(rows.len(), 6);
        assert_eq!(rows[0]["legal"], json!(true));
        assert_eq!(rows[0]["because"], json!("addition"));
        assert_eq!(rows[2]["legal"], json!(false)); // SOS has no addition
        assert_eq!(rows[3]["legal"], json!(true));
        assert!(hist["changes"].as_i64().unwrap() >= 2);
        let unknown = app.card_history("Definitely Not A Card");
        assert!(unknown.is_err());
    }

    #[test]
    fn rotation_endpoint_reports_current_and_next() {
        let (_dir, app) = app();
        let rot = app.rotation(Some("2026-12-22")).unwrap();
        assert_eq!(rot["current"]["code"], json!("TRK"));
        assert_eq!(rot["next"]["code"], json!("NAU"));
        assert_eq!(rot["next_rotation"], json!("2027-02-05"));
        assert_eq!(rot["days_until_next"], json!(45));
        let changes = app.rotation_changes(None).unwrap();
        assert_eq!(changes["code"], json!("TRK"));
        assert!(changes["added"].as_array().unwrap().iter().any(|c| c["name"] == "Lightning Bolt"));
    }

    #[test]
    fn league_trophy_and_leaderboard_scoring() {
        let (_dir, app) = app();
        let comp = app.competition_detail(1).unwrap();
        let entries = comp["entries"].as_array().unwrap();
        let jake = entries.iter().find(|e| e["person"] == "JakeAlmighty").unwrap();
        assert_eq!(jake["wins"], json!(5));
        assert_eq!(jake["losses"], json!(0));
        assert_eq!(jake["points"], json!(15));
        assert_eq!(jake["trophy"], json!(true));
        let mana = entries.iter().find(|e| e["person"] == "ManaDork").unwrap();
        assert_eq!(mana["wins"], json!(2));
        assert_eq!(mana["losses"], json!(3));
        assert_eq!(mana["points"], json!(6));
        assert_eq!(mana["trophy"], json!(false));
        let lb = app.leaderboard(None, None).unwrap();
        let rows = lb["rows"].as_array().unwrap();
        assert_eq!(rows[0]["person"], json!("JakeAlmighty"));
        assert_eq!(rows[0]["trophies"], json!(1));
        let trophies = app.trophies(None, None, None).unwrap();
        assert_eq!(trophies["count"], json!(1));
        assert_eq!(trophies["entries"][0]["person"], json!("JakeAlmighty"));
        assert_eq!(trophies["entries"][0]["record"], json!("5-0"));
        // Tournament match records are separate from league entries.
        let tour = app.competition_detail(2).unwrap();
        assert_eq!(tour["entries"].as_array().unwrap().len(), 4);
    }

    #[test]
    fn metagame_archetype_classification_and_matchups() {
        let (_dir, app) = app();
        let meta = app.metagame(None).unwrap();
        assert_eq!(meta["decks_total"], json!(9));
        let archs = meta["archetypes"].as_array().unwrap();
        let black = archs.iter().find(|a| a["id"] == "mono-black-control").unwrap();
        assert_eq!(black["decks"], json!(4));
        assert_eq!(black["share"], json!(0.4444));
        let mu = app.matchups(None).unwrap();
        let cell = &mu["matrix"]["mono-black-control"]["red-burn"];
        assert_eq!(cell["wins"], json!(6));
        assert_eq!(cell["losses"], json!(0));
        assert_eq!(cell["win_rate"], json!(1.0));
        let blue = &mu["matrix"]["blue-control"]["mono-black-control"];
        assert_eq!(blue["wins"], json!(2));
        assert_eq!(blue["losses"], json!(2));
        // Classification by key cards: red deck, black deck, unknown deck.
        let red = vec!["Mountain".to_string(), "Shock".to_string(), "Lightning Bolt".to_string()];
        assert_eq!(app.classify_cards(&red).unwrap(), Some("red-burn".to_string()));
        let unknown = vec!["Forest".to_string(), "Llanowar Elves".to_string()];
        assert_eq!(app.classify_cards(&unknown).unwrap(), None);
        let one_key = vec!["Mountain".to_string()];
        assert_eq!(app.classify_cards(&one_key).unwrap(), None);
    }

    #[test]
    fn player_pages_and_achievements() {
        let (_dir, app) = app();
        let jake = app.person_detail("JakeAlmighty").unwrap();
        assert_eq!(jake["record"]["wins"], json!(7));
        assert_eq!(jake["trophies"].as_array().unwrap().len(), 1);
        let unlocked: Vec<&str> = jake["achievements"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|a| a["unlocked"] == json!(true))
            .filter_map(|a| a["key"].as_str())
            .collect();
        assert!(unlocked.contains(&"trophy_winner"));
        assert!(unlocked.contains(&"five_win_league"));
        assert!(unlocked.contains(&"black_mage"));
        assert!(unlocked.contains(&"veteran"));
        let rookie = app.person_detail("pdt_rookie").unwrap();
        let rookie_keys: Vec<&str> = rookie["achievements"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|a| a["unlocked"] == json!(true))
            .filter_map(|a| a["key"].as_str())
            .collect();
        assert!(rookie_keys.contains(&"league_entries"));
        assert!(rookie_keys.contains(&"red_mage"));
        assert!(rookie_keys.contains(&"veteran"));
        let aggs = app.achievements(None).unwrap();
        let defs = aggs["definitions"].as_array().unwrap();
        assert_eq!(defs.len(), 8);
        let trophy_def = defs.iter().find(|d| d["key"] == "trophy_winner").unwrap();
        assert_eq!(trophy_def["unlocked_by"], json!(1));
        assert!(app.person_detail("NoSuchPerson").is_err());
    }

    #[test]
    fn deck_submission_voting_comments_and_deletes() {
        let (dir, mut app) = app();
        let deck = app
            .submit_deck(
                "NewPlayer",
                "Fresh Monoblack",
                &["Swamp".into(), "Duress".into(), "Hymn to Tourach".into()],
                Some(1),
                None,
            )
            .unwrap();
        let id = deck["id"].as_i64().unwrap();
        assert_eq!(deck["archetype_id"], json!("mono-black-control"));
        assert_eq!(deck["person"], json!("NewPlayer"));
        let voted = app.vote_deck(id, "Voter").unwrap();
        assert_eq!(voted["votes"], json!(1));
        let voted2 = app.vote_deck(id, "Voter2").unwrap();
        assert_eq!(voted2["votes"], json!(2));
        let c = app.add_comment(id, "Commenter", "Great deck!").unwrap();
        assert!(c["id"].as_i64().is_some());
        assert_eq!(app.deck_detail(id).unwrap()["comments"].as_array().unwrap().len(), 1);
        let cid = c["id"].as_i64().unwrap();
        let del = app.delete_comment(cid).unwrap();
        assert_eq!(del["deleted"], json!(true));
        assert_eq!(app.deck_detail(id).unwrap()["comments"].as_array().unwrap().len(), 0);
        // Unclassified and validation errors.
        let weird = app.submit_deck("NewPlayer", "Unknown", &["Forest".into()], None, None).unwrap();
        assert_eq!(weird["archetype_id"], json!(null));
        assert!(app.submit_deck("", "Bad", &["Swamp".into()], None, None).is_err());
        assert!(app.submit_deck("X", "Bad", &[], None, None).is_err());
        assert!(dir.path().join("port.sqlite3").exists());
    }

    #[test]
    fn mtgo_log_fixture_analysis_exact() {
        let log = std::str::from_utf8(FIXTURE_LOG).unwrap();
        let parsed = parse_mtgo_log(log);
        let matches = parsed["matches"].as_array().unwrap();
        assert_eq!(matches.len(), 1);
        let m = &matches[0];
        assert_eq!(m["match_no"], json!(1));
        assert_eq!(m["winner"], json!("JakeAlmighty"));
        assert_eq!(m["score"], json!("2-1"));
        let players: Vec<&str> = m["players"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|p| p.as_str())
            .collect();
        assert_eq!(players, vec!["JakeAlmighty", "ManaDork"]);
        let games = m["games"].as_array().unwrap();
        assert_eq!(games.len(), 3);
        assert_eq!(games[0]["winner"], json!("ManaDork"));
        assert_eq!(games[1]["winner"], json!("JakeAlmighty"));
        assert_eq!(games[2]["winner"], json!("JakeAlmighty"));
        let stats = &parsed["stats"];
        assert_eq!(stats["matches"], json!(1));
        assert_eq!(stats["games"], json!(3));
        assert_eq!(stats["game_wins"]["JakeAlmighty"], json!(2));
        assert_eq!(stats["game_wins"]["ManaDork"], json!(1));
        assert_eq!(stats["cards_cast"]["Lightning Bolt"], json!(3));
        assert_eq!(stats["cards_cast"]["Duress"], json!(2));
        assert_eq!(stats["cards_cast"]["Hymn to Tourach"], json!(1));
        assert_eq!(stats["cards_cast"]["Shock"], json!(1));
        assert_eq!(stats["lands_played"]["Swamp"], json!(3));
        assert_eq!(stats["lands_played"]["Mountain"], json!(3));
        assert_eq!(stats["mulligans"]["JakeAlmighty"], json!(2));
    }

    #[test]
    fn mtgo_log_import_idempotent_with_provenance_and_player_stats() {
        let (dir, mut app) = app();
        let logs = app.log_matches().unwrap();
        assert_eq!(logs["count"], json!(1));
        let m = &logs["matches"][0];
        assert_eq!(m["winner"], json!("JakeAlmighty"));
        let sha = sha256_hex(FIXTURE_LOG);
        assert_eq!(m["source_sha256"], json!(sha));
        let prov = fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap();
        assert!(prov.contains(&sha));
        let log = std::str::from_utf8(FIXTURE_LOG).unwrap();
        let dup = app.import_log_text(log, "embedded:fixtures/mtgo-fixture.log").unwrap();
        assert_eq!(dup["duplicate"], json!(true));
        assert_eq!(dup["inserted"], json!(0));
        let stats = app.log_stats().unwrap();
        assert_eq!(stats["games"], json!(3));
        let player = app.log_player("JakeAlmighty").unwrap();
        assert_eq!(player["game_wins"], json!(2));
        assert_eq!(player["mulligans"], json!(2));
        assert_eq!(player["cards_cast"]["Lightning Bolt"], json!(2));
        let detail = app.log_match_detail(1).unwrap();
        assert_eq!(detail["games"].as_array().unwrap().len(), 3);
        let extra = "***** Match #2 Game #1 *****\nAlice rolled 12.\nBob rolled 4.\nAlice plays Island.\nAlice casts Brainstorm.\nAlice wins the game.\nAlice has won the match 1-0.\n";
        let imp = app.import_log_text(extra, "test:extra").unwrap();
        assert_eq!(imp["inserted"], json!(1));
        assert_eq!(imp["stats"]["matches"], json!(1));
    }

    #[test]
    fn bot_verbs_and_pages() {
        let (_dir, mut app) = app();
        assert!(BOT_VERBS.len() >= 40);
        let legal = app.bot_command("legal", &["Lightning Bolt".into()]).unwrap();
        assert!(legal["response"].as_str().unwrap().contains("legal"));
        let illegal = app.bot_command("legal", &["Hymn to Tourach".into()]).unwrap();
        assert!(illegal["response"].as_str().unwrap().contains("not legal"));
        let rot = app.bot_command("rotation", &[]).unwrap();
        assert!(rot["response"].as_str().unwrap().contains("TRK"));
        let hist = app.bot_command("history", &["Brainstorm".into()]).unwrap();
        assert!(hist["response"].as_str().unwrap().contains("SOS-"));
        let who = app.bot_command("whois", &["JakeAlmighty".into()]).unwrap();
        assert!(who["response"].as_str().unwrap().contains("trophies"));
        let explain = app.bot_command("explain", &["trophy".into()]).unwrap();
        assert!(explain["response"].as_str().unwrap().contains("5-0"));
        let rc = app.bot_command("randomcard", &["0".into()]).unwrap();
        assert!(!rc["response"].as_str().unwrap().is_empty());
        let rd = app.bot_command("randomdeck", &["0".into()]).unwrap();
        assert!(!rd["response"].as_str().unwrap().is_empty());
        let odds = app.bot_command("odds", &["7".into(), "3".into()]).unwrap();
        assert!(odds["response"].as_str().unwrap().contains("70.0%"));
        let swiss = app.bot_command("swiss", &["A".into(), "B".into(), "C".into()]).unwrap();
        assert!(swiss["response"].as_str().unwrap().contains("BYE"));
        let status = app.bot_command("status", &[]).unwrap();
        assert!(status["response"].as_str().unwrap().contains("seasons"));
        let price = app.bot_command("price", &["Lightning Bolt".into()]).unwrap();
        assert!(price["response"].as_str().unwrap().contains("no data invented"));
        assert!(app.bot_command("not_a_verb", &[]).is_err());
        assert_eq!(app.bot_verbs()["count"].as_u64().unwrap() as usize, BOT_VERBS.len());
    }

    #[test]
    fn search_formats_and_admin_moderation() {
        let (_dir, mut app) = app();
        let s = app.search("bolt").unwrap();
        assert!(s["results"]["cards"].as_array().unwrap().iter().any(|c| c["name"] == "Lightning Bolt"));
        assert!(app.search("   ").is_err());
        let fmt = app.format_detail("penny-dreadful").unwrap();
        assert_eq!(fmt["id"], json!("penny-dreadful"));
        assert_eq!(fmt["current_season"]["code"], json!("TRK"));
        assert!(fmt["cards"].as_array().unwrap().iter().any(|c| c["name"] == "Brainstorm"));
        assert!(app.format_detail("vintage").is_err());
        // Moderation: ban, retire, delete comment.
        let banned = app.admin_ban("44", "Lightning Bolt", "mod").unwrap();
        assert!(banned["hash"].as_str().is_some());
        let retired = app.admin_retire_deck(1, "mod").unwrap();
        assert_eq!(retired["status"], json!("retired"));
        let deck = app.submit_deck("ModTarget", "Target", &["Swamp".into(), "Duress".into(), "Hymn to Tourach".into()], None, None).unwrap();
        let did = deck["id"].as_i64().unwrap();
        let c = app.add_comment(did, "p", "spam").unwrap();
        let cid = c["id"].as_i64().unwrap();
        let del = app.admin_delete_comment(cid, "mod").unwrap();
        assert_eq!(del["deleted"], json!(true));
        let actions = app.admin_actions().unwrap();
        assert!(actions["count"].as_i64().unwrap() >= 3);
        assert!(app.admin_ban("44", "No Such Card", "mod").is_err());
    }

    #[test]
    fn import_legality_and_export_roundtrip() {
        let (dir, mut app) = app();
        let snapshot = json!({"season_id": 44, "bans": ["Brainstorm"], "additions": []});
        let imp = app.import_snapshot(&snapshot.to_string(), "test:legality").unwrap();
        assert_eq!(imp["imported"], json!(true));
        assert_eq!(imp["kind"], json!("legality-snapshot"));
        let status = app.card_status("44", "Brainstorm").unwrap();
        assert_eq!(status["legal"], json!(false));
        assert_eq!(status["because"], json!("banned"));
        let prov = fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap();
        assert!(prov.contains(&imp["sha256"].as_str().unwrap().to_string()));
        let exported = app.export_state().unwrap();
        assert_eq!(exported["port"], json!(PORT_ID));
        assert_eq!(exported["seasons"].as_array().unwrap().len(), 6);
        let roundtrip = app.import_snapshot(&exported.to_string(), "test:export").unwrap();
        assert_eq!(roundtrip["kind"], json!("state-snapshot"));
        assert!(app.import_snapshot("{}", "test:bad").is_err());
    }

    #[test]
    fn ui_pages_render_core_routes() {
        let (_dir, app) = app();
        let q = HashMap::new();
        for path in [
            "/", "/seasons", "/season/44", "/rotation", "/rotation/changes", "/league", "/league/1",
            "/leaderboard", "/trophies", "/metagame", "/archetypes", "/archetype/red-burn",
            "/matchups", "/people", "/person/JakeAlmighty", "/achievements", "/decks", "/deck/1",
            "/submit", "/search", "/formats", "/formats/penny-dreadful", "/logs", "/logs/1", "/bot",
            "/admin",
        ] {
            let html = app.render_page(path, &q).unwrap();
            assert!(html.is_some(), "missing page {path}");
            let html = html.unwrap();
            assert!(html.contains("<html") && html.contains("/static/app.css"), "bad page {path}");
        }
        let mut sq = HashMap::new();
        sq.insert("q".to_string(), "bolt".to_string());
        let s = app.render_page("/search", &sq).unwrap().unwrap();
        assert!(s.contains("Lightning Bolt"));
        assert!(app.render_page("/no-such-page", &q).unwrap().is_none());
    }

    #[test]
    fn ui_shell_home_sections_and_controls() {
        let (_dir, app) = app();
        let q = HashMap::new();
        let home = app.render_page("/", &q).unwrap().unwrap();
        for marker in [
            r#"class="sidebar""#,
            r#"aria-label="Primary""#,
            r#"class="banner""#,
            r#"class="banner-search""#,
            r#"placeholder="Search""#,
            r#"class="hero""#,
            r#"id="theme-toggle""#,
            r#"id="nav-toggle""#,
            r#"/static/app.js"#,
            r#"class="site-footer""#,
            r#"class="intro-card""#,
            r#"onclick="dismissIntro(event)""#,
            "Don't show me this again",
            r#"class="mana-bar""#,
            "Recent Top League Decks",
            "Latest Tournament Top 8",
            "Latest Decks",
            "Top Cards",
            "League &amp; Tournaments",
            "Recent Activity",
            "Community Stats",
            "Season 44",
            "Mono Black Control",
            "JakeAlmighty",
            "Duress",
        ] {
            assert!(home.contains(marker), "home missing marker: {marker}");
        }
        for href in [
            "/seasons", "/decks", "/archetypes", "/people", "/matchups", "/rotation",
            "/formats", "/logs", "/search", "/bot", "/achievements", "/admin",
            "/submit", "/leaderboard", "/trophies", "/league",
        ] {
            assert!(home.contains(&format!(r#"href="{href}""#)), "home missing link: {href}");
        }
        let meta = app.render_page("/metagame", &q).unwrap().unwrap();
        assert!(meta.contains(r#"class="archetype-grid""#), "metagame grid missing");
        assert!(meta.contains(r#"class="archetype-card""#), "metagame card missing");
        assert!(meta.contains(r#"class="mana-bar""#), "metagame colour bar missing");
        assert!(meta.contains(r#"href="/archetype/mono-black-control""#), "archetype link missing");
        let decks = app.render_page("/decks", &q).unwrap().unwrap();
        assert!(decks.contains("Submit a deck"), "decks submit link missing");
        assert!(decks.contains("Mono Black Control"), "decks rows missing");
        let admin = app.render_page("/admin", &q).unwrap().unwrap();
        assert!(admin.contains(r#"class="site-footer""#), "shared footer missing on inner page");
        assert!(admin.contains(r#"aria-current="page""#), "active nav state missing");
    }
}
