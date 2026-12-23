//! P14 — clean-room single-binary parity port of 8ullyMaguire's
//! `deck_migration_tool` (frozen-precon `.dck`/JSON migration).
//!
//! Data comes only from the embedded committed fixtures and user-supplied imports.
//! The upstream `decks_v2.json` dataset is not redistributed (unlicensed); every
//! import is SHA-256 hashed and appended to `<data-dir>/provenance.jsonl`.

use anyhow::{anyhow, bail, Context, Result};
use port_core::{open_db, record_provenance, sha256_hex, VERSION};
use rusqlite::types::Value as SqlValue;
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub const PORT_ID: &str = "p14-deck-migration-tool";
pub const DECKS_FOLDER: &str = "Preconstructed Decks";
const DEFAULT_LIMIT: i64 = 100;
const POOL_DEFAULT_LIMIT: i64 = 200;
const MAX_LIMIT: i64 = 1000;

const FIXTURE_M21: &[u8] = include_bytes!("../fixtures/precons_m21.json");
const FIXTURE_EXTRA: &[u8] = include_bytes!("../fixtures/precons_extra.json");
const FIXTURE_GOLDEN: &[u8] = include_bytes!("../fixtures/golden_hare_raising.dck");
const MIGRATION_INIT: &str = include_str!("../migrations/0001_init.sql");

const DECK_COLS: &str = "id, name, formatted_name, type, category, format, set_code, set_code_upper, set_name, release_date, cards_json, sideboard_json, commander_json, main_count, sideboard_count, commander_count, source, deck_sha256";

pub fn fixture_hashes() -> Vec<(String, String, usize)> {
    [
        ("fixtures/precons_m21.json", FIXTURE_M21),
        ("fixtures/precons_extra.json", FIXTURE_EXTRA),
        ("fixtures/golden_hare_raising.dck", FIXTURE_GOLDEN),
    ]
    .iter()
    .map(|(name, bytes)| (name.to_string(), sha256_hex(bytes), bytes.len()))
    .collect()
}

/// Upstream `format_deck_name` (observed black-box): lowercase, keep only
/// ASCII `[a-z0-9 -]` (pre-existing underscores are dropped), then map each
/// space or hyphen to `_` one-for-one.
pub fn format_deck_name(name: &str) -> String {
    let lowered = name.to_lowercase();
    let mut out = String::new();
    for c in lowered.chars() {
        match c {
            ' ' | '-' => out.push('_'),
            'a'..='z' | '0'..='9' => out.push(c),
            _ => {}
        }
    }
    out
}

fn safe_component(part: &str) -> bool {
    !part.is_empty()
        && part != "."
        && part != ".."
        && !part.contains('/')
        && !part.contains('\\')
        && !part.contains('\0')
}

fn card_count(card: &Value) -> Option<i64> {
    card.get("count")
        .and_then(|v| v.as_i64())
        .filter(|n| *n > 0)
}

fn card_str(card: &Value, key: &str) -> Option<String> {
    match card.get(key)? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn normalize_card(card: &Value, board: &str, idx: usize, errs: &mut Vec<String>) -> Option<Value> {
    if !card.is_object() {
        errs.push(format!("{board}[{idx}]"));
        return None;
    }
    let mut missing = Vec::new();
    if !matches!(card.get("name"), Some(Value::String(_))) {
        missing.push(format!("{board}[{idx}].name"));
    }
    if !matches!(card.get("set_code"), Some(Value::String(_))) {
        missing.push(format!("{board}[{idx}].set_code"));
    }
    if !matches!(
        card.get("number"),
        Some(Value::String(_)) | Some(Value::Number(_))
    ) {
        missing.push(format!("{board}[{idx}].number"));
    }
    if card_count(card).is_none() {
        missing.push(format!("{board}[{idx}].count"));
    }
    if !missing.is_empty() {
        errs.extend(missing);
        return None;
    }
    let mut out = card.clone();
    if let Some(Value::Number(n)) = card.get("number") {
        if let Some(obj) = out.as_object_mut() {
            obj.insert("number".to_string(), Value::String(n.to_string()));
        }
    }
    Some(out)
}

fn normalize_board(
    value: Option<&Value>,
    board: &str,
    required: bool,
    errs: &mut Vec<String>,
) -> Vec<Value> {
    match value {
        Some(Value::Array(items)) => items
            .iter()
            .enumerate()
            .filter_map(|(i, c)| normalize_card(c, board, i, errs))
            .collect(),
        Some(Value::Null) | None if !required => Vec::new(),
        Some(Value::Null) => Vec::new(),
        Some(_) => {
            errs.push(format!("{board}: expected array"));
            Vec::new()
        }
        None => Vec::new(),
    }
}

#[derive(Debug, Clone)]
pub struct PreparedDeck {
    pub name: String,
    pub formatted_name: String,
    pub type_: String,
    pub category: Option<String>,
    pub format: Option<String>,
    pub set_code: String,
    pub set_code_upper: String,
    pub set_name: String,
    pub release_date: String,
    pub cards: Vec<Value>,
    pub sideboard: Vec<Value>,
    pub commander: Vec<Value>,
    pub main_count: i64,
    pub sideboard_count: i64,
    pub commander_count: i64,
}

fn sum_counts(cards: &[Value]) -> i64 {
    cards
        .iter()
        .filter_map(|c| c.get("count").and_then(|v| v.as_i64()))
        .sum()
}

impl PreparedDeck {
    pub fn export_json(&self) -> Value {
        json!({
            "name": self.name,
            "type": self.type_,
            "category": self.category,
            "format": self.format,
            "set_code": self.set_code,
            "set_name": self.set_name,
            "release_date": self.release_date,
            "cards": self.cards,
            "sideboard": self.sideboard,
            "commander": self.commander,
        })
    }

    pub fn dck_rel_path(&self) -> Result<String> {
        if !safe_component(&self.type_) {
            bail!("bad_request: invalid deck type for path: {:?}", self.type_);
        }
        if !safe_component(&self.set_code) {
            bail!("bad_request: invalid set code for path: {:?}", self.set_code);
        }
        let set_upper = self.set_code.to_uppercase();
        Ok(format!(
            "{}/{}/{}/{}.dck",
            DECKS_FOLDER, self.type_, set_upper, self.formatted_name
        ))
    }

    pub fn dck_text(&self) -> Result<String> {
        build_dck_text(
            &self.formatted_name,
            &self.set_name,
            &self.set_code,
            &self.release_date,
            &self.cards,
            &self.sideboard,
        )
    }
}

fn build_dck_text(
    formatted_name: &str,
    set_name: &str,
    set_code: &str,
    release_date: &str,
    cards: &[Value],
    sideboard: &[Value],
) -> Result<String> {
    let mut lines = vec![
        format!("// {}", formatted_name),
        format!("// Set: {} ({})", set_name, set_code.to_uppercase()),
        format!("// Release Date: {}", release_date),
        String::new(),
    ];
    for card in cards {
        lines.push(dck_card_line(card)?);
    }
    lines.push(String::new());
    lines.push("SB:".to_string());
    for card in sideboard {
        lines.push(dck_card_line(card)?);
    }
    Ok(lines.join("\n"))
}

fn dck_card_line(card: &Value) -> Result<String> {
    let count = card_count(card)
        .ok_or_else(|| anyhow!("bad_request: card count missing or invalid"))?;
    let name = card_str(card, "name")
        .ok_or_else(|| anyhow!("bad_request: card name missing"))?;
    let sc = card_str(card, "set_code")
        .ok_or_else(|| anyhow!("bad_request: card set_code missing"))?;
    let number = card_str(card, "number")
        .ok_or_else(|| anyhow!("bad_request: card number missing"))?;
    Ok(format!("{} [{}:{}] {}", count, sc, number, name))
}

pub fn prepare_deck(deck: &Value) -> std::result::Result<PreparedDeck, Vec<String>> {
    let Some(obj) = deck.as_object() else {
        return Err(vec!["<deck>: expected object".to_string()]);
    };
    let mut errs = Vec::new();
    for key in [
        "name",
        "type",
        "set_code",
        "set_name",
        "release_date",
        "cards",
        "sideboard",
    ] {
        if !obj.contains_key(key) {
            errs.push(key.to_string());
        }
    }
    for key in ["name", "type", "set_code", "set_name", "release_date"] {
        if let Some(v) = obj.get(key) {
            if v.as_str().is_none() {
                errs.push(format!("{key}: expected string"));
            }
        }
    }
    if let Some(t) = obj.get("type").and_then(|v| v.as_str()) {
        if !safe_component(t) {
            errs.push("type: invalid path component".to_string());
        }
    }
    if let Some(s) = obj.get("set_code").and_then(|v| v.as_str()) {
        if !safe_component(s) {
            errs.push("set_code: invalid path component".to_string());
        }
    }
    let category = match obj.get("category") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(_) => {
            errs.push("category: expected string or null".to_string());
            None
        }
    };
    let format = match obj.get("format") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(_) => {
            errs.push("format: expected string or null".to_string());
            None
        }
    };
    let cards = normalize_board(obj.get("cards"), "cards", true, &mut errs);
    let sideboard = normalize_board(obj.get("sideboard"), "sideboard", true, &mut errs);
    let commander = normalize_board(obj.get("commander"), "commander", false, &mut errs);
    if !errs.is_empty() {
        return Err(errs);
    }
    let name = obj
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let type_ = obj
        .get("type")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let set_code = obj
        .get("set_code")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let set_name = obj
        .get("set_name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let release_date = obj
        .get("release_date")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    Ok(PreparedDeck {
        formatted_name: format_deck_name(&name),
        set_code_upper: set_code.to_uppercase(),
        main_count: sum_counts(&cards),
        sideboard_count: sum_counts(&sideboard),
        commander_count: sum_counts(&commander),
        name,
        type_,
        category,
        format,
        set_code,
        set_name,
        release_date,
        cards,
        sideboard,
        commander,
    })
}

