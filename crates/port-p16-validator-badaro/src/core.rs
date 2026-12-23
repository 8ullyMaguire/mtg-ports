//! P16 — clean-room Badaro deck validator parity core.
//!
//! Static nostalgia format lists (sets, bans, restrictions, deck rules) and a
//! decklist parser/validator live in SQLite under `--data-dir`. Format and card
//! data arrive only from the embedded fixtures or hashed user imports.

use crate::PortErr;
use anyhow::Result as AnyResult;
use port_core::{health_payload, record_provenance, sha256_hex, VERSION};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;

pub const PORT_ID: &str = "p16-validator-badaro";
pub const FIXTURE_FORMATS: &str = include_str!("../fixtures/formats.json");
pub const FIXTURE_CARDS: &str = include_str!("../fixtures/cards.jsonl");
const MIGRATION_INIT: &str = include_str!("../migrations/0001_init.sql");

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FormatRules {
    #[serde(default = "default_min_maindeck")]
    pub min_maindeck: i64,
    #[serde(default = "default_max_maindeck")]
    pub max_maindeck: i64,
    #[serde(default = "default_max_copies")]
    pub max_copies: i64,
    #[serde(default = "default_max_sideboard")]
    pub max_sideboard: i64,
    #[serde(default)]
    pub singleton: bool,
    #[serde(default = "default_true")]
    pub basic_land_exempt: bool,
}

fn default_min_maindeck() -> i64 { 60 }
fn default_max_maindeck() -> i64 { 2000 }
fn default_max_copies() -> i64 { 4 }
fn default_max_sideboard() -> i64 { 15 }
fn default_true() -> bool { true }

impl Default for FormatRules {
    fn default() -> Self {
        Self {
            min_maindeck: 60,
            max_maindeck: 2000,
            max_copies: 4,
            max_sideboard: 15,
            singleton: false,
            basic_land_exempt: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FormatDef {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub sets: Vec<String>,
    #[serde(default)]
    pub banned: Vec<String>,
    #[serde(default)]
    pub restricted: Vec<String>,
    #[serde(default)]
    pub rules: FormatRules,
    #[serde(default)]
    pub source: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct CardRow {
    name: String,
    #[serde(alias = "set_code")]
    set: String,
    #[serde(default)]
    collector_number: String,
    #[serde(default = "default_rarity")]
    rarity: String,
    #[serde(default)]
    type_line: String,
}

fn default_rarity() -> String { "common".to_string() }

#[derive(Clone, Debug, PartialEq)]
pub struct DeckLine {
    pub quantity: i64,
    pub name: String,
    pub set: Option<String>,
    pub line: usize,
}

#[derive(Clone, Debug, Default)]
pub struct ParsedDeck {
    pub main: Vec<DeckLine>,
    pub side: Vec<DeckLine>,
    pub commander: Vec<DeckLine>,
}

impl ParsedDeck {
    fn main_count(&self) -> i64 { self.main.iter().map(|l| l.quantity).sum() }
    fn side_count(&self) -> i64 { self.side.iter().map(|l| l.quantity).sum() }
    fn commander_count(&self) -> i64 { self.commander.iter().map(|l| l.quantity).sum() }
}

pub fn open_store(data_dir: &Path) -> AnyResult<Connection> {
    let conn = port_core::open_db(data_dir, &[("0001_init", MIGRATION_INIT)])?;
    seed_fixtures(&conn, data_dir)?;
    Ok(conn)
}

fn seed_fixtures(conn: &Connection, data_dir: &Path) -> AnyResult<()> {
    let formats_count: i64 = conn.query_row("SELECT COUNT(*) FROM formats", [], |r| r.get(0))?;
    if formats_count == 0 {
        let defs = parse_format_definitions(FIXTURE_FORMATS)
            .map_err(|e| anyhow::anyhow!(e.message.clone()))?;
        let hash = sha256_hex(FIXTURE_FORMATS.as_bytes());
        let tx = conn.unchecked_transaction()?;
        for def in &defs {
            upsert_format(&tx, def, "embedded:fixtures/formats.json", &hash)
                .map_err(|e| anyhow::anyhow!(e.message.clone()))?;
        }
        tx.commit()?;
        record_provenance(
            data_dir,
            "embedded:fixtures/formats.json",
            &hash,
            FIXTURE_FORMATS.len(),
        )?;
    }
    let cards_count: i64 = conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))?;
    if cards_count == 0 {
        let hash = sha256_hex(FIXTURE_CARDS.as_bytes());
        let rows = parse_cards_text(FIXTURE_CARDS)
            .map_err(|e| anyhow::anyhow!(e.message.clone()))?;
        let tx = conn.unchecked_transaction()?;
        for card in &rows {
            upsert_card(&tx, card).map_err(|e| anyhow::anyhow!(e.message.clone()))?;
        }
        tx.commit()?;
        record_provenance(data_dir, "embedded:fixtures/cards.jsonl", &hash, FIXTURE_CARDS.len())?;
    }
    Ok(())
}

pub fn healthz_payload(conn: &Connection, data_dir: &Path, ui_assets: usize) -> Value {
    let formats: i64 = conn.query_row("SELECT COUNT(*) FROM formats", [], |r| r.get(0)).unwrap_or(0);
    let cards: i64 = conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0)).unwrap_or(0);
    let provenance = provenance_records(data_dir)
        .ok()
        .and_then(|v| v["count"].as_i64())
        .unwrap_or(0);
    health_payload(
        PORT_ID,
        json!({
            "formats": formats,
            "cards": cards,
            "provenance_records": provenance,
            "ui_assets": ui_assets,
            "shared_ui_assets": port_ui::asset_count(),
            "version_banner": VERSION,
            "api": "/api"
        }),
    )
}