#[derive(Debug, Clone)]
pub struct ConvertedDeck {
    pub rel_path: String,
    pub dck: String,
    pub prepared: PreparedDeck,
}

#[derive(Debug, Clone)]
pub struct Conversion {
    pub total: usize,
    pub sha256: String,
    pub bytes: usize,
    pub valid: Vec<ConvertedDeck>,
    pub error_decks: Vec<Value>,
    pub errors: Vec<Value>,
}

fn deck_list_from_doc(doc: &Value) -> Result<Vec<Value>> {
    match doc {
        Value::Array(items) => Ok(items.clone()),
        Value::Object(map) => match map.get("decks") {
            Some(Value::Array(items)) => Ok(items.clone()),
            _ => bail!("bad_request: expected JSON array of decks or object with decks array"),
        },
        _ => bail!("bad_request: expected JSON array of decks or object with decks array"),
    }
}

/// Clean-room conversion of an upstream-style decks JSON payload into `.dck`
/// file contents and error decks, without touching disk or SQLite.
pub fn convert_payload(raw: &str) -> Result<Conversion> {
    let doc: Value = serde_json::from_str(raw)
        .map_err(|e| anyhow!("bad_request: invalid JSON: {e}"))?;
    let decks = deck_list_from_doc(&doc)?;
    let total = decks.len();
    let mut valid = Vec::new();
    let mut error_decks = Vec::new();
    let mut errors = Vec::new();
    for (idx, deck) in decks.into_iter().enumerate() {
        let deck_name = deck
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        match prepare_deck(&deck) {
            Ok(prepared) => match (prepared.dck_rel_path(), prepared.dck_text()) {
                (Ok(rel_path), Ok(dck)) => valid.push(ConvertedDeck {
                    rel_path,
                    dck,
                    prepared,
                }),
                (Err(e), _) | (_, Err(e)) => {
                    errors.push(json!({
                        "index": idx,
                        "name": deck_name,
                        "errors": [format!("{e:#}")],
                    }));
                    error_decks.push(deck);
                }
            },
            Err(errs) => {
                errors.push(json!({
                    "index": idx,
                    "name": deck_name,
                    "errors": errs,
                }));
                error_decks.push(deck);
            }
        }
    }
    Ok(Conversion {
        total,
        sha256: sha256_hex(raw.as_bytes()),
        bytes: raw.len(),
        valid,
        error_decks,
        errors,
    })
}

/// Parse a `.dck` text file (observed upstream layout) back into JSON fields.
pub fn parse_dck(text: &str) -> Result<Value> {
    let mut name: Option<String> = None;
    let mut set_name: Option<String> = None;
    let mut set_code: Option<String> = None;
    let mut release_date: Option<String> = None;
    let mut cards: Vec<Value> = Vec::new();
    let mut sideboard: Vec<Value> = Vec::new();
    let mut commander: Vec<Value> = Vec::new();
    let mut board = "main";
    for raw_line in text.lines() {
        let line = raw_line.trim_end();
        if let Some(rest) = line.strip_prefix("//") {
            let rest = rest.trim();
            if let Some(v) = rest.strip_prefix("Set:") {
                let v = v.trim();
                if let Some(open) = v.rfind('(') {
                    if v.ends_with(')') {
                        set_name = Some(v[..open].trim().to_string());
                        set_code = Some(v[open + 1..v.len() - 1].trim().to_string());
                    }
                }
            } else if let Some(v) = rest.strip_prefix("Release Date:") {
                release_date = Some(v.trim().to_string());
            } else if name.is_none() {
                name = Some(rest.to_string());
            }
            continue;
        }
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if t == "SB:" {
            board = "sideboard";
            continue;
        }
        if t == "Commander:" {
            board = "commander";
            continue;
        }
        let Some((count_s, rest)) = t.split_once(' ') else {
            bail!("bad_request: invalid .dck card line: {t}");
        };
        let count: i64 = count_s
            .parse()
            .map_err(|_| anyhow!("bad_request: invalid .dck card line: {t}"))?;
        if count <= 0 {
            bail!("bad_request: invalid .dck card count: {t}");
        }
        let rest = rest.trim_start();
        if !rest.starts_with('[') {
            bail!("bad_request: invalid .dck card line: {t}");
        }
        let close = rest
            .find(']')
            .ok_or_else(|| anyhow!("bad_request: invalid .dck card line: {t}"))?;
        let inside = &rest[1..close];
        let (sc, number) = inside
            .split_once(':')
            .ok_or_else(|| anyhow!("bad_request: invalid .dck card line: {t}"))?;
        let card_name = rest[close + 1..].trim();
        if card_name.is_empty() {
            bail!("bad_request: missing card name: {t}");
        }
        let card = json!({
            "count": count,
            "name": card_name,
            "set_code": sc,
            "number": number,
        });
        match board {
            "sideboard" => sideboard.push(card),
            "commander" => commander.push(card),
            _ => cards.push(card),
        }
    }
    let name = name.ok_or_else(|| anyhow!("bad_request: .dck name header missing"))?;
    let set_name = set_name.ok_or_else(|| anyhow!("bad_request: .dck Set header missing"))?;
    let set_code = set_code.ok_or_else(|| anyhow!("bad_request: .dck Set header missing"))?;
    Ok(json!({
        "name": name,
        "set_name": set_name,
        "set_code": set_code,
        "release_date": release_date.unwrap_or_default(),
        "cards": cards,
        "sideboard": sideboard,
        "commander": commander,
    }))
}