// ---------------------------------------------------------------------------
// Format definitions
// ---------------------------------------------------------------------------

fn normalize_format(mut def: FormatDef) -> Result<FormatDef, PortErr> {
    def.id = def.id.trim().to_ascii_lowercase();
    if def.id.is_empty()
        || !def.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(PortErr::bad_code("bad_format_definition", "format id must be non-empty [a-z0-9_-]"));
    }
    if def.name.trim().is_empty() {
        def.name = def.id.clone();
    } else {
        def.name = def.name.trim().to_string();
    }
    def.description = def.description.trim().to_string();
    def.source = def.source.trim().to_string();
    let mut sets = Vec::new();
    for s in def.sets.iter() {
        let code = s.trim().to_ascii_uppercase();
        if !code.is_empty() && !sets.iter().any(|x: &String| x.eq_ignore_ascii_case(&code)) {
            sets.push(code);
        }
    }
    if sets.is_empty() {
        return Err(PortErr::bad_code("bad_format_definition", format!("format '{}' has no sets", def.id)));
    }
    def.sets = sets;
    let mut banned = Vec::new();
    for b in def.banned.iter() {
        let name = b.trim();
        if !name.is_empty() && !banned.iter().any(|x: &String| x.eq_ignore_ascii_case(name)) {
            banned.push(name.to_string());
        }
    }
    def.banned = banned;
    let mut restricted = Vec::new();
    for r in def.restricted.iter() {
        let name = r.trim();
        if !name.is_empty() && !restricted.iter().any(|x: &String| x.eq_ignore_ascii_case(name)) {
            restricted.push(name.to_string());
        }
    }
    def.restricted = restricted;
    if def.rules.min_maindeck < 0 || def.rules.max_copies < 1 || def.rules.max_sideboard < 0 {
        return Err(PortErr::bad_code("bad_format_definition", "invalid format deck rules"));
    }
    Ok(def)
}

pub fn parse_format_definitions(text: &str) -> Result<Vec<FormatDef>, PortErr> {
    let value: Value = serde_json::from_str(text)
        .map_err(|e| PortErr::bad_code("bad_format_definition", format!("invalid format json: {e}")))?;
    let list: Vec<Value> = match &value {
        Value::Array(a) => a.clone(),
        Value::Object(m) => {
            if let Some(Value::Array(a)) = m.get("formats") {
                a.clone()
            } else {
                vec![value.clone()]
            }
        }
        _ => return Err(PortErr::bad_code("bad_format_definition", "format definition must be an object or array")),
    };
    if list.is_empty() {
        return Err(PortErr::bad_code("bad_format_definition", "no format definitions supplied"));
    }
    let mut out = Vec::new();
    for v in list {
        let def: FormatDef = serde_json::from_value(v)
            .map_err(|e| PortErr::bad_code("bad_format_definition", format!("invalid format definition: {e}")))?;
        out.push(normalize_format(def)?);
    }
    Ok(out)
}

fn upsert_format(conn: &Connection, def: &FormatDef, source: &str, sha256: &str) -> Result<(), PortErr> {
    let sets_json = serde_json::to_string(&def.sets)?;
    let banned_json = serde_json::to_string(&def.banned)?;
    let restricted_json = serde_json::to_string(&def.restricted)?;
    let rules_json = serde_json::to_string(&def.rules)?;
    let src = if def.source.is_empty() { source.to_string() } else { format!("{}; {}", source, def.source) };
    conn.execute(
        "INSERT INTO formats (id, name, description, sets_json, banned_json, restricted_json, rules_json, source, sha256)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(id) DO UPDATE SET
            name=excluded.name, description=excluded.description, sets_json=excluded.sets_json,
            banned_json=excluded.banned_json, restricted_json=excluded.restricted_json,
            rules_json=excluded.rules_json, source=excluded.source, sha256=excluded.sha256",
        params![def.id, def.name, def.description, sets_json, banned_json, restricted_json, rules_json, src, sha256],
    )?;
    Ok(())
}

fn row_to_format(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let sets_json: String = row.get(3)?;
    let banned_json: String = row.get(4)?;
    let restricted_json: String = row.get(5)?;
    let rules_json: String = row.get(6)?;
    let sets: Value = serde_json::from_str(&sets_json).unwrap_or_else(|_| json!([]));
    let banned: Value = serde_json::from_str(&banned_json).unwrap_or_else(|_| json!([]));
    let restricted: Value = serde_json::from_str(&restricted_json).unwrap_or_else(|_| json!([]));
    let rules: Value = serde_json::from_str(&rules_json).unwrap_or_else(|_| json!({}));
    Ok(json!({
        "id": row.get::<_, String>(0)?,
        "name": row.get::<_, String>(1)?,
        "description": row.get::<_, String>(2)?,
        "sets": sets,
        "sets_count": sets.as_array().map(|a| a.len()).unwrap_or(0),
        "banned": banned,
        "banned_count": banned.as_array().map(|a| a.len()).unwrap_or(0),
        "restricted": restricted,
        "restricted_count": restricted.as_array().map(|a| a.len()).unwrap_or(0),
        "rules": rules,
        "source": row.get::<_, String>(7)?,
        "sha256": row.get::<_, String>(8)?,
        "created_at": row.get::<_, String>(9)?
    }))
}

const FORMAT_SELECT: &str = "SELECT id, name, description, sets_json, banned_json, restricted_json, rules_json, source, sha256, created_at FROM formats";

pub fn formats_list(conn: &Connection) -> Result<Value, PortErr> {
    let mut stmt = conn.prepare(&format!("{FORMAT_SELECT} ORDER BY id"))?;
    let rows: Vec<Value> = stmt
        .query_map([], |r| row_to_format(r))?
        .collect::<Result<Vec<_>, _>>()?;
    let count = rows.len();
    Ok(json!({"count": count, "formats": rows}))
}

pub fn format_show(conn: &Connection, id: &str) -> Result<Value, PortErr> {
    let mut stmt = conn.prepare(&format!("{FORMAT_SELECT} WHERE lower(id)=lower(?1)"))?;
    let mut rows = stmt.query_map([id], |r| row_to_format(r))?;
    match rows.next() {
        Some(Ok(v)) => Ok(v),
        Some(Err(e)) => Err(e.into()),
        None => Err(PortErr::not_found_code(
            "format_not_found",
            format!("Format '{id}' not found"),
        )),
    }
}

fn load_format(conn: &Connection, id: &str) -> Result<FormatDef, PortErr> {
    let mut stmt = conn.prepare(&format!("{FORMAT_SELECT} WHERE lower(id)=lower(?1)"))?;
    let mut rows = stmt.query_map([id], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, String>(5)?,
            row.get::<_, String>(6)?,
            row.get::<_, String>(7)?,
            row.get::<_, String>(8)?,
        ))
    })?;
    let Some(row) = rows.next() else {
        return Err(PortErr::not_found_code(
            "format_not_found",
            format!("Format '{id}' not found"),
        ));
    };
    let (id, name, description, sets_json, banned_json, restricted_json, rules_json, source, sha256) = row?;
    Ok(FormatDef {
        id,
        name,
        description,
        sets: serde_json::from_str(&sets_json)?,
        banned: serde_json::from_str(&banned_json)?,
        restricted: serde_json::from_str(&restricted_json)?,
        rules: serde_json::from_str(&rules_json)?,
        source: format!("source={source}; sha256={sha256}"),
    })
}

fn format_summary(def: &FormatDef, conn: &Connection) -> Value {
    format_show(conn, &def.id).unwrap_or_else(|_| json!({"id": def.id, "name": def.name}))
}

fn meta_format_summary(conn: &Connection, id: &str) -> Result<Value, PortErr> {
    format_show(conn, id).map(|f| {
        json!({
            "id": f["id"],
            "name": f["name"],
            "sets_count": f["sets_count"],
            "banned_count": f["banned_count"],
            "restricted_count": f["restricted_count"],
            "rules": f["rules"],
            "source": f["source"],
            "sha256": f["sha256"]
        })
    })
}

pub fn import_formats_file(conn: &Connection, data_dir: &Path, path: &Path) -> Result<Value, PortErr> {
    let bytes = std::fs::read(path)?;
    let text = String::from_utf8_lossy(&bytes).to_string();
    let filename = path.file_name().and_then(|s| s.to_str()).unwrap_or("format.json");
    import_formats_text(conn, data_dir, &text, &bytes, &format!("import-format:{filename}"))
}

pub fn import_formats_value(conn: &Connection, data_dir: &Path, value: &Value) -> Result<Value, PortErr> {
    let text = serde_json::to_string(value)?;
    let bytes = text.as_bytes();
    import_formats_text(conn, data_dir, &text, bytes, "import-format:http")
}

fn import_formats_text(
    conn: &Connection,
    data_dir: &Path,
    text: &str,
    bytes: &[u8],
    source: &str,
) -> Result<Value, PortErr> {
    let defs = parse_format_definitions(text)?;
    let hash = sha256_hex(bytes);
    let tx = conn.unchecked_transaction()?;
    let mut ids = Vec::new();
    for def in &defs {
        upsert_format(&tx, def, source, &hash)?;
        ids.push(def.id.clone());
    }
    tx.commit()?;
    record_provenance(data_dir, source, &hash, bytes.len())?;
    Ok(json!({
        "imported": ids.len(),
        "format_ids": ids,
        "sha256": hash,
        "provenance_recorded": true,
        "source": source
    }))
}