fn parse_json_array(raw: &str) -> Vec<Value> {
    serde_json::from_str::<Vec<Value>>(raw).unwrap_or_default()
}

#[derive(Debug, Clone)]
pub struct DeckRecord {
    pub id: i64,
    pub name: String,
    pub formatted_name: String,
    pub type_: String,
    pub category: Option<String>,
    pub format: Option<String>,
    pub set_code: String,
    pub set_code_upper: String,
    pub set_name: String,
    pub release_date: String,
    pub cards: Vec<Value>,
    pub sideboard: Vec<Value>,
    pub commander: Vec<Value>,
    pub main_count: i64,
    pub sideboard_count: i64,
    pub commander_count: i64,
    pub source: String,
    pub deck_sha256: String,
}

impl DeckRecord {
    fn from_row(row: &rusqlite::Row) -> rusqlite::Result<Self> {
        let cards_json: String = row.get(10)?;
        let sideboard_json: String = row.get(11)?;
        let commander_json: String = row.get(12)?;
        Ok(Self {
            id: row.get(0)?,
            name: row.get(1)?,
            formatted_name: row.get(2)?,
            type_: row.get(3)?,
            category: row.get(4)?,
            format: row.get(5)?,
            set_code: row.get(6)?,
            set_code_upper: row.get(7)?,
            set_name: row.get(8)?,
            release_date: row.get(9)?,
            cards: parse_json_array(&cards_json),
            sideboard: parse_json_array(&sideboard_json),
            commander: parse_json_array(&commander_json),
            main_count: row.get(13)?,
            sideboard_count: row.get(14)?,
            commander_count: row.get(15)?,
            source: row.get(16)?,
            deck_sha256: row.get(17)?,
        })
    }

    pub fn dck_path(&self) -> String {
        format!(
            "{}/{}/{}/{}.dck",
            DECKS_FOLDER, self.type_, self.set_code_upper, self.formatted_name
        )
    }

    pub fn export_json(&self) -> Value {
        json!({
            "name": self.name,
            "type": self.type_,
            "category": self.category,
            "format": self.format,
            "set_code": self.set_code,
            "set_name": self.set_name,
            "release_date": self.release_date,
            "cards": self.cards,
            "sideboard": self.sideboard,
            "commander": self.commander,
        })
    }

    pub fn summary_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "formatted_name": self.formatted_name,
            "type": self.type_,
            "category": self.category,
            "format": self.format,
            "set_code": self.set_code,
            "set_code_upper": self.set_code_upper,
            "set_name": self.set_name,
            "release_date": self.release_date,
            "main_count": self.main_count,
            "sideboard_count": self.sideboard_count,
            "commander_count": self.commander_count,
            "dck_path": self.dck_path(),
            "source": self.source,
        })
    }

    pub fn detail_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "formatted_name": self.formatted_name,
            "type": self.type_,
            "category": self.category,
            "format": self.format,
            "set_code": self.set_code,
            "set_code_upper": self.set_code_upper,
            "set_name": self.set_name,
            "release_date": self.release_date,
            "cards": self.cards,
            "sideboard": self.sideboard,
            "commander": self.commander,
            "main_count": self.main_count,
            "sideboard_count": self.sideboard_count,
            "commander_count": self.commander_count,
            "dck_path": self.dck_path(),
            "source": self.source,
            "deck_sha256": self.deck_sha256,
        })
    }

    pub fn dck_text(&self) -> Result<String> {
        build_dck_text(
            &self.formatted_name,
            &self.set_name,
            &self.set_code,
            &self.release_date,
            &self.cards,
            &self.sideboard,
        )
    }
}

fn insert_prepared(tx: &Transaction, p: &PreparedDeck, source: &str) -> Result<(i64, bool)> {
    let cards_json = serde_json::to_string(&p.cards)?;
    let sideboard_json = serde_json::to_string(&p.sideboard)?;
    let commander_json = serde_json::to_string(&p.commander)?;
    let deck_sha = sha256_hex(serde_json::to_string(&p.export_json())?.as_bytes());
    let existing: Option<i64> = tx
        .query_row(
            "SELECT id FROM decks WHERE formatted_name = ?1 AND type = ?2 AND set_code_upper = ?3",
            params![p.formatted_name, p.type_, p.set_code_upper],
            |row| row.get(0),
        )
        .optional()?;
    let (id, inserted) = if let Some(id) = existing {
        tx.execute(
            "UPDATE decks SET name=?1, category=?2, format=?3, set_code=?4, set_name=?5,
             release_date=?6, cards_json=?7, sideboard_json=?8, commander_json=?9,
             main_count=?10, sideboard_count=?11, commander_count=?12, source=?13,
             deck_sha256=?14, updated_at=datetime('now') WHERE id=?15",
            params![
                p.name,
                p.category,
                p.format,
                p.set_code,
                p.set_name,
                p.release_date,
                cards_json,
                sideboard_json,
                commander_json,
                p.main_count,
                p.sideboard_count,
                p.commander_count,
                source,
                deck_sha,
                id,
            ],
        )?;
        (id, false)
    } else {
        tx.execute(
            "INSERT INTO decks(name, formatted_name, type, category, format, set_code,
             set_code_upper, set_name, release_date, cards_json, sideboard_json,
             commander_json, main_count, sideboard_count, commander_count, source, deck_sha256)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
            params![
                p.name,
                p.formatted_name,
                p.type_,
                p.category,
                p.format,
                p.set_code,
                p.set_code_upper,
                p.set_name,
                p.release_date,
                cards_json,
                sideboard_json,
                commander_json,
                p.main_count,
                p.sideboard_count,
                p.commander_count,
                source,
                deck_sha,
            ],
        )?;
        (tx.last_insert_rowid(), true)
    };
    tx.execute("DELETE FROM deck_cards WHERE deck_id = ?1", params![id])?;
    for (board, list) in [
        ("main", &p.cards),
        ("sideboard", &p.sideboard),
        ("commander", &p.commander),
    ] {
        for (pos, card) in list.iter().enumerate() {
            let card_name = card.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let sc = card.get("set_code").and_then(|v| v.as_str()).unwrap_or("");
            let number = card
                .get("number")
                .and_then(|v| v.as_str())
                .or_else(|| card.get("number").and_then(|v| v.as_str()))
                .unwrap_or("");
            let count = card
                .get("count")
                .and_then(|v| v.as_i64())
                .unwrap_or(1);
            tx.execute(
                "INSERT INTO deck_cards(deck_id, board, position, card_name, set_code, number, count)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![id, board, pos as i64, card_name, sc, number, count],
            )?;
        }
    }
    Ok((id, inserted))
}