// ---------------------------------------------------------------------------
// Cards
// ---------------------------------------------------------------------------

fn parse_cards_text(text: &str) -> Result<Vec<CardRow>, PortErr> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(PortErr::bad_code("bad_card_fixture", "card fixture is empty"));
    }
    let mut rows = Vec::new();
    if trimmed.starts_with('[') {
        let value: Value = serde_json::from_str(trimmed)
            .map_err(|e| PortErr::bad_code("bad_card_fixture", format!("invalid card json: {e}")))?;
        let arr = value
            .as_array()
            .ok_or_else(|| PortErr::bad_code("bad_card_fixture", "card array expected"))?;
        for v in arr {
            rows.push(parse_card_row(v)?);
        }
    } else {
        for (idx, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let v: Value = serde_json::from_str(line).map_err(|e| {
                PortErr::bad_code("bad_card_fixture", format!("line {}: invalid card json: {e}", idx + 1))
            })?;
            rows.push(parse_card_row(&v)?);
        }
    }
    if rows.is_empty() {
        return Err(PortErr::bad_code("bad_card_fixture", "card fixture has no cards"));
    }
    Ok(rows)
}

fn parse_card_row(v: &Value) -> Result<CardRow, PortErr> {
    let mut card: CardRow = serde_json::from_value(v.clone())
        .map_err(|e| PortErr::bad_code("bad_card_fixture", format!("invalid card row: {e}")))?;
    card.name = card.name.trim().to_string();
    card.set = card.set.trim().to_ascii_uppercase();
    if card.name.is_empty() || card.set.is_empty() {
        return Err(PortErr::bad_code("bad_card_fixture", "card name and set are required"));
    }
    if card.type_line.trim().is_empty() {
        card.type_line = "Unknown".to_string();
    } else {
        card.type_line = card.type_line.trim().to_string();
    }
    if card.rarity.trim().is_empty() {
        card.rarity = "common".to_string();
    }
    Ok(card)
}

fn upsert_card(conn: &Connection, card: &CardRow) -> Result<(), PortErr> {
    conn.execute(
        "DELETE FROM cards WHERE lower(name)=lower(?1) AND lower(set_code)=lower(?2)",
        params![card.name, card.set],
    )?;
    conn.execute(
        "INSERT INTO cards (name, set_code, collector_number, rarity, type_line)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![card.name, card.set, card.collector_number, card.rarity, card.type_line],
    )?;
    Ok(())
}