#[derive(Debug, Clone, Default)]
pub struct ListQuery {
    pub q: Option<String>,
    pub type_: Option<String>,
    pub set: Option<String>,
    pub format: Option<String>,
    pub category: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

pub struct App {
    pub conn: Connection,
    pub data_dir: PathBuf,
}

impl App {
    pub fn open(data_dir: &Path) -> Result<App> {
        fs::create_dir_all(data_dir)?;
        let _ = fs::set_permissions(data_dir, fs::Permissions::from_mode(0o700));
        let conn = open_db(data_dir, &[("0001_init", MIGRATION_INIT)])?;
        let mut app = App {
            conn,
            data_dir: data_dir.to_path_buf(),
        };
        app.seed_if_empty()?;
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
        let deck_count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM decks", [], |r| r.get(0))?;
        if deck_count == 0 {
            let fixtures = [
                ("fixtures/precons_m21.json", FIXTURE_M21),
                ("fixtures/precons_extra.json", FIXTURE_EXTRA),
            ];
            let tx = self.conn.transaction()?;
            for (name, bytes) in fixtures {
                let doc: Value = serde_json::from_slice(bytes)
                    .with_context(|| format!("parse embedded fixture {name}"))?;
                let decks = doc
                    .get("decks")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default();
                for deck in decks {
                    let prepared = prepare_deck(&deck).map_err(|errs| {
                        anyhow!("invalid embedded deck in {name}: {}", errs.join(", "))
                    })?;
                    insert_prepared(&tx, &prepared, &format!("embedded:{name}"))?;
                }
            }
            tx.execute(
                "INSERT INTO meta(key, value) VALUES('seeded', '1')
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [],
            )?;
            tx.commit()?;
            for (name, sha, bytes) in fixture_hashes() {
                record_provenance(
                    &self.data_dir,
                    &format!("embedded:{name}"),
                    &sha,
                    bytes,
                )?;
            }
        } else {
            self.conn.execute(
                "INSERT INTO meta(key, value) VALUES('seeded', '1')
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [],
            )?;
        }
        Ok(())
    }

    pub fn status_summary(&self) -> Result<Value> {
        let decks: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM decks", [], |r| r.get(0))?;
        let deck_cards: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM deck_cards", [], |r| r.get(0))?;
        let distinct_cards: i64 = self
            .conn
            .query_row("SELECT COUNT(DISTINCT card_name) FROM deck_cards", [], |r| {
                r.get(0)
            })?;
        let imports: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM imports", [], |r| r.get(0))?;
        let fixtures: Vec<Value> = fixture_hashes()
            .into_iter()
            .map(|(path, sha, bytes)| json!({"path": path, "sha256": sha, "bytes": bytes}))
            .collect();
        Ok(json!({
            "port": PORT_ID,
            "version": VERSION,
            "data_dir": self.data_dir.display().to_string(),
            "decks": decks,
            "deck_cards": deck_cards,
            "distinct_cards": distinct_cards,
            "imports": imports,
            "fixtures": fixtures,
            "decks_folder": DECKS_FOLDER,
            "source_policy": {
                "scraping": false,
                "network": false,
                "third_party_mirror": false,
                "runtime": "rust-single-binary",
                "data_sources": ["committed fixtures", "user-supplied imports"],
                "unlicensed_upstream_dataset": "blocked: 8ullyMaguire decks_v2.json is not redistributed",
            },
            "provenance": "fixtures + imports hashed in provenance.jsonl",
        }))
    }

    pub fn health_extra(&self) -> Result<Value> {
        let decks: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM decks", [], |r| r.get(0))?;
        let deck_cards: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM deck_cards", [], |r| r.get(0))?;
        let distinct_cards: i64 = self
            .conn
            .query_row("SELECT COUNT(DISTINCT card_name) FROM deck_cards", [], |r| {
                r.get(0)
            })?;
        Ok(json!({
            "decks": decks,
            "cards": deck_cards,
            "distinct_cards": distinct_cards,
            "api": "/api",
        }))
    }

    pub fn find_deck(&self, selector: &str) -> Result<DeckRecord> {
        let sel = selector.trim();
        if sel.is_empty() {
            bail!("bad_query: deck selector is required");
        }
        let sql_id = format!("SELECT {DECK_COLS} FROM decks WHERE id = ?1");
        let sql_name = format!(
            "SELECT {DECK_COLS} FROM decks
             WHERE formatted_name = ?1 COLLATE NOCASE OR name = ?1 COLLATE NOCASE
             ORDER BY CASE WHEN formatted_name = ?1 COLLATE NOCASE THEN 0 ELSE 1 END, id
             LIMIT 1"
        );
        let mut found: Option<DeckRecord> = None;
        if let Ok(id) = sel.parse::<i64>() {
            found = self
                .conn
                .query_row(&sql_id, params![id], DeckRecord::from_row)
                .optional()?;
        }
        if found.is_none() {
            found = self
                .conn
                .query_row(&sql_name, params![sel], DeckRecord::from_row)
                .optional()?;
        }
        found.ok_or_else(|| anyhow!("not_found: deck '{selector}' not found"))
    }

    pub fn deck_detail(&self, selector: &str) -> Result<Value> {
        Ok(self.find_deck(selector)?.detail_json())
    }

    pub fn deck_export_json(&self, selector: &str) -> Result<Value> {
        Ok(self.find_deck(selector)?.export_json())
    }

    pub fn deck_dck(&self, selector: &str) -> Result<(String, String)> {
        let record = self.find_deck(selector)?;
        let text = record.dck_text()?;
        Ok((record.formatted_name, text))
    }