fn printings_for(conn: &Connection, name: &str) -> Result<Vec<CardRow>, PortErr> {
    let mut stmt = conn.prepare(
        "SELECT name, set_code, collector_number, rarity, type_line FROM cards
         WHERE lower(name)=lower(?1) ORDER BY set_code, name",
    )?;
    let rows = stmt
        .query_map([name], |r| {
            Ok(CardRow {
                name: r.get(0)?,
                set: r.get(1)?,
                collector_number: r.get(2)?,
                rarity: r.get(3)?,
                type_line: r.get(4)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn cards_list(conn: &Connection, query: Option<&str>, format_id: Option<&str>) -> Result<Value, PortErr> {
    let pattern = query.unwrap_or("").to_string();
    let format_sets: Option<Vec<String>> = match format_id {
        Some(id) if !id.is_empty() => Some(load_format(conn, id)?.sets),
        _ => None,
    };
    let mut stmt = conn.prepare(
        "SELECT name, set_code, collector_number, rarity, type_line FROM cards
         WHERE lower(name) LIKE '%' || lower(?1) || '%' ORDER BY lower(name), set_code",
    )?;
    let all = stmt
        .query_map([pattern], |r| {
            Ok(CardRow {
                name: r.get(0)?,
                set: r.get(1)?,
                collector_number: r.get(2)?,
                rarity: r.get(3)?,
                type_line: r.get(4)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let cards: Vec<Value> = all
        .into_iter()
        .filter(|c| match &format_sets {
            Some(sets) => sets.iter().any(|s| s.eq_ignore_ascii_case(&c.set)),
            None => true,
        })
        .map(|c| {
            json!({
                "name": c.name,
                "set": c.set,
                "collector_number": c.collector_number,
                "rarity": c.rarity,
                "type_line": c.type_line
            })
        })
        .collect();
    let mut body = json!({"count": cards.len(), "cards": cards});
    if let Some(id) = format_id {
        if !id.is_empty() {
            body["format"] = json!(id.to_ascii_lowercase());
        }
    }
    Ok(body)
}

pub fn import_cards_file(conn: &Connection, data_dir: &Path, path: &Path) -> Result<Value, PortErr> {
    let bytes = std::fs::read(path)?;
    let text = String::from_utf8_lossy(&bytes).to_string();
    let filename = path.file_name().and_then(|s| s.to_str()).unwrap_or("cards.jsonl");
    import_cards_text(conn, data_dir, &text, &bytes, &format!("import-cards:{filename}"))
}

pub fn import_cards_value(conn: &Connection, data_dir: &Path, value: &Value) -> Result<Value, PortErr> {
    let text = serde_json::to_string(value)?;
    let bytes = text.as_bytes();
    import_cards_text(conn, data_dir, &text, bytes, "import-cards:http")
}

fn import_cards_text(
    conn: &Connection,
    data_dir: &Path,
    text: &str,
    bytes: &[u8],
    source: &str,
) -> Result<Value, PortErr> {
    let rows = parse_cards_text(text)?;
    let hash = sha256_hex(bytes);
    let tx = conn.unchecked_transaction()?;
    for card in &rows {
        upsert_card(&tx, card)?;
    }
    tx.commit()?;
    record_provenance(data_dir, source, &hash, bytes.len())?;
    Ok(json!({
        "imported": rows.len(),
        "sha256": hash,
        "provenance_recorded": true,
        "source": source
    }))
}

// ---------------------------------------------------------------------------
// Decklist parser
// ---------------------------------------------------------------------------

fn valid_set_token(s: &str) -> bool {
    (1..=6).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric())
}

fn extract_set(text: &str) -> (String, Option<String>) {
    let mut parts: Vec<&str> = text.split_whitespace().collect();
    if parts.len() >= 2 {
        let last = *parts.last().unwrap();
        let prev = parts[parts.len() - 2];
        if last.chars().all(|c| c.is_ascii_digit())
            && (prev.ends_with(')') || prev.ends_with(']'))
        {
            parts.pop();
        }
    }
    let joined = parts.join(" ");
    if joined.ends_with(')') {
        if let Some(open) = joined.rfind('(') {
            let code = &joined[open + 1..joined.len() - 1];
            if valid_set_token(code) {
                let name = joined[..open].trim().to_string();
                if !name.is_empty() {
                    return (name, Some(code.to_ascii_uppercase()));
                }
            }
        }
    }
    if joined.ends_with(']') {
        if let Some(open) = joined.rfind('[') {
            let code = &joined[open + 1..joined.len() - 1];
            if valid_set_token(code) {
                let name = joined[..open].trim().to_string();
                if !name.is_empty() {
                    return (name, Some(code.to_ascii_uppercase()));
                }
            }
        }
    }
    (joined.trim().to_string(), None)
}

fn parse_deck_line(raw: &str, line: usize) -> Result<DeckLine, PortErr> {
    let text = raw.trim();
    let mut quantity: Option<i64> = None;
    let mut remainder = String::new();
    let first = text.split_whitespace().next().unwrap_or("");
    let mut chars = first.chars();
    let digits: String = chars.by_ref().take_while(|c| c.is_ascii_digit()).collect();
    if !digits.is_empty() {
        let suffix: String = chars.collect();
        if suffix.is_empty() || suffix.eq_ignore_ascii_case("x") {
            quantity = digits.parse::<i64>().ok();
            remainder = text[first.len()..].trim().to_string();
        }
    }
    if quantity.is_none() {
        // Suffix style: "Lightning Bolt x4" / "Lightning Bolt 4".
        let parts: Vec<&str> = text.split_whitespace().collect();
        if parts.len() >= 2 {
            let last = *parts.last().unwrap();
            let mut last_digits = String::new();
            if let Some(rest) = last.strip_prefix('x').or_else(|| last.strip_prefix('X')) {
                if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
                    last_digits = rest.to_string();
                }
            } else if last.chars().all(|c| c.is_ascii_digit()) {
                last_digits = last.to_string();
            }
            if let Ok(q) = last_digits.parse::<i64>() {
                quantity = Some(q);
                remainder = parts[..parts.len() - 1].join(" ");
            }
        }
    }
    let Some(q) = quantity else {
        return Err(PortErr::bad_code(
            "bad_decklist",
            format!("line {line}: expected '<count> <card name>' or '<card name> x<count>'"),
        ));
    };
    if q < 1 {
        return Err(PortErr::bad_code(
            "bad_decklist",
            format!("line {line}: quantity must be positive"),
        ));
    }
    let (name, set) = extract_set(&remainder);
    if name.is_empty() {
        return Err(PortErr::bad_code(
            "bad_decklist",
            format!("line {line}: missing card name"),
        ));
    }
    Ok(DeckLine {
        quantity: q,
        name,
        set,
        line,
    })
}

pub fn parse_decklist(text: &str) -> Result<ParsedDeck, PortErr> {
    let mut parsed = ParsedDeck::default();
    let mut section = "main";
    for (idx, raw) in text.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
            continue;
        }
        let header = line.trim_end_matches(':').trim().to_ascii_lowercase();
        match header.as_str() {
            "deck" | "maindeck" | "main deck" | "main" => {
                section = "main";
                continue;
            }
            "sideboard" | "side board" | "side" | "sb" => {
                section = "side";
                continue;
            }
            "commander" => {
                section = "commander";
                continue;
            }
            _ => {}
        }
        let parsed_line = parse_deck_line(line, line_no)?;
        match section {
            "side" => parsed.side.push(parsed_line),
            "commander" => parsed.commander.push(parsed_line),
            _ => parsed.main.push(parsed_line),
        }
    }
    if parsed.main.is_empty() && parsed.side.is_empty() && parsed.commander.is_empty() {
        return Err(PortErr::bad_code("bad_decklist", "decklist contains no card lines"));
    }
    Ok(parsed)
}

// ---------------------------------------------------------------------------
// Original-style card-list validator (card-name membership and banned list)
// ---------------------------------------------------------------------------

/// Parse one card-list line the way the original page accepts it: an optional
/// leading quantity (`4 Name`, `4x Name`, `04 Name`), free text lines without a
/// quantity, `#` comments anywhere the card name would start, and parenthetical
/// notes such as `(4ED)` stripped from the card name. Leading whitespace before
/// a quantity is intentionally not trimmed, matching the observed original.
fn parse_cardlist_name(raw: &str) -> Option<String> {
    let line = raw.trim_end();
    if line.trim().is_empty() || line.trim_start().starts_with('#') {
        return None;
    }
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    let mut name = line;
    if i > 0 {
        let mut j = i;
        if j < bytes.len() && (bytes[j] == b'x' || bytes[j] == b'X') {
            j += 1;
        }
        if j < bytes.len() && bytes[j].is_ascii_whitespace() {
            name = line[j..].trim_start();
        }
    }
    let mut stripped = String::new();
    let mut chars = name.chars();
    while let Some(c) = chars.next() {
        if c == '(' {
            let mut inner = String::new();
            let mut closed = false;
            for c2 in chars.by_ref() {
                if c2 == ')' {
                    closed = true;
                    break;
                }
                inner.push(c2);
            }
            if !closed {
                stripped.push('(');
                stripped.push_str(&inner);
            }
        } else {
            stripped.push(c);
        }
    }
    let name = stripped.trim().to_string();
    if name.is_empty() || name.starts_with('#') {
        return None;
    }
    Some(name)
}

/// Validate a card list using the original page's observed rules: each line is
/// checked for banned membership or presence in the format's set list; deck
/// size, copy limits, sideboards and annotations are not enforced.
pub fn validate_cardlist(conn: &Connection, format_id: &str, decklist: &str) -> Result<Value, PortErr> {
    let format = load_format(conn, format_id)?;
    let mut cards: Vec<Value> = Vec::new();
    let mut messages: Vec<String> = Vec::new();
    for (idx, raw) in decklist.lines().enumerate() {
        let Some(name) = parse_cardlist_name(raw) else {
            continue;
        };
        let printings = printings_for(conn, &name)?;
        let canonical = printings
            .first()
            .map(|c| c.name.clone())
            .unwrap_or_else(|| name.clone());
        let banned = format
            .banned
            .iter()
            .any(|b| b.eq_ignore_ascii_case(&name) || b.eq_ignore_ascii_case(&canonical));
        let in_format = printings
            .iter()
            .any(|c| format.sets.iter().any(|s| s.eq_ignore_ascii_case(&c.set)));
        let (legal, reason, message) = if banned {
            (
                false,
                Some("banned"),
                Some(format!("{name} is banned in this format")),
            )
        } else if printings.is_empty() || !in_format {
            (
                false,
                Some("not_in_format"),
                Some(format!("{name} is not part of this format")),
            )
        } else {
            (true, None, None)
        };
        if let Some(msg) = &message {
            messages.push(msg.clone());
        }
        cards.push(json!({
            "line": idx + 1,
            "name": name,
            "canonical_name": canonical,
            "legal": legal,
            "reason": reason
        }));
    }
    let empty = cards.is_empty();
    let text = if empty {
        "Card list is empty".to_string()
    } else if messages.is_empty() {
        "No errors found in this card list".to_string()
    } else {
        messages.join("\n")
    };
    let valid = !empty && messages.is_empty();
    let checked = cards.len();
    Ok(json!({
        "valid": valid,
        "format_id": format.id,
        "format": json!({
            "id": format.id,
            "name": format.name,
            "sets_count": format.sets.len(),
            "banned_count": format.banned.len(),
            "restricted_count": format.restricted.len(),
            "rules": format.rules,
            "source": format.source
        }),
        "format_meta": meta_format_summary(conn, &format.id)?,
        "checked_lines": checked,
        "cards": cards,
        "messages": messages,
        "text": text,
        "verdict_counts": {
            "cards": checked,
            "legal": checked - messages.len(),
            "illegal": messages.len()
        },
        "verified_against": format_summary(&format, conn)
    }))
}

// ---------------------------------------------------------------------------
// Card verdicts and deck validation
// ---------------------------------------------------------------------------

fn push_reason(reasons: &mut Vec<String>, messages: &mut Vec<String>, code: &str, message: String) {
    if !reasons.iter().any(|r| r == code) {
        reasons.push(code.to_string());
        messages.push(message);
    }
}

fn is_basic_land_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let bare = lower.strip_prefix("snow-covered ").unwrap_or(&lower);
    matches!(bare, "plains" | "island" | "swamp" | "mountain" | "forest" | "wastes")
}

fn is_basic_land(printings: &[CardRow], name: &str) -> bool {
    is_basic_land_name(name)
        || printings
            .iter()
            .any(|c| c.type_line.to_ascii_lowercase().contains("basic land"))
}

#[derive(Default)]
struct Agg {
    name: String,
    main: i64,
    side: i64,
    commander: i64,
    requested_sets: Vec<String>,
}

fn aggregate_deck(deck: &ParsedDeck) -> Vec<Agg> {
    let mut order: Vec<String> = Vec::new();
    let mut map: HashMap<String, Agg> = HashMap::new();
    let mut add = |line: &DeckLine, section: &str| {
        let key = line.name.trim().to_ascii_lowercase();
        if !map.contains_key(&key) {
            order.push(key.clone());
            map.insert(
                key.clone(),
                Agg {
                    name: line.name.trim().to_string(),
                    ..Default::default()
                },
            );
        }
        let agg = map.get_mut(&key).unwrap();
        match section {
            "side" => agg.side += line.quantity,
            "commander" => agg.commander += line.quantity,
            _ => agg.main += line.quantity,
        }
        if let Some(set) = &line.set {
            if !agg.requested_sets.iter().any(|s| s.eq_ignore_ascii_case(set)) {
                agg.requested_sets.push(set.to_ascii_uppercase());
            }
        }
    };
    for line in &deck.main {
        add(line, "main");
    }
    for line in &deck.side {
        add(line, "side");
    }
    for line in &deck.commander {
        add(line, "commander");
    }
    order.into_iter().map(|k| map.remove(&k).unwrap()).collect()
}

fn evaluate_card(
    format: &FormatDef,
    printings: &[CardRow],
    display_name: &str,
    main: i64,
    side: i64,
    commander: i64,
    requested_sets: &[String],
) -> Value {
    let name = printings
        .first()
        .map(|c| c.name.clone())
        .unwrap_or_else(|| display_name.to_string());
    let total = main + side + commander;
    let mut reasons: Vec<String> = Vec::new();
    let mut messages: Vec<String> = Vec::new();

    let known = !printings.is_empty();
    if !known {
        push_reason(
            &mut reasons,
            &mut messages,
            "unknown_card",
            "card is not in the configured card catalogue".to_string(),
        );
    }
    let legal_printings: Vec<&CardRow> = printings
        .iter()
        .filter(|c| format.sets.iter().any(|s| s.eq_ignore_ascii_case(&c.set)))
        .collect();
    if known && legal_printings.is_empty() {
        push_reason(
            &mut reasons,
            &mut messages,
            "not_in_format",
            format!("no printing is in the {} set list", format.id),
        );
    }
    for set in requested_sets {
        if !known {
            continue;
        }
        let found_printing = printings.iter().any(|c| c.set.eq_ignore_ascii_case(set));
        if !found_printing {
            push_reason(
                &mut reasons,
                &mut messages,
                "unknown_printing",
                format!("no printing in set {set} is in the card catalogue"),
            );
        }
        if !format.sets.iter().any(|s| s.eq_ignore_ascii_case(set)) {
            push_reason(
                &mut reasons,
                &mut messages,
                "printing_not_in_format",
                format!("printing {set} is not in the {} set list", format.id),
            );
        }
    }
    if format.banned.iter().any(|b| b.eq_ignore_ascii_case(&name)) {
        push_reason(
            &mut reasons,
            &mut messages,
            "banned",
            format!("card is banned in {}", format.id),
        );
    }
    let restricted = format.restricted.iter().any(|r| r.eq_ignore_ascii_case(&name));
    let basic_exempt = format.rules.basic_land_exempt && is_basic_land(printings, &name);
    let limit = if restricted { 1 } else if format.rules.singleton { 1 } else { format.rules.max_copies };
    if total > limit && (restricted || !basic_exempt) {
        if restricted {
            push_reason(
                &mut reasons,
                &mut messages,
                "restricted",
                format!("card is restricted to 1 copy in {}", format.id),
            );
        } else if format.rules.singleton {
            push_reason(
                &mut reasons,
                &mut messages,
                "singleton_violation",
                format!("card exceeds the 1-copy singleton limit in {}", format.id),
            );
        } else {
            push_reason(
                &mut reasons,
                &mut messages,
                "too_many_copies",
                format!("{total} copies exceeds the {limit}-copy limit in {}", format.id),
            );
        }
    }

    let legal = reasons.is_empty();
    let printing_values: Vec<Value> = printings
        .iter()
        .map(|c| {
            json!({
                "set": c.set,
                "rarity": c.rarity,
                "type_line": c.type_line,
                "collector_number": c.collector_number
            })
        })
        .collect();
    let legal_sets: Vec<String> = legal_printings.iter().map(|c| c.set.clone()).collect();
    json!({
        "name": name,
        "quantity": total,
        "maindeck": main,
        "sideboard": side,
        "commander": commander,
        "legal": legal,
        "reasons": reasons,
        "messages": messages,
        "banned": format.banned.iter().any(|b| b.eq_ignore_ascii_case(&name)),
        "restricted": restricted,
        "printings": printing_values,
        "legal_printings": legal_sets
    })
}

pub fn card_check(
    conn: &Connection,
    format_id: &str,
    card_name: &str,
    quantity: i64,
    set: Option<&str>,
) -> Result<Value, PortErr> {
    if card_name.trim().is_empty() {
        return Err(PortErr::bad_code("bad_request", "missing argument 'card'"));
    }
    if quantity < 1 {
        return Err(PortErr::bad_code("bad_request", "quantity must be positive"));
    }
    let format = load_format(conn, format_id)?;
    let printings = printings_for(conn, card_name.trim())?;
    let sets: Vec<String> = set
        .map(|s| s.trim().to_ascii_uppercase())
        .filter(|s| !s.is_empty())
        .into_iter()
        .collect();
    let verdict = evaluate_card(&format, &printings, card_name.trim(), quantity, 0, 0, &sets);
    Ok(json!({
        "format": meta_format_summary(conn, &format.id)?,
        "card": verdict,
        "legal": verdict["legal"],
        "quantity": quantity
    }))
}

pub fn validate_deck(conn: &Connection, format_id: &str, decklist: &str) -> Result<Value, PortErr> {
    let format = load_format(conn, format_id)?;
    let parsed = parse_decklist(decklist)?;
    let main_count = parsed.main_count();
    let side_count = parsed.side_count();
    let commander_count = parsed.commander_count();

    let mut card_verdicts = Vec::new();
    let mut illegal_cards = 0usize;
    for agg in aggregate_deck(&parsed) {
        let printings = printings_for(conn, &agg.name)?;
        let verdict = evaluate_card(
            &format,
            &printings,
            &agg.name,
            agg.main,
            agg.side,
            agg.commander,
            &agg.requested_sets,
        );
        if verdict["legal"] != json!(true) {
            illegal_cards += 1;
        }
        card_verdicts.push(verdict);
    }

    let mut errors: Vec<Value> = Vec::new();
    if main_count < format.rules.min_maindeck {
        errors.push(json!({
            "code": "deck_too_small",
            "message": format!(
                "maindeck has {main_count} cards; {} requires at least {}",
                format.id, format.rules.min_maindeck
            )
        }));
    }
    if format.rules.max_maindeck > 0 && main_count > format.rules.max_maindeck {
        errors.push(json!({
            "code": "deck_too_large",
            "message": format!(
                "maindeck has {main_count} cards; {} allows at most {}",
                format.id, format.rules.max_maindeck
            )
        }));
    }
    if side_count > format.rules.max_sideboard {
        errors.push(json!({
            "code": "sideboard_too_large",
            "message": format!(
                "sideboard has {side_count} cards; {} allows at most {}",
                format.id, format.rules.max_sideboard
            )
        }));
    }
    let valid = errors.is_empty() && illegal_cards == 0;
    let card_count = card_verdicts.len();
    Ok(json!({
        "valid": valid,
        "format_id": format.id,
        "format": json!({
            "id": format.id,
            "name": format.name,
            "sets_count": format.sets.len(),
            "banned_count": format.banned.len(),
            "restricted_count": format.restricted.len(),
            "rules": format.rules,
            "source": format.source
        }),
        "format_meta": meta_format_summary(conn, &format.id)?,
        "parsed": {
            "maindeck_count": main_count,
            "sideboard_count": side_count,
            "commander_count": commander_count,
            "total_count": main_count + side_count + commander_count
        },
        "cards": card_verdicts,
        "errors": errors,
        "verdict_counts": {
            "cards": card_count,
            "legal": card_count - illegal_cards,
            "illegal": illegal_cards
        },
        "verified_against": format_summary(&format, conn)
    }))
}

// ---------------------------------------------------------------------------
// Provenance and export
// ---------------------------------------------------------------------------

pub fn provenance_records(data_dir: &Path) -> Result<Value, PortErr> {
    let path = data_dir.join("provenance.jsonl");
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    let mut records = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let v: Value = serde_json::from_str(line)?;
        records.push(v);
    }
    let count = records.len();
    Ok(json!({"count": count, "records": records}))
}

pub fn export_snapshot(conn: &Connection) -> Result<Value, PortErr> {
    let formats = formats_list(conn)?;
    let cards = cards_list(conn, None, None)?;
    Ok(json!({
        "port": PORT_ID,
        "formats": formats["formats"],
        "cards": cards["cards"],
        "counts": {
            "formats": formats["count"],
            "cards": cards["count"]
        }
    }))
}

pub fn export_to_file(conn: &Connection, path: &Path) -> Result<Value, PortErr> {
    let snapshot = export_snapshot(conn)?;
    let text = serde_json::to_string_pretty(&snapshot)?;
    std::fs::write(path, text.as_bytes())?;
    Ok(json!({
        "path": path.display().to_string(),
        "bytes": text.len(),
        "formats": snapshot["counts"]["formats"],
        "cards": snapshot["counts"]["cards"]
    }))
}