    pub fn list_decks(&self, q: &ListQuery) -> Result<Value> {
        let limit = q.limit.unwrap_or(DEFAULT_LIMIT);
        if !(0..=MAX_LIMIT).contains(&limit) {
            bail!("bad_query: limit must be between 0 and {MAX_LIMIT}");
        }
        let offset = q.offset.unwrap_or(0);
        if offset < 0 {
            bail!("bad_query: offset must be non-negative");
        }
        let mut where_parts: Vec<String> = Vec::new();
        let mut sql_params: Vec<SqlValue> = Vec::new();
        if let Some(text) = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let pat = format!("%{}%", text.to_lowercase());
            where_parts.push(
                "(LOWER(name) LIKE ? OR LOWER(formatted_name) LIKE ? OR LOWER(set_name) LIKE ? OR LOWER(set_code) LIKE ?)"
                    .to_string(),
            );
            for _ in 0..4 {
                sql_params.push(SqlValue::Text(pat.clone()));
            }
        }
        if let Some(v) = q.type_.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            where_parts.push("LOWER(type) = LOWER(?)".to_string());
            sql_params.push(SqlValue::Text(v.to_string()));
        }
        if let Some(v) = q.set.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            where_parts.push("set_code_upper = UPPER(?)".to_string());
            sql_params.push(SqlValue::Text(v.to_string()));
        }
        if let Some(v) = q.format.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            where_parts.push("LOWER(COALESCE(format, '')) = LOWER(?)".to_string());
            sql_params.push(SqlValue::Text(v.to_string()));
        }
        if let Some(v) = q
            .category
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            where_parts.push("LOWER(COALESCE(category, '')) = LOWER(?)".to_string());
            sql_params.push(SqlValue::Text(v.to_string()));
        }
        let clause = if where_parts.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", where_parts.join(" AND "))
        };
        let count_sql = format!("SELECT COUNT(*) FROM decks{clause}");
        let total: i64 = self.conn.query_row(
            &count_sql,
            rusqlite::params_from_iter(sql_params.iter()),
            |r| r.get(0),
        )?;
        let list_sql = format!("SELECT {DECK_COLS} FROM decks{clause} ORDER BY id LIMIT ? OFFSET ?");
        sql_params.push(SqlValue::Integer(limit));
        sql_params.push(SqlValue::Integer(offset));
        let mut stmt = self.conn.prepare(&list_sql)?;
        let rows = stmt.query_map(
            rusqlite::params_from_iter(sql_params.iter()),
            DeckRecord::from_row,
        )?;
        let mut decks = Vec::new();
        for row in rows {
            decks.push(row?.summary_json());
        }
        Ok(json!({
            "total": total,
            "count": decks.len(),
            "limit": limit,
            "offset": offset,
            "decks": decks,
        }))
    }

    pub fn search(&self, q: &ListQuery) -> Result<Value> {
        self.list_decks(q)
    }

    pub fn pool(
        &self,
        q: Option<&str>,
        deck_selector: Option<&str>,
        board: Option<&str>,
        limit: Option<i64>,
    ) -> Result<Value> {
        self.pool_page(q, deck_selector, board, limit, None)
    }

    pub fn pool_page(
        &self,
        q: Option<&str>,
        deck_selector: Option<&str>,
        board: Option<&str>,
        limit: Option<i64>,
        offset: Option<i64>,
    ) -> Result<Value> {
        let limit = limit.unwrap_or(POOL_DEFAULT_LIMIT);
        if !(0..=MAX_LIMIT).contains(&limit) {
            bail!("bad_query: limit must be between 0 and {MAX_LIMIT}");
        }
        let offset = offset.unwrap_or(0);
        if offset < 0 {
            bail!("bad_query: offset must be non-negative");
        }
        let mut deck_id: Option<i64> = None;
        if let Some(sel) = deck_selector.filter(|s| !s.trim().is_empty()) {
            let record = self.find_deck(sel)?;
            deck_id = Some(record.id);
        }
        let board = match board.map(str::trim).filter(|s| !s.is_empty()) {
            None => None,
            Some(b) if matches!(b, "main" | "sideboard" | "commander") => Some(b.to_string()),
            Some(b) => bail!("bad_query: board must be main, sideboard or commander (got '{b}')"),
        };
        let mut where_parts: Vec<String> = Vec::new();
        let mut sql_params: Vec<SqlValue> = Vec::new();
        if let Some(text) = q.map(str::trim).filter(|s| !s.is_empty()) {
            where_parts.push("LOWER(dc.card_name) LIKE ?".to_string());
            sql_params.push(SqlValue::Text(format!("%{}%", text.to_lowercase())));
        }
        if let Some(id) = deck_id {
            where_parts.push("dc.deck_id = ?".to_string());
            sql_params.push(SqlValue::Integer(id));
        }
        if let Some(b) = board.as_deref() {
            where_parts.push("dc.board = ?".to_string());
            sql_params.push(SqlValue::Text(b.to_string()));
        }
        let clause = if where_parts.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", where_parts.join(" AND "))
        };
        let base = format!(
            "FROM deck_cards dc JOIN decks d ON d.id = dc.deck_id{clause}"
        );
        let total: i64 = self.conn.query_row(
            &format!("SELECT COUNT(*) {base}"),
            rusqlite::params_from_iter(sql_params.iter()),
            |r| r.get(0),
        )?;
        let sql = format!(
            "SELECT dc.deck_id, d.name, d.formatted_name, dc.board, dc.card_name,
                    dc.set_code, dc.number, dc.count
             {base}
             ORDER BY dc.card_name COLLATE NOCASE, dc.set_code, dc.number, dc.deck_id, dc.board
             LIMIT ? OFFSET ?"
        );
        sql_params.push(SqlValue::Integer(limit));
        sql_params.push(SqlValue::Integer(offset));
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(
            rusqlite::params_from_iter(sql_params.iter()),
            |row| {
                Ok(json!({
                    "deck_id": row.get::<_, i64>(0)?,
                    "deck_name": row.get::<_, String>(1)?,
                    "deck_slug": row.get::<_, String>(2)?,
                    "board": row.get::<_, String>(3)?,
                    "name": row.get::<_, String>(4)?,
                    "set_code": row.get::<_, String>(5)?,
                    "number": row.get::<_, String>(6)?,
                    "count": row.get::<_, i64>(7)?,
                }))
            },
        )?;
        let mut cards = Vec::new();
        for row in rows {
            cards.push(row?);
        }
        Ok(json!({
            "q": q,
            "deck_id": deck_id,
            "board": board,
            "total": total,
            "count": cards.len(),
            "limit": limit,
            "offset": offset,
            "precon_only": true,
            "cards": cards,
        }))
    }

    pub fn ingest_conversion(&mut self, conv: &Conversion, source: &str) -> Result<Value> {
        let mut inserted = 0i64;
        let mut updated = 0i64;
        {
            let tx = self.conn.transaction()?;
            for item in &conv.valid {
                let (_, is_new) = insert_prepared(&tx, &item.prepared, source)?;
                if is_new {
                    inserted += 1;
                } else {
                    updated += 1;
                }
            }
            tx.execute(
                "INSERT INTO imports(source, sha256, bytes, imported, skipped)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    source,
                    conv.sha256,
                    conv.bytes as i64,
                    conv.valid.len() as i64,
                    conv.errors.len() as i64,
                ],
            )?;
            tx.commit()?;
        }
        record_provenance(
            &self.data_dir,
            &format!("import:{source}"),
            &conv.sha256,
            conv.bytes,
        )?;
        let decks: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM decks", [], |r| r.get(0))?;
        Ok(json!({
            "source": source,
            "sha256": conv.sha256,
            "bytes": conv.bytes,
            "total": conv.total,
            "imported": conv.valid.len(),
            "inserted": inserted,
            "updated": updated,
            "skipped": conv.errors.len(),
            "errors": conv.errors,
            "provenance_recorded": true,
            "decks": decks,
        }))
    }

    pub fn import_payload(&mut self, raw: &str, source: &str) -> Result<Value> {
        let conv = convert_payload(raw)?;
        self.ingest_conversion(&conv, source)
    }

    pub fn note_migration(
        &self,
        source: &str,
        sha: &str,
        bytes: usize,
        migrated: usize,
        errors: usize,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO imports(source, sha256, bytes, imported, skipped)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                source,
                sha,
                bytes as i64,
                migrated as i64,
                errors as i64,
            ],
        )?;
        record_provenance(
            &self.data_dir,
            &format!("migrate:{source}"),
            sha,
            bytes,
        )?;
        Ok(())
    }

    pub fn migrate_to_dir(
        &mut self,
        raw: &str,
        out_dir: &Path,
        error_file: Option<&Path>,
        import_to_db: bool,
        source: &str,
    ) -> Result<Value> {
        let conv = convert_payload(raw)?;
        fs::create_dir_all(out_dir)
            .with_context(|| format!("create output dir {}", out_dir.display()))?;
        let mut files = Vec::new();
        for item in &conv.valid {
            let dest = out_dir.join(&item.rel_path);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&dest, item.dck.as_bytes())
                .with_context(|| format!("write {}", dest.display()))?;
            files.push(json!({
                "path": item.rel_path,
                "deck": item.prepared.name,
                "sha256": sha256_hex(item.dck.as_bytes()),
                "bytes": item.dck.len(),
            }));
        }
        let error_path = if !conv.error_decks.is_empty() {
            let path = error_file
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| out_dir.join("error_decks.json"));
            if let Some(parent) = path.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent)?;
                }
            }
            fs::write(&path, serde_json::to_string_pretty(&conv.error_decks)?)?;
            Some(path)
        } else {
            None
        };
        let import_summary = if import_to_db {
            Some(self.ingest_conversion(&conv, source)?)
        } else {
            self.note_migration(
                source,
                &conv.sha256,
                conv.bytes,
                conv.valid.len(),
                conv.errors.len(),
            )?;
            None
        };
        Ok(json!({
            "source": source,
            "sha256": conv.sha256,
            "bytes": conv.bytes,
            "total": conv.total,
            "migrated": conv.valid.len(),
            "errors": conv.errors.len(),
            "error_details": conv.errors,
            "files": files,
            "out_dir": out_dir.display().to_string(),
            "error_file": error_path.map(|p| p.display().to_string()),
            "imported_to_db": import_to_db,
            "import": import_summary,
        }))
    }

    pub fn export_all_json(&self) -> Result<Value> {
        let sql = format!("SELECT {DECK_COLS} FROM decks ORDER BY id");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], DeckRecord::from_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?.export_json());
        }
        Ok(Value::Array(out))
    }

    pub fn export_all_dck(&self) -> Result<Value> {
        let sql = format!("SELECT {DECK_COLS} FROM decks ORDER BY id");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], DeckRecord::from_row)?;
        let mut files = Vec::new();
        for row in rows {
            let record = row?;
            let content = record.dck_text()?;
            files.push(json!({
                "id": record.id,
                "path": record.dck_path(),
                "content": content,
                "sha256": sha256_hex(content.as_bytes()),
            }));
        }
        Ok(json!({
            "format": "dck",
            "count": files.len(),
            "decks_folder": DECKS_FOLDER,
            "files": files,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn temp_app() -> (tempfile::TempDir, App) {
        let dir = tempfile::tempdir().unwrap();
        let app = App::open(dir.path()).unwrap();
        (dir, app)
    }

    fn fixture_doc(name: &str) -> Value {
        let bytes = match name {
            "m21" => FIXTURE_M21,
            "extra" => FIXTURE_EXTRA,
            _ => panic!("unknown fixture"),
        };
        serde_json::from_slice(bytes).unwrap()
    }

    fn fixture_deck(fixture: &str, deck_name: &str) -> Value {
        fixture_doc(fixture)["decks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["name"].as_str() == Some(deck_name))
            .unwrap()
            .clone()
    }

    #[test]
    fn p14_format_name_and_dck_text_exact() {
        assert_eq!(format_deck_name("deckname"), "deckname");
        assert_eq!(format_deck_name("deck_name"), "deckname");
        assert_eq!(format_deck_name("deck name"), "deck_name");
        assert_eq!(format_deck_name("deck-name"), "deck_name");
        assert_eq!(format_deck_name("Deck Name-Test!"), "deck_name_test");
        assert_eq!(format_deck_name("DeckName%1234"), "deckname1234");
        assert_eq!(format_deck_name("Hare Raising! / ../x"), "hare_raising__x");
        assert_eq!(format_deck_name("Foo, Bar - Baz"), "foo_bar___baz");
        assert_eq!(format_deck_name("A--B"), "a__b");
        assert_eq!(format_deck_name("A  B"), "a__b");
        assert_eq!(format_deck_name("A_B"), "ab");
        assert_eq!(format_deck_name(""), "");
        assert_eq!(format_deck_name("!@#$%^&*()"), "");
        assert_eq!(format_deck_name("Café Deck"), "caf_deck");
        assert_eq!(format_deck_name("Élan Vital"), "lan_vital");

        let (_dir, app) = temp_app();
        let (slug, text) = app.deck_dck("Hare Raising").unwrap();
        assert_eq!(slug, "hare_raising");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "// hare_raising");
        assert_eq!(lines[1], "// Set: Bloomburrow (BLB)");
        assert_eq!(lines[2], "// Release Date: 2024-08-02");
        assert_eq!(lines[3], "");
        assert_eq!(lines[4], "1 [blb:380] Byrke, Long Ear of the Law");
        assert!(text.ends_with("\nSB:"), "empty sideboard must keep SB: trailer");

        let (_slug_c, cmd_text) = app.deck_dck("Enchantress Rubinia").unwrap();
        assert!(cmd_text.contains("3 [td0:A142] Plains"));
        assert!(cmd_text.contains("10 [td0:*] Forest"));
        assert!(cmd_text.contains("\nSB:"));
    }

    #[test]
    fn p14_golden_dck_byte_equality() {
        let (_dir, app) = temp_app();
        let (_slug, text) = app.deck_dck("Hare Raising").unwrap();
        let golden = std::str::from_utf8(FIXTURE_GOLDEN).unwrap();
        assert_eq!(text, golden, "exported .dck must equal golden fixture bytes");
        assert_eq!(text.as_bytes(), FIXTURE_GOLDEN);
        assert_eq!(
            sha256_hex(FIXTURE_GOLDEN),
            "5eb638e7414de7b5e1b7117a554afa4770791a0d7eee501ffda3fca53905b588"
        );
    }

    #[test]
    fn p14_seed_m21_fixture_subset_and_metadata() {
        let (dir, app) = temp_app();
        let list = app.list_decks(&ListQuery::default()).unwrap();
        assert_eq!(list["total"], 6);
        assert_eq!(list["count"], 6);
        let names: Vec<String> = list["decks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["name"].as_str().unwrap().to_string())
            .collect();
        for expected in [
            "Hare Raising",
            "Blue-Black",
            "Red-White",
            "Pirates",
            "Enchantress Rubinia",
            "Call of the Kor - Advanced Deck",
        ] {
            assert!(names.contains(&expected.to_string()), "missing {expected}");
        }
        let hare = app.find_deck("Hare Raising").unwrap();
        assert_eq!(hare.type_, "Starter Kit");
        assert_eq!(hare.category.as_deref(), Some("deck"));
        assert_eq!(hare.format.as_deref(), Some("standard"));
        assert_eq!(hare.set_code, "blb");
        assert_eq!(hare.set_code_upper, "BLB");
        assert_eq!(hare.set_name, "Bloomburrow");
        assert_eq!(hare.release_date, "2024-08-02");
        assert_eq!(hare.cards.len(), 22);
        assert_eq!(hare.main_count, 60);
        assert_eq!(hare.dck_path(), "Preconstructed Decks/Starter Kit/BLB/hare_raising.dck");
        assert_eq!(hare.source, "embedded:fixtures/precons_m21.json");

        let prov = fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap();
        for (_name, sha, _bytes) in fixture_hashes() {
            assert!(prov.contains(&sha), "missing fixture provenance {sha}");
        }
        let lines_before = prov.lines().count();
        let _app2 = App::open(dir.path()).unwrap();
        let prov2 = fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap();
        assert_eq!(lines_before, prov2.lines().count(), "provenance must not duplicate on reopen");
        assert_eq!(fs::metadata(dir.path().join("port.sqlite3")).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::metadata(dir.path()).unwrap().permissions().mode() & 0o777, 0o700);
    }

    #[test]
    fn p14_commander_and_sideboard_fields() {
        let (_dir, app) = temp_app();
        let cmd = app.find_deck("Enchantress Rubinia").unwrap();
        assert_eq!(cmd.format.as_deref(), Some("commander"));
        assert_eq!(cmd.set_code, "td0");
        assert_eq!(cmd.set_name, "Magic Online Theme Decks");
        assert_eq!(cmd.release_date, "2009-08-26");
        assert_eq!(cmd.commander.len(), 1);
        assert_eq!(cmd.commander[0]["name"], "Rubinia Soulsinger");
        assert_eq!(cmd.commander[0]["count"], 1);
        assert_eq!(cmd.main_count, 99);
        assert_eq!(cmd.commander_count, 1);
        assert_eq!(cmd.sideboard_count, 0);
        let exported = cmd.export_json();
        assert_eq!(exported["commander"], serde_json::to_value(&cmd.commander).unwrap());
        assert_eq!(cmd.dck_path(), "Preconstructed Decks/MTGO Commander Deck/TD0/enchantress_rubinia.dck");

        let call = app.find_deck("Call of the Kor - Advanced Deck").unwrap();
        assert_eq!(call.main_count, 60);
        assert_eq!(call.sideboard.len(), 10);
        assert_eq!(call.sideboard_count, 15);
        assert_eq!(call.commander.len(), 0);
        assert_eq!(call.set_name, "Stronghold");
        assert_eq!(call.set_code_upper, "STH");
        let call_text = call.dck_text().unwrap();
        assert!(call_text.starts_with("// call_of_the_kor___advanced_deck\n// Set: Stronghold (STH)\n// Release Date: 1998-03-02\n\n"));
        assert!(call_text.contains("\nSB:\n1 [sth:*] Angelic Renewal"));
        assert_eq!(call_text.lines().filter(|l| l.starts_with("SB:")).count(), 1);
    }

    #[test]
    fn p14_json_export_roundtrip_fields() {
        let (_dir, mut app) = temp_app();
        let call_fixture = fixture_deck("extra", "Call of the Kor - Advanced Deck");
        let call = app.find_deck("Call of the Kor - Advanced Deck").unwrap();
        let exported = call.export_json();
        for key in ["name", "type", "category", "format", "set_code", "set_name", "release_date", "cards", "sideboard", "commander"] {
            assert_eq!(exported[key], call_fixture[key], "mismatch on {key}");
        }
        assert_eq!(exported.as_object().unwrap().len(), 10);
        let all = app.export_all_json().unwrap();
        assert_eq!(all.as_array().unwrap().len(), 6);
        let raw = serde_json::to_string(&all).unwrap();
        let res = app.import_payload(&raw, "test:roundtrip").unwrap();
        assert_eq!(res["total"], 6);
        assert_eq!(res["imported"], 6);
        assert_eq!(res["inserted"], 0);
        assert_eq!(res["updated"], 6);
        assert_eq!(res["skipped"], 0);
        assert_eq!(res["provenance_recorded"], true);
        assert_eq!(app.export_all_json().unwrap(), all);
        let after = app.find_deck("Call of the Kor - Advanced Deck").unwrap();
        assert_eq!(after.export_json(), exported);
    }

    #[test]
    fn p14_migrate_writes_dck_tree_and_errors() {
        let (dir, mut app) = temp_app();
        let call = fixture_deck("extra", "Call of the Kor - Advanced Deck");
        let hare = fixture_deck("m21", "Hare Raising");
        let mut missing_date = hare.clone();
        missing_date["name"] = json!("Broken Missing Date");
        missing_date.as_object_mut().unwrap().remove("release_date");
        let mut missing_count = hare.clone();
        missing_count["name"] = json!("Broken Card Count");
        missing_count["cards"][0].as_object_mut().unwrap().remove("count");
        let payload = json!([call, missing_date, missing_count, hare]);
        let raw = serde_json::to_string(&payload).unwrap();
        let out = dir.path().join("migrated");
        let err_file = dir.path().join("errors_out.json");
        let res = app
            .migrate_to_dir(
                &raw,
                &out,
                Some(&err_file),
                true,
                "cli:migrate:test",
            )
            .unwrap();
        assert_eq!(res["total"], 4);
        assert_eq!(res["migrated"], 2);
        assert_eq!(res["errors"], 2);
        assert_eq!(res["error_file"], err_file.display().to_string());
        let details = res["error_details"].as_array().unwrap();
        assert_eq!(details.len(), 2);
        assert_eq!(details[0]["name"], "Broken Missing Date");
        assert_eq!(details[0]["errors"], json!(["release_date"]));
        assert_eq!(details[1]["name"], "Broken Card Count");
        assert_eq!(details[1]["errors"], json!(["cards[0].count"]));

        let hare_dest = out.join("Preconstructed Decks/Starter Kit/BLB/hare_raising.dck");
        let call_dest = out.join("Preconstructed Decks/Advanced Deck/STH/call_of_the_kor___advanced_deck.dck");
        assert_eq!(fs::read(&hare_dest).unwrap(), FIXTURE_GOLDEN);
        let call_text = fs::read_to_string(&call_dest).unwrap();
        assert!(call_text.starts_with("// call_of_the_kor___advanced_deck"));
        assert!(call_text.contains("\nSB:\n1 [sth:*] Angelic Renewal"));
        let err_doc: Value = serde_json::from_slice(&fs::read(&err_file).unwrap()).unwrap();
        assert_eq!(err_doc.as_array().unwrap().len(), 2);
        assert_eq!(err_doc[0]["name"], "Broken Missing Date");
        assert_eq!(err_doc[1]["name"], "Broken Card Count");

        assert_eq!(res["imported_to_db"], true);
        assert_eq!(res["import"]["imported"], 2);
        assert_eq!(res["import"]["updated"], 2);
        assert_eq!(res["import"]["inserted"], 0);
        let prov = fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap();
        assert!(prov.contains("import:cli:migrate:test"), "{prov}");
        assert!(prov.contains(&sha256_hex(raw.as_bytes())));

        // Parse a generated .dck back to JSON fields.
        let parsed = parse_dck(&call_text).unwrap();
        assert_eq!(parsed["name"], "call_of_the_kor___advanced_deck");
        assert_eq!(parsed["set_name"], "Stronghold");
        assert_eq!(parsed["set_code"], "STH");
        assert_eq!(parsed["cards"].as_array().unwrap().len(), 14);
        assert_eq!(parsed["sideboard"].as_array().unwrap().len(), 10);
        assert_eq!(parsed["cards"][0]["name"], "Infantry Veteran");
    }

    #[test]
    fn p14_parse_dck_roundtrip() {
        let golden = std::str::from_utf8(FIXTURE_GOLDEN).unwrap();
        let parsed = parse_dck(golden).unwrap();
        assert_eq!(parsed["name"], "hare_raising");
        assert_eq!(parsed["set_name"], "Bloomburrow");
        assert_eq!(parsed["set_code"], "BLB");
        assert_eq!(parsed["release_date"], "2024-08-02");
        assert_eq!(parsed["cards"].as_array().unwrap().len(), 22);
        assert_eq!(parsed["cards"][0], json!({"count":1,"name":"Byrke, Long Ear of the Law","set_code":"blb","number":"380"}));
        assert_eq!(parsed["sideboard"].as_array().unwrap().len(), 0);
        assert!(parse_dck("// bad\nnot a card line").is_err());
        assert!(parse_dck("// Set: X (X)\n// Release Date: 2020-01-01\n\n1 [x:1] Card").is_err());
    }

    #[test]
    fn p14_import_provenance_and_validation() {
        let (dir, mut app) = temp_app();
        let call = fixture_deck("extra", "Call of the Kor - Advanced Deck");
        let mut bad_missing_name = call.clone();
        bad_missing_name["name"] = json!("Bad Missing Name");
        bad_missing_name.as_object_mut().unwrap().remove("name");
        let mut bad_card = call.clone();
        bad_card["name"] = json!("Bad Card");
        bad_card["cards"][0].as_object_mut().unwrap().remove("set_code");
        let payload = json!([call, bad_missing_name, bad_card]);
        let raw = serde_json::to_string(&payload).unwrap();
        let res = app.import_payload(&raw, "test:import").unwrap();
        assert_eq!(res["total"], 3);
        assert_eq!(res["imported"], 1);
        assert_eq!(res["updated"], 1);
        assert_eq!(res["inserted"], 0);
        assert_eq!(res["skipped"], 2);
        assert_eq!(res["provenance_recorded"], true);
        let errors = res["errors"].as_array().unwrap();
        assert_eq!(errors.len(), 2);
        assert_eq!(errors[0]["name"], "");
        assert_eq!(errors[0]["errors"], json!(["name"]));
        assert_eq!(errors[1]["name"], "Bad Card");
        assert_eq!(errors[1]["errors"], json!(["cards[0].set_code"]));
        let prov = fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap();
        assert!(prov.contains("import:test:import"));
        assert!(prov.contains(&sha256_hex(raw.as_bytes())));
        // Upstream format_deck_name drops pre-existing underscores.
        let mut underscore_deck = call.clone();
        underscore_deck["name"] = json!("Hare_Raising");
        let conv = convert_payload(&serde_json::to_string(&[underscore_deck]).unwrap()).unwrap();
        assert_eq!(conv.valid.len(), 1);
        assert_eq!(
            conv.valid[0].rel_path,
            "Preconstructed Decks/Advanced Deck/STH/hareraising.dck"
        );
        assert!(conv.valid[0].dck.starts_with("// hareraising\n"));
        assert!(app.import_payload("{\"foo\": 1}", "test:bad").is_err());
        assert!(app.import_payload("not json", "test:bad").is_err());
        let err = app.import_payload("{\"foo\": 1}", "test:bad").unwrap_err();
        assert!(format!("{err:#}").starts_with("bad_request:"), "{err:#}");
    }

    #[test]
    fn p14_pool_search_filters() {
        let (_dir, app) = temp_app();
        let all = app.pool(None, None, None, None).unwrap();
        assert_eq!(all["precon_only"], true);
        assert!(all["total"].as_i64().unwrap() >= 190, "{all}");
        let plains = app.pool(Some("plains"), None, None, None).unwrap();
        assert!(plains["count"].as_i64().unwrap() >= 4, "{plains}");
        for card in plains["cards"].as_array().unwrap() {
            assert!(card["name"].as_str().unwrap().to_lowercase().contains("plains"));
        }
        let rubinia = app.pool(Some("Rubinia"), None, Some("commander"), None).unwrap();
        assert_eq!(rubinia["count"], 1);
        assert_eq!(rubinia["cards"][0]["name"], "Rubinia Soulsinger");
        assert_eq!(rubinia["cards"][0]["board"], "commander");
        let commander = app.find_deck("Enchantress Rubinia").unwrap();
        let by_deck = app.pool(Some("Forest"), Some("Enchantress Rubinia"), Some("main"), None).unwrap();
        assert_eq!(by_deck["deck_id"], commander.id);
        assert_eq!(by_deck["count"], 1);
        assert_eq!(by_deck["cards"][0]["count"], 10);
        let side = app.pool(None, Some("Call of the Kor - Advanced Deck"), Some("sideboard"), None).unwrap();
        assert_eq!(side["count"], 10);
        assert!(app.pool(None, None, Some("board"), None).is_err());
        assert!(app.pool(None, Some("No Such Deck"), None, None).is_err());
        let limited = app.pool(Some("Plains"), None, None, Some(1)).unwrap();
        assert_eq!(limited["count"], 1);
        assert!(limited["total"].as_i64().unwrap() >= 4);
        let first_page = app.pool_page(None, None, None, Some(5), Some(0)).unwrap();
        let second_page = app.pool_page(None, None, None, Some(5), Some(5)).unwrap();
        assert_eq!(first_page["count"], 5);
        assert_eq!(second_page["count"], 5);
        assert_eq!(second_page["offset"], 5);
        assert_ne!(first_page["cards"], second_page["cards"]);
        assert_eq!(first_page["total"], second_page["total"]);
        assert!(app.pool_page(None, None, None, None, Some(-1)).is_err());
    }

    #[test]
    fn p14_browse_filters_and_pagination() {
        let (_dir, app) = temp_app();
        let all = app.list_decks(&ListQuery::default()).unwrap();
        assert_eq!(all["total"], 6);
        let hare = app.list_decks(&ListQuery { q: Some("hare".into()), ..Default::default() }).unwrap();
        assert_eq!(hare["total"], 1);
        assert_eq!(hare["decks"][0]["name"], "Hare Raising");
        let starters = app.list_decks(&ListQuery { type_: Some("starter kit".into()), ..Default::default() }).unwrap();
        assert_eq!(starters["total"], 3);
        let set = app.list_decks(&ListQuery { set: Some("blb".into()), ..Default::default() }).unwrap();
        assert_eq!(set["total"], 1);
        let fmt = app.list_decks(&ListQuery { format: Some("commander".into()), ..Default::default() }).unwrap();
        assert_eq!(fmt["total"], 1);
        assert_eq!(fmt["decks"][0]["name"], "Enchantress Rubinia");
        let cat = app.list_decks(&ListQuery { category: Some("guide".into()), ..Default::default() }).unwrap();
        assert_eq!(cat["total"], 1);
        let none = app.list_decks(&ListQuery { q: Some("zzzz-no-match".into()), ..Default::default() }).unwrap();
        assert_eq!(none["total"], 0);
        assert_eq!(none["count"], 0);
        let page = app.list_decks(&ListQuery { limit: Some(2), offset: Some(1), ..Default::default() }).unwrap();
        assert_eq!(page["total"], 6);
        assert_eq!(page["count"], 2);
        assert_eq!(page["decks"][0]["id"], 2);
        assert!(app.list_decks(&ListQuery { limit: Some(-1), ..Default::default() }).is_err());
        assert!(app.list_decks(&ListQuery { limit: Some(1001), ..Default::default() }).is_err());
        assert!(app.list_decks(&ListQuery { offset: Some(-1), ..Default::default() }).is_err());
        let err = app.find_deck("does not exist").unwrap_err();
        assert!(format!("{err:#}").starts_with("not_found:"), "{err:#}");
    }

    #[test]
    fn p14_status_policy_and_health_shape() {
        let (dir, app) = temp_app();
        let status = app.status_summary().unwrap();
        assert_eq!(status["port"], PORT_ID);
        assert_eq!(status["version"], VERSION);
        assert_eq!(status["decks"], 6);
        assert_eq!(status["decks_folder"], "Preconstructed Decks");
        assert_eq!(status["source_policy"]["scraping"], false);
        assert_eq!(status["source_policy"]["network"], false);
        assert_eq!(status["source_policy"]["third_party_mirror"], false);
        assert_eq!(status["source_policy"]["runtime"], "rust-single-binary");
        assert_eq!(status["fixtures"].as_array().unwrap().len(), 3);
        for (name, sha, bytes) in fixture_hashes() {
            let found = status["fixtures"]
                .as_array()
                .unwrap()
                .iter()
                .find(|f| f["path"] == name)
                .unwrap();
            assert_eq!(found["sha256"], sha);
            assert_eq!(found["bytes"], bytes as u64);
        }
        let health = app.health_extra().unwrap();
        assert_eq!(health["decks"], 6);
        assert!(health["cards"].as_i64().unwrap() >= 190);
        assert_eq!(health["api"], "/api");
        assert_eq!(dir.path().join("port.sqlite3").exists(), true);
    }
}
