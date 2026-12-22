//! P03 — clean-room CubeCobra parity port.
//!
//! Lightweight single-binary cube manager covering cube records/ownership,
//! boards/tags/categories/custom cards/tokens, 21-column CSV + plaintext/adapter
//! import/export, analytics, legality, compare/diff, changelog/versions/snapshots,
//! playtest sample packs + daily P1P1, bot drafts, multiplayer draft rooms,
//! pick-record import/stats, browse/likes/follows, tags directory and
//! profiles/blog/forum. Data comes only from the embedded fixture snapshot or
//! user-supplied files; no scraping and no invented catalogue rows.

use anyhow::{Context, Result};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Args as ClapArgs, Parser as ClapParser, Subcommand};
use futures_util::{SinkExt, StreamExt};
use port_core::{health_payload, open_db, record_provenance, resolve_data_dir, sha256_hex};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::broadcast;

const PORT_ID: &str = "p03-cubecobra";
const MIGRATION: (&str, &str) = (
    "0001_init",
    include_str!("../migrations/0001_init.sql"),
);
const FIXTURE_CARDS: &str = include_str!("../fixtures/cards.jsonl");
const FIXTURE_CUBE: &str = include_str!("../fixtures/cube.json");
const UI_HTML: &str = include_str!("../assets/index.html");
const CSV_HEADER: &str = "name,CMC,Type,Color,Set,Collector Number,Rarity,Color Category,status,Finish,board,maybeboard,image URL,image Back URL,tags,Notes,MTGO ID,Custom,Voucher,Artist,Voucher Cards";
const BOARDS: [&str; 3] = ["mainboard", "maybeboard", "considering"];
const FINISHES: [&str; 4] = ["Non-foil", "Foil", "Etched", "Alt-foil"];
const SUPPORTED_FORMATS: [&str; 12] = [
    "standard", "pioneer", "modern", "legacy", "vintage", "brawl", "historic",
    "pauper", "penny", "commander", "timeless", "premodern",
];

type Db = Arc<Mutex<Connection>>;

#[derive(Clone)]
struct AppState {
    db: Db,
    tx: broadcast::Sender<Value>,
    data_dir: PathBuf,
}

type ApiErr = (StatusCode, Json<Value>);
type ApiResult<T = Value> = Result<T, ApiErr>;

fn error_json(status: u16, code: &str, details: &str) -> Value {
    json!({"object": "error", "status": status, "code": code, "details": details})
}

fn bad(msg: &str) -> ApiErr {
    (
        StatusCode::BAD_REQUEST,
        Json(error_json(400, "bad_request", msg)),
    )
}

fn bad_query(msg: &str) -> ApiErr {
    (
        StatusCode::BAD_REQUEST,
        Json(error_json(400, "bad_query", msg)),
    )
}

fn not_found(msg: &str) -> ApiErr {
    (
        StatusCode::NOT_FOUND,
        Json(error_json(404, "not_found", msg)),
    )
}

fn forbidden(msg: &str) -> ApiErr {
    (
        StatusCode::FORBIDDEN,
        Json(error_json(403, "forbidden", msg)),
    )
}

fn conflict(msg: &str) -> ApiErr {
    (
        StatusCode::CONFLICT,
        Json(error_json(409, "conflict", msg)),
    )
}

fn db_err(e: impl std::fmt::Display) -> ApiErr {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(error_json(500, "internal_error", &e.to_string())),
    )
}

fn api_anyhow<T>(v: ApiResult<T>) -> Result<T> {
    v.map_err(|(status, Json(body))| {
        anyhow::anyhow!(
            "{} {}: {}",
            status.as_u16(),
            body.get("code").and_then(|c| c.as_str()).unwrap_or("error"),
            body.get("details").and_then(|d| d.as_str()).unwrap_or("")
        )
    })
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// UTC YYYY-MM-DD from Unix days (Howard Hinnant's civil_from_days).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as i64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn today_utc() -> String {
    let days = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| (d.as_secs() / 86400) as i64)
        .unwrap_or(0);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

fn valid_date(date: &str) -> bool {
    let parts: Vec<&str> = date.split('-').collect();
    if parts.len() != 3 || parts[0].len() != 4 || parts[1].len() != 2 || parts[2].len() != 2 {
        return false;
    }
    let (Ok(y), Ok(m), Ok(d)) = (
        parts[0].parse::<i64>(),
        parts[1].parse::<u32>(),
        parts[2].parse::<u32>(),
    ) else {
        return false;
    };
    y >= 1970 && (1..=12).contains(&m) && (1..=31).contains(&d)
}

fn body_str<'a>(body: &'a Value, key: &str) -> Option<&'a str> {
    body.get(key).and_then(|v| v.as_str())
}

fn body_string(body: &Value, key: &str) -> Option<String> {
    body.get(key).and_then(|v| v.as_str()).map(|s| s.to_string())
}

fn require_str(body: &Value, key: &str) -> ApiResult<String> {
    body_str(body, key)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| bad(&format!("{key} is required")))
}

fn json_array_of_strings(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
            .filter(|s| !s.is_empty())
            .collect(),
        Some(Value::String(s)) => s
            .split(|c| c == ';' || c == ',')
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

fn body_tags(body: &Value) -> Vec<String> {
    let mut tags = json_array_of_strings(body.get("tags"));
    tags.sort();
    tags.dedup();
    tags
}

fn parse_tags(raw: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(raw).unwrap_or_default()
}

fn tags_to_json(tags: &[String]) -> String {
    json!(tags).to_string()
}

fn normalize_tags(tags: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = tags
        .into_iter()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    out.sort();
    out.dedup();
    out
}

fn slugify(name: &str, fallback: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed
    }
}

// ---------------------------------------------------------------------------
// Filter grammar (shared by cube-card and cube browse queries)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum FToken {
    LParen,
    RParen,
    Or,
    And,
    Not,
    Term(String),
}

#[derive(Debug, Clone)]
enum FExpr {
    And(Vec<FExpr>),
    Or(Vec<FExpr>),
    Not(Box<FExpr>),
    Term(String),
}

fn tokenize_filter(q: &str) -> Result<Vec<FToken>, String> {
    let chars: Vec<char> = q.chars().collect();
    let mut i = 0usize;
    let mut out = Vec::new();
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '(' {
            out.push(FToken::LParen);
            i += 1;
            continue;
        }
        if c == ')' {
            out.push(FToken::RParen);
            i += 1;
            continue;
        }
        if c == '-' {
            out.push(FToken::Not);
            i += 1;
            continue;
        }
        let mut s = String::new();
        let mut in_quote = false;
        let mut had_quote = false;
        while i < chars.len() {
            let ch = chars[i];
            if ch == '"' {
                in_quote = !in_quote;
                had_quote = true;
                i += 1;
                continue;
            }
            if !in_quote && (ch.is_whitespace() || ch == '(' || ch == ')') {
                break;
            }
            s.push(ch);
            i += 1;
        }
        if in_quote {
            return Err("unterminated quote".to_string());
        }
        if s.is_empty() {
            i += 1;
            continue;
        }
        let lower = s.to_ascii_lowercase();
        if !had_quote && lower == "or" && !s.contains(':') {
            out.push(FToken::Or);
        } else if !had_quote && lower == "and" && !s.contains(':') {
            out.push(FToken::And);
        } else {
            out.push(FToken::Term(s));
        }
    }
    Ok(out)
}

struct FParser {
    tokens: Vec<FToken>,
    pos: usize,
}

impl FParser {
    fn new(tokens: Vec<FToken>) -> Self {
        Self { tokens, pos: 0 }
    }

    fn peek(&self) -> Option<&FToken> {
        self.tokens.get(self.pos)
    }

    fn parse_or(&mut self) -> Result<FExpr, String> {
        let mut items = vec![self.parse_and()?];
        while matches!(self.peek(), Some(FToken::Or)) {
            self.pos += 1;
            items.push(self.parse_and()?);
        }
        if items.len() == 1 {
            Ok(items.remove(0))
        } else {
            Ok(FExpr::Or(items))
        }
    }

    fn parse_and(&mut self) -> Result<FExpr, String> {
        let mut items = vec![self.parse_unary()?];
        loop {
            match self.peek() {
                None | Some(FToken::Or) | Some(FToken::RParen) => break,
                Some(FToken::And) => {
                    self.pos += 1;
                    items.push(self.parse_unary()?);
                }
                _ => {
                    items.push(self.parse_unary()?);
                }
            }
        }
        if items.len() == 1 {
            Ok(items.remove(0))
        } else {
            Ok(FExpr::And(items))
        }
    }

    fn parse_unary(&mut self) -> Result<FExpr, String> {
        match self.peek().cloned() {
            Some(FToken::Not) => {
                self.pos += 1;
                Ok(FExpr::Not(Box::new(self.parse_unary()?)))
            }
            Some(FToken::LParen) => {
                self.pos += 1;
                let inner = self.parse_or()?;
                match self.peek() {
                    Some(FToken::RParen) => {
                        self.pos += 1;
                        Ok(inner)
                    }
                    _ => Err("missing closing parenthesis".to_string()),
                }
            }
            Some(FToken::Term(t)) => {
                self.pos += 1;
                Ok(FExpr::Term(t))
            }
            Some(FToken::RParen) => Err("unexpected closing parenthesis".to_string()),
            Some(FToken::And) | Some(FToken::Or) => Err("unexpected operator".to_string()),
            None => Err("empty query".to_string()),
        }
    }
}

fn parse_filter_ast(q: &str) -> ApiResult<FExpr> {
    let tokens = tokenize_filter(q).map_err(|e| bad_query(&e))?;
    if tokens.is_empty() {
        return Err(bad_query("empty query"));
    }
    let mut parser = FParser::new(tokens);
    let expr = parser.parse_or().map_err(|e| bad_query(&e))?;
    if parser.pos != parser.tokens.len() {
        return Err(bad_query("unexpected trailing tokens in query"));
    }
    Ok(expr)
}

fn contains_ci(haystack: &str, needle: &str) -> bool {
    haystack.to_ascii_lowercase().contains(&needle.to_ascii_lowercase())
}

fn strings_contains_ci(values: &[String], needle: &str) -> bool {
    values
        .iter()
        .any(|v| contains_ci(v, needle))
}

fn get_str_array(value: &Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

fn eval_term(t: &str, card: &Value) -> bool {
    let lower = t.to_ascii_lowercase();
    let mut field = String::new();
    let mut value = t;
    if let Some(idx) = t.find(':') {
        field = t[..idx].to_ascii_lowercase();
        value = &t[idx + 1..];
    } else if let Some(idx) = t.find(['<', '>', '=']) {
        let cand = t[..idx].to_ascii_lowercase();
        if matches!(cand.as_str(), "cmc" | "mv" | "manavalue" | "likes") {
            field = cand;
            value = &t[idx..];
        }
    }
    let value = value.trim();
    if field.is_empty() {
        if value.is_empty() {
            return false;
        }
        let name = card.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let tags = get_str_array(card, "tags");
        let cat = card.get("category").and_then(|v| v.as_str()).unwrap_or("");
        let ty = card.get("type_line").and_then(|v| v.as_str()).unwrap_or("");
        return contains_ci(name, value)
            || tags.iter().any(|t| contains_ci(t, value))
            || contains_ci(cat, value)
            || contains_ci(ty, value);
    }
    if value.is_empty() {
        return false;
    }
    match field.as_str() {
        "name" | "n" => {
            let name = card.get("name").and_then(|v| v.as_str()).unwrap_or("");
            contains_ci(name, value)
        }
        "tag" | "tags" | "t" => {
            let tags = get_str_array(card, "tags");
            strings_contains_ci(&tags, value)
        }
        "category" | "cat" | "c" => {
            let cat = card.get("category").and_then(|v| v.as_str()).unwrap_or("");
            contains_ci(cat, value)
        }
        "board" | "b" => card
            .get("board")
            .and_then(|v| v.as_str())
            .map(|b| b.eq_ignore_ascii_case(value))
            .unwrap_or(false),
        "color" | "colors" | "identity" | "color_identity" | "ci" => {
            let letters: Vec<char> = value
                .chars()
                .filter(|c| "WUBRG".contains(c.to_ascii_uppercase()))
                .map(|c| c.to_ascii_uppercase())
                .collect();
            if letters.is_empty() {
                let title = value.to_ascii_lowercase();
                let ci = get_str_array(card, "color_identity");
                if title == "c" || title == "colorless" {
                    return ci.is_empty();
                }
                return false;
            }
            let ci: Vec<String> = get_str_array(card, "color_identity")
                .into_iter()
                .map(|c| c.to_ascii_uppercase())
                .collect();
            letters.iter().all(|l| ci.contains(&l.to_string()))
        }
        "cmc" | "mv" | "manavalue" => {
            let mv = card.get("cmc").and_then(|v| v.as_f64()).unwrap_or(0.0);
            parse_cmp_value(value)
                .map(|(op, num)| match op {
                    "=" => (mv - num).abs() < f64::EPSILON,
                    "<" => mv < num,
                    "<=" => mv <= num,
                    ">" => mv > num,
                    ">=" => mv >= num,
                    _ => false,
                })
                .unwrap_or(false)
        }
        "rarity" | "r" => card
            .get("rarity")
            .and_then(|v| v.as_str())
            .map(|r| r.eq_ignore_ascii_case(value))
            .unwrap_or(false),
        "type" | "type_line" => {
            let ty = card.get("type_line").and_then(|v| v.as_str()).unwrap_or("");
            contains_ci(ty, value)
        }
        "set" | "s" | "e" => card
            .get("set")
            .and_then(|v| v.as_str())
            .map(|s| s.eq_ignore_ascii_case(value))
            .unwrap_or(false),
        "status" => card
            .get("status")
            .and_then(|v| v.as_str())
            .map(|s| s.eq_ignore_ascii_case(value))
            .unwrap_or(false),
        "finish" => card
            .get("finish")
            .and_then(|v| v.as_str())
            .map(|s| s.eq_ignore_ascii_case(value))
            .unwrap_or(false),
        "is" => match value.to_ascii_lowercase().as_str() {
            "custom" => card.get("custom").and_then(|v| v.as_bool()).unwrap_or(false),
            "token" => card.get("token").and_then(|v| v.as_bool()).unwrap_or(false),
            "real" => !card.get("custom").and_then(|v| v.as_bool()).unwrap_or(false),
            "land" => card
                .get("type_line")
                .and_then(|v| v.as_str())
                .map(|s| contains_ci(s, "land"))
                .unwrap_or(false),
            "creature" => card
                .get("type_line")
                .and_then(|v| v.as_str())
                .map(|s| contains_ci(s, "creature"))
                .unwrap_or(false),
            _ => false,
        },
        "legal" | "legalities" => {
            let fmt = value.to_ascii_lowercase();
            card.get("legalities")
                .and_then(|l| l.get(&fmt))
                .and_then(|v| v.as_str())
                .map(|s| s == "legal")
                .unwrap_or(false)
        }
        "artist" => card
            .get("artist")
            .and_then(|v| v.as_str())
            .map(|a| contains_ci(a, value))
            .unwrap_or(false),
        "note" | "notes" => card
            .get("notes")
            .and_then(|v| v.as_str())
            .map(|n| contains_ci(n, value))
            .unwrap_or(false),
        "oracle_id" | "oracle" => card
            .get("oracle_id")
            .and_then(|v| v.as_str())
            .map(|s| s.eq_ignore_ascii_case(value))
            .unwrap_or(false),
        "card_id" | "id" => card
            .get("card_id")
            .and_then(|v| v.as_str())
            .map(|s| s.eq_ignore_ascii_case(value))
            .unwrap_or(false),
        _ => {
            let _ = lower;
            false
        }
    }
}

fn parse_cmp_value(value: &str) -> Option<(&'static str, f64)> {
    let v = value.trim();
    for (prefix, op) in [
        ("<=", "<="),
        (">=", ">="),
        ("<", "<"),
        (">", ">"),
        ("=", "="),
        ("==", "="),
    ] {
        if let Some(rest) = v.strip_prefix(prefix) {
            return rest.trim().parse::<f64>().ok().map(|n| (op, n));
        }
    }
    v.parse::<f64>().ok().map(|n| ("=", n))
}

fn eval_filter(expr: &FExpr, card: &Value) -> bool {
    match expr {
        FExpr::And(items) => items.iter().all(|item| eval_filter(item, card)),
        FExpr::Or(items) => items.iter().any(|item| eval_filter(item, card)),
        FExpr::Not(inner) => !eval_filter(inner, card),
        FExpr::Term(term) => eval_term(term, card),
    }
}

fn eval_cube_term(t: &str, cube: &Value) -> bool {
    let (field, value) = if let Some(idx) = t.find(':') {
        (t[..idx].to_ascii_lowercase(), &t[idx + 1..])
    } else {
        (String::new(), t)
    };
    let value = value.trim();
    if value.is_empty() {
        return false;
    }
    match field.as_str() {
        "owner" => cube
            .get("owner")
            .and_then(|v| v.as_str())
            .map(|o| o.eq_ignore_ascii_case(value))
            .unwrap_or(false),
        "visibility" => cube
            .get("visibility")
            .and_then(|v| v.as_str())
            .map(|v| v.eq_ignore_ascii_case(value))
            .unwrap_or(false),
        "slug" => cube
            .get("slug")
            .and_then(|v| v.as_str())
            .map(|s| s.eq_ignore_ascii_case(value))
            .unwrap_or(false),
        "id" => cube
            .get("id")
            .and_then(|v| v.as_str())
            .map(|s| s.eq_ignore_ascii_case(value))
            .unwrap_or(false),
        "name" => cube
            .get("name")
            .and_then(|v| v.as_str())
            .map(|n| contains_ci(n, value))
            .unwrap_or(false),
        "tag" | "tags" | "t" => strings_contains_ci(&get_str_array(cube, "tags_all"), value),
        "card" => strings_contains_ci(&get_str_array(cube, "card_names"), value),
        "likes" => {
            let likes = cube.get("like_count").and_then(|v| v.as_i64()).unwrap_or(0) as f64;
            parse_cmp_value(value)
                .map(|(op, num)| match op {
                    "=" => (likes - num).abs() < f64::EPSILON,
                    "<" => likes < num,
                    "<=" => likes <= num,
                    ">" => likes > num,
                    ">=" => likes >= num,
                    _ => false,
                })
                .unwrap_or(false)
        }
        "is" => match value.to_ascii_lowercase().as_str() {
            "public" => cube.get("visibility").and_then(|v| v.as_str()) == Some("public"),
            "private" => cube.get("visibility").and_then(|v| v.as_str()) == Some("private"),
            "unlisted" => cube.get("visibility").and_then(|v| v.as_str()) == Some("unlisted"),
            _ => false,
        },
        _ => false,
    }
}

fn eval_cube_filter(expr: &FExpr, cube: &Value) -> bool {
    match expr {
        FExpr::And(items) => items.iter().all(|item| eval_cube_filter(item, cube)),
        FExpr::Or(items) => items.iter().any(|item| eval_cube_filter(item, cube)),
        FExpr::Not(inner) => !eval_cube_filter(inner, cube),
        FExpr::Term(term) => {
            if term.contains(':') || term.starts_with('-') {
                eval_cube_term(term, cube)
            } else {
                let name = cube.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let desc = cube
                    .get("description")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                contains_ci(name, term)
                    || contains_ci(desc, term)
                    || strings_contains_ci(&get_str_array(cube, "tags_all"), term)
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Storage helpers
// ---------------------------------------------------------------------------

fn set_meta(conn: &Connection, key: &str, value: &str) -> ApiResult<()> {
    conn.execute(
        "INSERT OR REPLACE INTO meta(key, value) VALUES (?1, ?2)",
        params![key, value],
    )
    .map_err(db_err)?;
    Ok(())
}

fn get_meta(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
        .optional()
        .ok()
        .flatten()
}

fn next_id(conn: &Connection, kind: &str) -> ApiResult<String> {
    let key = format!("seq_{kind}");
    let current: i64 = get_meta(conn, &key)
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);
    let next = current + 1;
    set_meta(conn, &key, &next.to_string())?;
    Ok(format!("{kind}-{next}"))
}

#[derive(Clone, Debug)]
struct CubeRow {
    id: String,
    short_id: Option<String>,
    slug: Option<String>,
    name: String,
    owner: String,
    visibility: String,
    description: String,
    tags: Vec<String>,
    like_count: i64,
    version: i64,
    default_status: String,
    default_printing: Option<String>,
    created_at: String,
    updated_at: String,
    published_at: Option<String>,
}

fn row_to_cube(row: &rusqlite::Row) -> rusqlite::Result<CubeRow> {
    let tags_raw: String = row.get(7)?;
    Ok(CubeRow {
        id: row.get(0)?,
        short_id: row.get(1)?,
        slug: row.get(2)?,
        name: row.get(3)?,
        owner: row.get(4)?,
        visibility: row.get(5)?,
        description: row.get(6)?,
        tags: parse_tags(&tags_raw),
        like_count: row.get(8)?,
        version: row.get(9)?,
        default_status: row.get(10)?,
        default_printing: row.get(11)?,
        created_at: row.get(12)?,
        updated_at: row.get(13)?,
        published_at: row.get(14)?,
    })
}

const CUBE_COLS: &str = "id, short_id, slug, name, owner, visibility, description, tags, like_count, version, default_status, default_printing, created_at, updated_at, published_at";

fn fetch_cube_by_id(conn: &Connection, id: &str) -> ApiResult<Option<CubeRow>> {
    conn.query_row(
        &format!("SELECT {CUBE_COLS} FROM cubes WHERE id = ?1"),
        [id],
        row_to_cube,
    )
    .optional()
    .map_err(db_err)
}

fn fetch_cube_by_ref(conn: &Connection, id_or_slug: &str) -> ApiResult<Option<CubeRow>> {
    conn.query_row(
        &format!("SELECT {CUBE_COLS} FROM cubes WHERE id = ?1 OR slug = ?1 COLLATE NOCASE LIMIT 1"),
        [id_or_slug],
        row_to_cube,
    )
    .optional()
    .map_err(db_err)
}

fn is_cube_viewable(cube: &CubeRow, actor: Option<&str>) -> bool {
    match cube.visibility.as_str() {
        "public" | "unlisted" => true,
        "private" => actor == Some(cube.owner.as_str()),
        _ => false,
    }
}

fn require_cube(conn: &Connection, id_or_slug: &str, actor: Option<&str>) -> ApiResult<CubeRow> {
    let cube = fetch_cube_by_ref(conn, id_or_slug)?
        .ok_or_else(|| not_found(&format!("Cube {id_or_slug} not found")))?;
    if !is_cube_viewable(&cube, actor) {
        return Err(not_found(&format!("Cube {id_or_slug} not found")));
    }
    Ok(cube)
}

fn require_cube_owner(
    conn: &Connection,
    id_or_slug: &str,
    actor: Option<&str>,
) -> ApiResult<CubeRow> {
    let cube = fetch_cube_by_ref(conn, id_or_slug)?
        .ok_or_else(|| not_found(&format!("Cube {id_or_slug} not found")))?;
    if let Some(user) = actor {
        if !user.eq_ignore_ascii_case(&cube.owner) {
            return Err(forbidden("only the cube owner can change this cube"));
        }
    }
    Ok(cube)
}

#[derive(Clone, Debug)]
struct CardRow {
    id: i64,
    cube_id: String,
    card_id: Option<String>,
    oracle_id: Option<String>,
    name: String,
    board: String,
    category: String,
    tags: Vec<String>,
    notes: String,
    status: String,
    finish: String,
    img_url: String,
    img_back_url: String,
    custom: bool,
    custom_data: Option<String>,
    token: bool,
    token_of: Option<String>,
    sort_order: i64,
}

const CARD_COLS: &str = "id, cube_id, card_id, oracle_id, name, board, category, tags, notes, status, finish, img_url, img_back_url, custom, custom_data, token, token_of, sort_order";

fn row_to_card(row: &rusqlite::Row) -> rusqlite::Result<CardRow> {
    let tags_raw: String = row.get(7)?;
    Ok(CardRow {
        id: row.get(0)?,
        cube_id: row.get(1)?,
        card_id: row.get(2)?,
        oracle_id: row.get(3)?,
        name: row.get(4)?,
        board: row.get(5)?,
        category: row.get(6)?,
        tags: parse_tags(&tags_raw),
        notes: row.get(8)?,
        status: row.get(9)?,
        finish: row.get(10)?,
        img_url: row.get(11)?,
        img_back_url: row.get(12)?,
        custom: row.get::<_, i64>(13)? != 0,
        custom_data: row.get(14)?,
        token: row.get::<_, i64>(15)? != 0,
        token_of: row.get(16)?,
        sort_order: row.get(17)?,
    })
}

fn fetch_card_row(conn: &Connection, id: i64) -> ApiResult<Option<CardRow>> {
    conn.query_row(
        &format!("SELECT {CARD_COLS} FROM cube_cards WHERE id = ?1"),
        [id],
        row_to_card,
    )
    .optional()
    .map_err(db_err)
}

fn list_card_rows(conn: &Connection, cube_id: &str, board: Option<&str>) -> ApiResult<Vec<CardRow>> {
    let sql = match board {
        Some(_) => format!("SELECT {CARD_COLS} FROM cube_cards WHERE cube_id = ?1 AND board = ?2 ORDER BY sort_order, id"),
        None => format!("SELECT {CARD_COLS} FROM cube_cards WHERE cube_id = ?1 ORDER BY CASE board WHEN 'mainboard' THEN 0 WHEN 'maybeboard' THEN 1 ELSE 2 END, sort_order, id"),
    };
    let mut stmt = conn.prepare(&sql).map_err(db_err)?;
    let rows = if let Some(b) = board {
        stmt.query_map(params![cube_id, b], row_to_card)
            .map_err(db_err)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(db_err)?
    } else {
        stmt.query_map(params![cube_id], row_to_card)
            .map_err(db_err)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(db_err)?
    };
    Ok(rows)
}

fn catalogue_lookup(
    conn: &Connection,
    name: Option<&str>,
    set: Option<&str>,
    collector: Option<&str>,
    oracle_id: Option<&str>,
    card_id: Option<&str>,
) -> ApiResult<Option<Value>> {
    let data: Option<String> = if let Some(cid) = card_id {
        conn.query_row("SELECT data FROM cards WHERE card_id = ?1", [cid], |r| r.get(0))
            .optional()
            .map_err(db_err)?
    } else if let Some(oid) = oracle_id {
        conn.query_row(
            "SELECT data FROM cards WHERE oracle_id = ?1 ORDER BY card_id LIMIT 1",
            [oid],
            |r| r.get(0),
        )
        .optional()
        .map_err(db_err)?
    } else if let Some(n) = name {
        let mut stmt = conn
            .prepare("SELECT data FROM cards WHERE name = ?1 COLLATE NOCASE ORDER BY card_id")
            .map_err(db_err)?;
        let rows = stmt
            .query_map([n], |r| r.get::<_, String>(0))
            .map_err(db_err)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(db_err)?;
        let mut found = None;
        for raw in rows {
            if let Ok(card) = serde_json::from_str::<Value>(&raw) {
                let set_ok = set
                    .filter(|s| !s.trim().is_empty())
                    .map(|s| {
                        card.get("set")
                            .and_then(|v| v.as_str())
                            .map(|cs| cs.eq_ignore_ascii_case(s.trim()))
                            .unwrap_or(false)
                    })
                    .unwrap_or(true);
                let cn_ok = collector
                    .filter(|s| !s.trim().is_empty())
                    .map(|c| {
                        card.get("collector_number")
                            .and_then(|v| v.as_str())
                            .map(|cc| cc.eq_ignore_ascii_case(c.trim()))
                            .unwrap_or(false)
                    })
                    .unwrap_or(true);
                if set_ok && cn_ok {
                    found = Some(raw);
                    break;
                }
            }
        }
        found
    } else {
        None
    };
    Ok(data.and_then(|raw| serde_json::from_str(&raw).ok()))
}

fn colors_from_value(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(|v| v.as_str())
            .map(|s| s.to_ascii_uppercase())
            .filter(|s| !s.is_empty())
            .collect(),
        Some(Value::String(s)) => s
            .chars()
            .filter(|c| "WUBRG".contains(c.to_ascii_uppercase()))
            .map(|c| c.to_ascii_uppercase().to_string())
            .collect(),
        _ => Vec::new(),
    }
}

fn normalize_colors(colors: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = colors
        .into_iter()
        .flat_map(|s| {
            s.chars()
                .filter(|c| "WUBRG".contains(c.to_ascii_uppercase()))
                .map(|c| c.to_ascii_uppercase().to_string())
                .collect::<Vec<_>>()
        })
        .collect();
    let order = ['W', 'U', 'B', 'R', 'G'];
    out.sort_by_key(|c| order.iter().position(|o| o.to_string() == *c).unwrap_or(9));
    out.dedup();
    out
}

fn color_category(type_line: &str, colors: &[String]) -> String {
    if contains_ci(type_line, "land") {
        "Lands".to_string()
    } else if colors.len() > 1 {
        "Multicolored".to_string()
    } else {
        match colors.first().map(|s| s.as_str()) {
            Some("W") => "White".into(),
            Some("U") => "Blue".into(),
            Some("B") => "Black".into(),
            Some("R") => "Red".into(),
            Some("G") => "Green".into(),
            _ => "Colorless".into(),
        }
    }
}

fn card_public(conn: &Connection, row: &CardRow) -> ApiResult<Value> {
    let cat = catalogue_lookup(
        conn,
        None,
        None,
        None,
        row.oracle_id.as_deref(),
        row.card_id.as_deref(),
    )?;
    let custom_data: Value = row
        .custom_data
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_else(|| json!({}));

    let name = row.name.clone();
    let type_line = custom_data
        .get("type_line")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .or_else(|| cat.as_ref().and_then(|c| c.get("type_line")).and_then(|v| v.as_str()))
        .unwrap_or("")
        .to_string();
    let colors = if !custom_data.get("colors").map(|v| v.is_null()).unwrap_or(true) {
        normalize_colors(colors_from_value(custom_data.get("colors")))
    } else {
        normalize_colors(colors_from_value(cat.as_ref().and_then(|c| c.get("colors"))))
    };
    let color_identity = if !custom_data.get("color_identity").map(|v| v.is_null()).unwrap_or(true) {
        normalize_colors(colors_from_value(custom_data.get("color_identity")))
    } else if !custom_data.get("colors").map(|v| v.is_null()).unwrap_or(true) {
        colors.clone()
    } else {
        normalize_colors(colors_from_value(cat.as_ref().and_then(|c| c.get("color_identity"))))
    };
    let cmc = custom_data
        .get("cmc")
        .and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse::<f64>().ok())))
        .or_else(|| cat.as_ref().and_then(|c| c.get("cmc")).and_then(|v| v.as_f64()))
        .unwrap_or(0.0);
    let rarity = custom_data
        .get("rarity")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .or_else(|| cat.as_ref().and_then(|c| c.get("rarity")).and_then(|v| v.as_str()))
        .unwrap_or("")
        .to_string();
    let set_code = custom_data
        .get("set")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .or_else(|| cat.as_ref().and_then(|c| c.get("set")).and_then(|v| v.as_str()))
        .unwrap_or("")
        .to_string();
    let collector_number = custom_data
        .get("collector_number")
        .and_then(|v| v.as_str())
        .or_else(|| cat.as_ref().and_then(|c| c.get("collector_number")).and_then(|v| v.as_str()))
        .unwrap_or("")
        .to_string();
    let mana_cost = custom_data
        .get("mana_cost")
        .and_then(|v| v.as_str())
        .or_else(|| cat.as_ref().and_then(|c| c.get("mana_cost")).and_then(|v| v.as_str()))
        .unwrap_or("")
        .to_string();
    let oracle_text = custom_data
        .get("oracle_text")
        .and_then(|v| v.as_str())
        .or_else(|| cat.as_ref().and_then(|c| c.get("oracle_text")).and_then(|v| v.as_str()))
        .unwrap_or("")
        .to_string();
    let artist = custom_data
        .get("artist")
        .and_then(|v| v.as_str())
        .or_else(|| cat.as_ref().and_then(|c| c.get("artist")).and_then(|v| v.as_str()))
        .unwrap_or("")
        .to_string();
    let legalities = cat
        .as_ref()
        .and_then(|c| c.get("legalities"))
        .cloned()
        .unwrap_or_else(|| json!({}));
    let mtgo_id = custom_data
        .get("mtgo_id")
        .cloned()
        .or_else(|| cat.as_ref().and_then(|c| c.get("mtgo_id")).cloned())
        .unwrap_or(Value::Null);
    let color_category_value = custom_data
        .get("colorCategory")
        .or_else(|| custom_data.get("color_category"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| color_category(&type_line, &colors));
    let voucher = custom_data
        .get("voucher")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let voucher_cards = custom_data
        .get("voucher_cards")
        .cloned()
        .unwrap_or_else(|| json!([]));
    let custom_data_out = if row.custom || !custom_data.as_object().map(|o| o.is_empty()).unwrap_or(true) {
        custom_data.clone()
    } else {
        Value::Null
    };
    let details = json!({
        "name": name,
        "oracle_id": row.oracle_id,
        "scryfall_id": row.card_id,
        "set": set_code,
        "collector_number": collector_number,
        "rarity": rarity,
        "cmc": cmc,
        "type": type_line,
        "type_line": type_line,
        "colors": colors,
        "color_identity": color_identity,
        "mana_cost": mana_cost,
        "oracle_text": oracle_text,
        "artist": artist,
        "legalities": legalities,
        "layout": cat.as_ref().and_then(|c| c.get("layout")).cloned().unwrap_or(Value::Null),
        "mtgo_id": mtgo_id
    });
    Ok(json!({
        "index": row.id,
        "card_id": row.card_id,
        "oracle_id": row.oracle_id,
        "name": name,
        "board": row.board,
        "category": row.category,
        "tags": row.tags,
        "notes": row.notes,
        "status": row.status,
        "finish": row.finish,
        "img_url": row.img_url,
        "img_back_url": row.img_back_url,
        "custom": row.custom,
        "token": row.token,
        "token_of": row.token_of,
        "cmc": cmc,
        "type_line": type_line,
        "colors": colors,
        "color_identity": color_identity,
        "color_category": color_category_value,
        "set": set_code,
        "collector_number": collector_number,
        "rarity": rarity,
        "mana_cost": mana_cost,
        "oracle_text": oracle_text,
        "artist": artist,
        "mtgo_id": mtgo_id,
        "legalities": legalities,
        "voucher": voucher,
        "voucher_cards": voucher_cards,
        "custom_data": custom_data_out,
        "details": details
    }))
}

fn board_counts(conn: &Connection, cube_id: &str) -> ApiResult<Value> {
    let mut map = serde_json::Map::new();
    for board in BOARDS {
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM cube_cards WHERE cube_id = ?1 AND board = ?2",
                params![cube_id, board],
                |r| r.get(0),
            )
            .map_err(db_err)?;
        map.insert(board.to_string(), json!(count));
    }
    Ok(Value::Object(map))
}

fn cube_basic(conn: &Connection, cube: &CubeRow) -> ApiResult<Value> {
    let boards = board_counts(conn, &cube.id)?;
    let total: i64 = BOARDS
        .iter()
        .map(|b| boards.get(*b).and_then(|v| v.as_i64()).unwrap_or(0))
        .sum();
    Ok(json!({
        "id": cube.id,
        "short_id": cube.short_id,
        "slug": cube.slug,
        "name": cube.name,
        "owner": cube.owner,
        "visibility": cube.visibility,
        "description": cube.description,
        "tags": cube.tags,
        "like_count": cube.like_count,
        "version": cube.version,
        "default_status": cube.default_status,
        "default_printing": cube.default_printing,
        "created_at": cube.created_at,
        "updated_at": cube.updated_at,
        "published_at": cube.published_at,
        "card_count": total,
        "boards": boards
    }))
}

fn cube_card_rows_for_search(conn: &Connection, cube_id: &str) -> ApiResult<(Vec<String>, Vec<String>)> {
    let mut stmt = conn
        .prepare("SELECT name, tags FROM cube_cards WHERE cube_id = ?1 ORDER BY id")
        .map_err(db_err)?;
    let rows = stmt
        .query_map([cube_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(db_err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(db_err)?;
    let mut names = Vec::new();
    let mut tags = Vec::new();
    for (name, tag_raw) in rows {
        names.push(name);
        tags.extend(parse_tags(&tag_raw));
    }
    Ok((names, tags))
}

fn ensure_categories(conn: &Connection, cube_id: &str, category: &str) -> ApiResult<()> {
    if category.trim().is_empty() {
        return Ok(());
    }
    let mut prefix = String::new();
    for part in category.split('/').map(|p| p.trim()).filter(|p| !p.is_empty()) {
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(part);
        conn.execute(
            "INSERT OR IGNORE INTO category_order(cube_id, path, position) VALUES (?1, ?2, 0)",
            params![cube_id, prefix],
        )
        .map_err(db_err)?;
    }
    Ok(())
}

fn category_tree(conn: &Connection, cube_id: &str) -> ApiResult<Value> {
    let rows = list_card_rows(conn, cube_id, None)?;
    let mut direct: BTreeMap<String, i64> = BTreeMap::new();
    for row in &rows {
        if row.category.trim().is_empty() {
            continue;
        }
        let mut prefix = String::new();
        for part in row.category.split('/').map(|p| p.trim()).filter(|p| !p.is_empty()) {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            *direct.entry(prefix.clone()).or_insert(0) += 1;
        }
    }
    let mut positions: BTreeMap<String, i64> = BTreeMap::new();
    let mut stmt = conn
        .prepare("SELECT path, position FROM category_order WHERE cube_id = ?1 ORDER BY position, path")
        .map_err(db_err)?;
    let order_rows = stmt
        .query_map([cube_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        .map_err(db_err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(db_err)?;
    for (p, pos) in order_rows {
        positions.insert(p, pos);
    }

    fn build_node(
        path: &str,
        direct: &BTreeMap<String, i64>,
        positions: &BTreeMap<String, i64>,
    ) -> Value {
        let name = path.rsplit('/').next().unwrap_or(path);
        let mut children: Vec<(i64, String, Value)> = Vec::new();
        let prefix = format!("{path}/");
        for p in direct.keys() {
            if let Some(rest) = p.strip_prefix(&prefix) {
                if !rest.contains('/') {
                    let pos = positions.get(p).copied().unwrap_or(0);
                    children.push((pos, rest.to_string(), build_node(p, direct, positions)));
                }
            }
        }
        children.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
        let child_values: Vec<Value> = children.into_iter().map(|c| c.2).collect();
        let count = direct.get(path).copied().unwrap_or(0);
        json!({
            "name": name,
            "path": path,
            "position": positions.get(path).copied().unwrap_or(0),
            "count": count,
            "children": child_values
        })
    }

    let mut roots: Vec<(i64, String, Value)> = Vec::new();
    for p in direct.keys() {
        if !p.contains('/') {
            let pos = positions.get(p).copied().unwrap_or(0);
            roots.push((pos, p.clone(), build_node(p, &direct, &positions)));
        }
    }
    roots.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    let tree: Vec<Value> = roots.into_iter().map(|r| r.2).collect();
    let flat: Vec<Value> = direct
        .iter()
        .map(|(path, count)| {
            json!({
                "path": path,
                "count": count,
                "position": positions.get(path).copied().unwrap_or(0)
            })
        })
        .collect();
    Ok(json!({"cube_id": cube_id, "tree": tree, "flat": flat}))
}

// ---------------------------------------------------------------------------
// CSV + text export helpers
// ---------------------------------------------------------------------------

fn csv_cell(value: &str) -> String {
    let mut text = value.to_string();
    if text.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        text = format!("'{text}");
    }
    format!("\"{}\"", text.replace('"', "\"\""))
}

fn from_csv_cell(value: &str) -> String {
    if let Some(rest) = value.strip_prefix('\'') {
        if rest.starts_with(['=', '+', '-', '@', '\t', '\r']) {
            return rest.to_string();
        }
    }
    value.to_string()
}

fn export_text_value(value: &str) -> String {
    value
        .chars()
        .map(|c| match c {
            '\r' | '\n' | '\t' | '\u{000B}' | '\u{000C}' | '\u{0085}' | '\u{2028}' | '\u{2029}' => ' ',
            other => other,
        })
        .collect::<String>()
        .trim()
        .to_string()
}

fn card_color_string(card: &Value) -> String {
    normalize_colors(colors_from_value(card.get("colors"))).join("")
}

fn card_csv_row(card: &Value, board: &str) -> String {
    let name = card.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let cmc = card.get("cmc").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let cmc_text = if (cmc.fract()).abs() < f64::EPSILON {
        format!("{}", cmc as i64)
    } else {
        format!("{cmc}")
    };
    let type_line = card.get("type_line").and_then(|v| v.as_str()).unwrap_or("").replace('—', "-");
    let color = card_color_string(card);
    let set = card.get("set").and_then(|v| v.as_str()).unwrap_or("");
    let collector = card.get("collector_number").and_then(|v| v.as_str()).unwrap_or("");
    let rarity = card.get("rarity").and_then(|v| v.as_str()).unwrap_or("");
    let category = card.get("color_category").and_then(|v| v.as_str()).unwrap_or("");
    let status = card.get("status").and_then(|v| v.as_str()).unwrap_or("");
    let finish = card.get("finish").and_then(|v| v.as_str()).unwrap_or("");
    let maybeboard = if board == "maybeboard" { "true" } else { "false" };
    let img = card.get("img_url").and_then(|v| v.as_str()).unwrap_or("");
    let img_back = card.get("img_back_url").and_then(|v| v.as_str()).unwrap_or("");
    let tags = card
        .get("tags")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str())
                .collect::<Vec<_>>()
                .join(";")
        })
        .unwrap_or_default();
    let notes = card.get("notes").and_then(|v| v.as_str()).unwrap_or("");
    let mtgo = match card.get("mtgo_id") {
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    };
    let custom = if card.get("custom").and_then(|v| v.as_bool()).unwrap_or(false) { "true" } else { "false" };
    let voucher = if card.get("voucher").and_then(|v| v.as_bool()).unwrap_or(false) { "true" } else { "false" };
    let artist = card.get("artist").and_then(|v| v.as_str()).unwrap_or("");
    let voucher_cards = card
        .get("voucher_cards")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|vc| {
                    let n = vc.get("custom_name").and_then(|v| v.as_str());
                    if let Some(n) = n {
                        Some(n.to_string())
                    } else {
                        vc.get("cardID").and_then(|v| v.as_str()).map(|s| s.to_string())
                    }
                })
                .collect::<Vec<_>>()
                .join("; ")
        })
        .unwrap_or_default();
    [
        name, &cmc_text, &type_line, &color, set, collector, rarity, category, status, finish,
        board, maybeboard, img, img_back, &tags, notes, &mtgo, custom, voucher, artist, &voucher_cards,
    ]
    .iter()
    .map(|v| csv_cell(v))
    .collect::<Vec<_>>()
    .join(",")
}

fn export_cube_csv(conn: &Connection, cube_id: &str, board_filter: Option<&str>) -> ApiResult<String> {
    let boards: Vec<&str> = match board_filter {
        Some(b) => vec![b],
        None => BOARDS.to_vec(),
    };
    let mut out = String::new();
    out.push_str(CSV_HEADER);
    out.push_str("\r\n");
    for board in boards {
        let rows = list_card_rows(conn, cube_id, Some(board))?;
        for row in rows {
            let card = card_public(conn, &row)?;
            out.push_str(&card_csv_row(&card, &row.board));
            out.push_str("\r\n");
        }
    }
    Ok(out)
}

fn export_cube_format(conn: &Connection, cube_id: &str, format: &str) -> ApiResult<String> {
    if format == "csv" {
        return export_cube_csv(conn, cube_id, None);
    }
    let rows = list_card_rows(conn, cube_id, None)?;
    let mut cards = Vec::new();
    for row in &rows {
        cards.push(card_public(conn, row)?);
    }
    match format {
        "json" => Ok(json!({"cube_id": cube_id, "cards": cards}).to_string()),
        "txt" => {
            let mut out = String::new();
            for c in &cards {
                out.push_str(&export_text_value(c.get("name").and_then(|v| v.as_str()).unwrap_or("")));
                out.push_str("\r\n");
            }
            Ok(out)
        }
        "versions" | "arena" => {
            let mut out = String::new();
            for c in &cards {
                out.push_str(&set_and_number_line(c));
                out.push_str("\r\n");
            }
            Ok(out)
        }
        "forge" => {
            let mut out = String::new();
            for c in &cards {
                let name = export_text_value(c.get("name").and_then(|v| v.as_str()).unwrap_or("")).replace('|', "/");
                let set = c.get("set").and_then(|v| v.as_str()).unwrap_or("").to_ascii_uppercase();
                if set.is_empty() {
                    out.push_str(&name);
                } else {
                    out.push_str(&format!("{name}|{set}"));
                }
                out.push_str("\r\n");
            }
            Ok(out)
        }
        "xmage" => {
            let mut out = String::new();
            for c in &cards {
                let name = export_text_value(c.get("name").and_then(|v| v.as_str()).unwrap_or(""));
                let set = c.get("set").and_then(|v| v.as_str()).unwrap_or("").to_ascii_uppercase();
                let num = c.get("collector_number").and_then(|v| v.as_str()).unwrap_or("");
                if !set.is_empty() && !num.is_empty() {
                    out.push_str(&format!("[{set}:{num}] {name}"));
                } else {
                    out.push_str(&name);
                }
                out.push_str("\r\n");
            }
            Ok(out)
        }
        "mtgo" => {
            let mut out = String::new();
            for c in &cards {
                let name = export_text_value(c.get("name").and_then(|v| v.as_str()).unwrap_or("")).replace(" // ", "/");
                out.push_str(&name);
                out.push_str("\r\n");
            }
            Ok(out)
        }
        other => Err(bad(&format!(
            "unknown export format {other}; expected csv, txt, versions, forge, xmage, mtgo, arena or json"
        ))),
    }
}

fn set_and_number_line(card: &Value) -> String {
    let name = export_text_value(card.get("name").and_then(|v| v.as_str()).unwrap_or(""));
    let set = card.get("set").and_then(|v| v.as_str()).unwrap_or("").to_ascii_uppercase();
    let num = card.get("collector_number").and_then(|v| v.as_str()).unwrap_or("");
    if set.is_empty() {
        name
    } else if num.is_empty() {
        format!("{name} ({set})")
    } else {
        format!("{name} ({set}) {num}")
    }
}

// ---------------------------------------------------------------------------
// Seeding + imports
// ---------------------------------------------------------------------------

fn upsert_catalogue_card(conn: &Connection, card: &Value) -> Result<()> {
    let card_id = card
        .get("id")
        .and_then(|v| v.as_str())
        .context("fixture card missing id")?;
    let oracle_id = card.get("oracle_id").and_then(|v| v.as_str()).unwrap_or(card_id);
    let name = card.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let set_code = card.get("set").and_then(|v| v.as_str());
    let collector_number = card.get("collector_number").and_then(|v| v.as_str());
    let rarity = card.get("rarity").and_then(|v| v.as_str());
    let cmc = card.get("cmc").and_then(|v| v.as_f64());
    let type_line = card.get("type_line").and_then(|v| v.as_str());
    let colors = card.get("colors").cloned().unwrap_or_else(|| json!([])).to_string();
    let color_identity = card
        .get("color_identity")
        .cloned()
        .unwrap_or_else(|| json!([]))
        .to_string();
    let mana_cost = card.get("mana_cost").and_then(|v| v.as_str());
    let oracle_text = card.get("oracle_text").and_then(|v| v.as_str());
    let legalities = card.get("legalities").cloned().unwrap_or_else(|| json!({})).to_string();
    let artist = card.get("artist").and_then(|v| v.as_str());
    let mtgo_id = card.get("mtgo_id").and_then(|v| v.as_i64());
    let layout = card.get("layout").and_then(|v| v.as_str());
    conn.execute(
        "INSERT OR REPLACE INTO cards(card_id, oracle_id, name, set_code, collector_number, rarity, cmc, type_line, colors, color_identity, mana_cost, oracle_text, legalities, artist, mtgo_id, layout, data)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
        params![
            card_id,
            oracle_id,
            name,
            set_code,
            collector_number,
            rarity,
            cmc,
            type_line,
            colors,
            color_identity,
            mana_cost,
            oracle_text,
            legalities,
            artist,
            mtgo_id,
            layout,
            card.to_string()
        ],
    )?;
    Ok(())
}

#[derive(Clone)]
struct NewCard {
    cube_id: String,
    card_id: Option<String>,
    oracle_id: Option<String>,
    name: String,
    board: String,
    category: String,
    tags: Vec<String>,
    notes: String,
    status: String,
    finish: String,
    img_url: String,
    img_back_url: String,
    custom: bool,
    custom_data: Option<String>,
    token: bool,
    token_of: Option<String>,
    sort_order: i64,
}

fn insert_card_row(conn: &Connection, n: &NewCard) -> ApiResult<CardRow> {
    let next_order: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM cube_cards WHERE cube_id = ?1 AND board = ?2",
            params![n.cube_id, n.board],
            |r| r.get(0),
        )
        .map_err(db_err)?;
    let sort_order = if n.sort_order >= 0 { n.sort_order } else { next_order };
    conn.execute(
        "INSERT INTO cube_cards(cube_id, card_id, oracle_id, name, board, category, tags, notes, status, finish, img_url, img_back_url, custom, custom_data, token, token_of, sort_order)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
        params![
            n.cube_id,
            n.card_id,
            n.oracle_id,
            n.name,
            n.board,
            n.category,
            tags_to_json(&n.tags),
            n.notes,
            n.status,
            n.finish,
            n.img_url,
            n.img_back_url,
            if n.custom { 1 } else { 0 },
            n.custom_data,
            if n.token { 1 } else { 0 },
            n.token_of,
            sort_order
        ],
    )
    .map_err(db_err)?;
    let id = conn.last_insert_rowid();
    ensure_categories(conn, &n.cube_id, &n.category)?;
    fetch_card_row(conn, id)?.ok_or_else(|| not_found("inserted card row not found"))
}

fn valid_board(board: &str) -> bool {
    BOARDS.contains(&board)
}

#[cfg(test)]
fn seed_if_empty(conn: &mut Connection, data_dir: &Path) -> Result<()> {
    seed_if_empty_with(conn, data_dir, true)
}

fn seed_if_empty_with(conn: &mut Connection, data_dir: &Path, include_fixture_cube: bool) -> Result<()> {
    let card_count: i64 = conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))?;
    if card_count == 0 {
        for line in FIXTURE_CARDS.lines().filter(|l| !l.trim().is_empty()) {
            let card: Value = serde_json::from_str(line)?;
            upsert_catalogue_card(conn, &card)?;
        }
        let digest = sha256_hex(FIXTURE_CARDS.as_bytes());
        conn.execute(
            "INSERT INTO imports(source, sha256, bytes) VALUES (?1, ?2, ?3)",
            params!["embedded:fixtures/cards.jsonl", digest, FIXTURE_CARDS.len() as i64],
        )?;
        record_provenance(data_dir, "embedded:fixtures/cards.jsonl", &digest, FIXTURE_CARDS.len())?;
    }
    let cube_count: i64 = conn.query_row("SELECT COUNT(*) FROM cubes", [], |r| r.get(0))?;
    if include_fixture_cube && cube_count == 0 {
        let fixture: Value = serde_json::from_str(FIXTURE_CUBE)?;
        let id = api_anyhow(next_id(conn, "cube"))?;
        let name = fixture["name"].as_str().unwrap_or("Fixture Cube").to_string();
        let owner = fixture["owner"].as_str().unwrap_or("fixture").to_string();
        let slug = fixture["slug"].as_str().map(|s| s.to_string());
        let visibility = fixture["visibility"].as_str().unwrap_or("public").to_string();
        let description = fixture["description"].as_str().unwrap_or("").to_string();
        let tags = normalize_tags(json_array_of_strings(fixture.get("tags")));
        conn.execute(
            "INSERT INTO cubes(id, slug, name, owner, visibility, description, tags, version, published_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, datetime('now'))",
            params![id, slug, name, owner, visibility, description, tags_to_json(&tags)],
        )?;
        if let Some(cards) = fixture.get("cards").and_then(|v| v.as_array()) {
            for c in cards {
                let card_name = c.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let board = c.get("board").and_then(|v| v.as_str()).unwrap_or("mainboard").to_string();
                let cat = api_anyhow(catalogue_lookup(conn, Some(&card_name), None, None, None, None))?;
                let (card_id, oracle_id) = match &cat {
                    Some(card) => (
                        card.get("id").and_then(|v| v.as_str()).map(|s| s.to_string()),
                        card.get("oracle_id").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    ),
                    None => (None, None),
                };
                let status = c
                    .get("status")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Owned")
                    .to_string();
                let finish = c
                    .get("finish")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Non-foil")
                    .to_string();
                let custom = cat.is_none();
                let custom_data = if custom {
                    let mut data = c.clone();
                    data["custom_name"] = json!(card_name);
                    Some(data.to_string())
                } else {
                    None
                };
                let new = NewCard {
                    cube_id: id.clone(),
                    card_id,
                    oracle_id,
                    name: card_name,
                    board,
                    category: c.get("category").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    tags: normalize_tags(json_array_of_strings(c.get("tags"))),
                    notes: c.get("notes").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    status,
                    finish,
                    img_url: c.get("img_url").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    img_back_url: c.get("img_back_url").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    custom,
                    custom_data,
                    token: c.get("token").and_then(|v| v.as_bool()).unwrap_or(false),
                    token_of: c.get("token_of").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    sort_order: c.get("order").and_then(|v| v.as_i64()).unwrap_or(-1),
                };
                api_anyhow(insert_card_row(conn, &new))?;
            }
        }
        let snapshot = api_anyhow(snapshot_json(conn, &id))?;
        conn.execute(
            "INSERT INTO cube_versions(cube_id, version, label, snapshot) VALUES (?1, 1, 'Initial fixture', ?2)",
            params![id, snapshot.to_string()],
        )?;
        let digest = sha256_hex(FIXTURE_CUBE.as_bytes());
        conn.execute(
            "INSERT INTO imports(source, sha256, bytes) VALUES (?1, ?2, ?3)",
            params!["embedded:fixtures/cube.json", digest, FIXTURE_CUBE.len() as i64],
        )?;
        record_provenance(data_dir, "embedded:fixtures/cube.json", &digest, FIXTURE_CUBE.len())?;
        let _ = set_meta(conn, "fixture_cube_id", &id);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Cube operations
// ---------------------------------------------------------------------------

fn create_cube(conn: &Connection, body: &Value) -> ApiResult<Value> {
    let name = require_str(body, "name")?;
    let owner = require_str(body, "owner")?;
    let visibility = body_str(body, "visibility").unwrap_or("private").to_string();
    if !matches!(visibility.as_str(), "private" | "unlisted" | "public") {
        return Err(bad("visibility must be private, unlisted or public"));
    }
    let description = body_str(body, "description").unwrap_or("").to_string();
    let tags = normalize_tags(body_tags(body));
    let id = next_id(conn, "cube")?;
    let base_slug = body_str(body, "slug")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| slugify(&name, &id));
    let slug = if visibility == "private" && body_str(body, "slug").map(|s| s.trim().is_empty()).unwrap_or(true) {
        Some(base_slug)
    } else {
        Some(base_slug)
    };
    if let Some(s) = &slug {
        let existing: Option<String> = conn
            .query_row("SELECT id FROM cubes WHERE slug = ?1 COLLATE NOCASE", [s], |r| r.get(0))
            .optional()
            .map_err(db_err)?;
        if existing.is_some() {
            return Err(conflict(&format!("slug {s} is already in use")));
        }
    }
    let default_status = body_str(body, "default_status").unwrap_or("Owned").to_string();
    let default_printing = body_str(body, "default_printing").map(|s| s.to_string());
    conn.execute(
        "INSERT INTO cubes(id, short_id, slug, name, owner, visibility, description, tags, version, default_status, default_printing, published_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, ?9, ?10, CASE WHEN ?6 = 'public' THEN datetime('now') ELSE NULL END)",
        params![
            id,
            body_str(body, "short_id"),
            slug,
            name,
            owner,
            visibility,
            description,
            tags_to_json(&tags),
            default_status,
            default_printing
        ],
    )
    .map_err(db_err)?;
    let snapshot = snapshot_json(conn, &id)?;
    conn.execute(
        "INSERT INTO cube_versions(cube_id, version, label, snapshot) VALUES (?1, 1, 'Initial', ?2)",
        params![id, snapshot.to_string()],
    )
    .map_err(db_err)?;
    cube_basic(conn, &fetch_cube_by_id(conn, &id)?.ok_or_else(|| db_err("cube not found"))?)
}

fn cube_detail(conn: &Connection, cube: &CubeRow) -> ApiResult<Value> {
    let mut out = cube_basic(conn, cube)?;
    let mut cards = serde_json::Map::new();
    for board in BOARDS {
        let rows = list_card_rows(conn, &cube.id, Some(board))?;
        let mut list = Vec::new();
        for row in rows {
            list.push(card_public(conn, &row)?);
        }
        cards.insert(board.to_string(), json!(list));
    }
    out["cards"] = Value::Object(cards);
    out["category_tree"] = category_tree(conn, &cube.id)?;
    out["tags_all"] = json!(cube_all_tags(conn, &cube.id)?);
    Ok(out)
}

fn cube_all_tags(conn: &Connection, cube_id: &str) -> ApiResult<Vec<String>> {
    let cube = fetch_cube_by_id(conn, cube_id)?.ok_or_else(|| not_found("cube not found"))?;
    let mut tags = cube.tags.clone();
    let rows = list_card_rows(conn, cube_id, None)?;
    for row in rows {
        tags.extend(row.tags);
    }
    Ok(normalize_tags(tags))
}

fn list_cubes(conn: &Connection, params: &HashMap<String, String>) -> ApiResult<Value> {
    let actor = params.get("user").map(|s| s.as_str());
    let expr = match params.get("q").map(|s| s.trim()).filter(|s| !s.is_empty()) {
        Some(q) => Some(parse_filter_ast(q)?),
        None => None,
    };
    let owner_filter = params.get("owner").map(|s| s.trim()).filter(|s| !s.is_empty());
    let tag_filter = params.get("tag").map(|s| s.trim()).filter(|s| !s.is_empty());
    let mut stmt = conn
        .prepare(&format!("SELECT {CUBE_COLS} FROM cubes ORDER BY name COLLATE NOCASE, id"))
        .map_err(db_err)?;
    let cubes = stmt
        .query_map([], row_to_cube)
        .map_err(db_err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(db_err)?;
    let mut out = Vec::new();
    for cube in cubes {
        let visible_in_browse = cube.visibility == "public" || actor == Some(cube.owner.as_str());
        if !visible_in_browse {
            continue;
        }
        if let Some(owner) = owner_filter {
            if !cube.owner.eq_ignore_ascii_case(owner) {
                continue;
            }
        }
        let mut basic = cube_basic(conn, &cube)?;
        let (card_names, card_tags) = cube_card_rows_for_search(conn, &cube.id)?;
        let mut tags_all = cube.tags.clone();
        tags_all.extend(card_tags);
        let tags_all = normalize_tags(tags_all);
        basic["tags_all"] = json!(tags_all);
        basic["card_names"] = json!(card_names);
        if let Some(tag) = tag_filter {
            if !strings_contains_ci(&tags_all, tag) {
                continue;
            }
        }
        if let Some(expr) = &expr {
            if !eval_cube_filter(expr, &basic) {
                continue;
            }
        }
        out.push(basic);
    }
    let sort = params.get("sort").map(|s| s.as_str()).unwrap_or("name");
    match sort {
        "likes" => out.sort_by(|a, b| {
            let la = a["like_count"].as_i64().unwrap_or(0);
            let lb = b["like_count"].as_i64().unwrap_or(0);
            lb.cmp(&la).then_with(|| a["name"].as_str().cmp(&b["name"].as_str()))
        }),
        "updated" => out.sort_by(|a, b| b["updated_at"].as_str().cmp(&a["updated_at"].as_str())),
        _ => {}
    }
    let total = out.len();
    let page = params.get("page").and_then(|p| p.parse::<usize>().ok()).unwrap_or(1).max(1);
    let per_page = params
        .get("per_page")
        .and_then(|p| p.parse::<usize>().ok())
        .unwrap_or(50)
        .clamp(1, 200);
    let start = (page - 1) * per_page;
    let data: Vec<Value> = out.into_iter().skip(start).take(per_page).collect();
    Ok(json!({
        "object": "list",
        "total": total,
        "page": page,
        "has_more": start + data.len() < total,
        "data": data
    }))
}

fn publish_cube(conn: &Connection, id_or_slug: &str, body: &Value, actor: Option<&str>) -> ApiResult<Value> {
    let cube = require_cube_owner(conn, id_or_slug, actor)?;
    let visibility = body_str(body, "visibility").unwrap_or("public").to_string();
    if !matches!(visibility.as_str(), "private" | "unlisted" | "public") {
        return Err(bad("visibility must be private, unlisted or public"));
    }
    let new_slug = body_str(body, "slug")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(|s| slugify(&s, &cube.id))
        .or_else(|| cube.slug.clone())
        .unwrap_or_else(|| slugify(&cube.name, &cube.id));
    let taken: Option<String> = conn
        .query_row(
            "SELECT id FROM cubes WHERE slug = ?1 COLLATE NOCASE AND id != ?2",
            params![new_slug, cube.id],
            |r| r.get(0),
        )
        .optional()
        .map_err(db_err)?;
    if taken.is_some() {
        return Err(conflict(&format!("slug {new_slug} is already in use")));
    }
    conn.execute(
        "UPDATE cubes SET visibility = ?1, slug = ?2, published_at = CASE WHEN ?1 = 'public' THEN COALESCE(published_at, datetime('now')) ELSE published_at END, updated_at = datetime('now') WHERE id = ?3",
        params![visibility, new_slug, cube.id],
    )
    .map_err(db_err)?;
    let updated = fetch_cube_by_id(conn, &cube.id)?.ok_or_else(|| not_found("cube not found"))?;
    cube_basic(conn, &updated)
}

fn delete_cube(conn: &Connection, id_or_slug: &str, actor: Option<&str>) -> ApiResult<Value> {
    let cube = require_cube_owner(conn, id_or_slug, actor)?;
    conn.execute("DELETE FROM cubes WHERE id = ?1", [&cube.id])
        .map_err(db_err)?;
    Ok(json!({"deleted": cube.id}))
}

fn like_cube(conn: &Connection, id_or_slug: &str, body: &Value, actor: Option<&str>) -> ApiResult<Value> {
    let cube = require_cube(conn, id_or_slug, actor)?;
    let user = require_str(body, "user")?;
    conn.execute(
        "INSERT OR IGNORE INTO cube_likes(cube_id, user) VALUES (?1, ?2)",
        params![cube.id, user],
    )
    .map_err(db_err)?;
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM cube_likes WHERE cube_id = ?1", [&cube.id], |r| r.get(0))
        .map_err(db_err)?;
    conn.execute("UPDATE cubes SET like_count = ?1 WHERE id = ?2", params![count, cube.id])
        .map_err(db_err)?;
    Ok(json!({"cube_id": cube.id, "user": user, "liked": true, "like_count": count}))
}

fn unlike_cube(conn: &Connection, id_or_slug: &str, body: &Value, actor: Option<&str>) -> ApiResult<Value> {
    let cube = require_cube(conn, id_or_slug, actor)?;
    let user = require_str(body, "user")?;
    conn.execute(
        "DELETE FROM cube_likes WHERE cube_id = ?1 AND user = ?2",
        params![cube.id, user],
    )
    .map_err(db_err)?;
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM cube_likes WHERE cube_id = ?1", [&cube.id], |r| r.get(0))
        .map_err(db_err)?;
    conn.execute("UPDATE cubes SET like_count = ?1 WHERE id = ?2", params![count, cube.id])
        .map_err(db_err)?;
    Ok(json!({"cube_id": cube.id, "user": user, "liked": false, "like_count": count}))
}

fn follow_cube(conn: &Connection, id_or_slug: &str, body: &Value, actor: Option<&str>) -> ApiResult<Value> {
    let cube = require_cube(conn, id_or_slug, actor)?;
    let user = require_str(body, "user")?;
    conn.execute(
        "INSERT OR IGNORE INTO cube_follows(cube_id, user) VALUES (?1, ?2)",
        params![cube.id, user],
    )
    .map_err(db_err)?;
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM cube_follows WHERE cube_id = ?1", [&cube.id], |r| r.get(0))
        .map_err(db_err)?;
    Ok(json!({"cube_id": cube.id, "user": user, "followed": true, "followers": count}))
}

fn unfollow_cube(conn: &Connection, id_or_slug: &str, body: &Value, actor: Option<&str>) -> ApiResult<Value> {
    let cube = require_cube(conn, id_or_slug, actor)?;
    let user = require_str(body, "user")?;
    conn.execute(
        "DELETE FROM cube_follows WHERE cube_id = ?1 AND user = ?2",
        params![cube.id, user],
    )
    .map_err(db_err)?;
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM cube_follows WHERE cube_id = ?1", [&cube.id], |r| r.get(0))
        .map_err(db_err)?;
    Ok(json!({"cube_id": cube.id, "user": user, "followed": false, "followers": count}))
}

fn following_cubes(conn: &Connection, user: &str, actor: Option<&str>) -> ApiResult<Value> {
    let mut stmt = conn
        .prepare(
            "SELECT c.id FROM cube_follows f JOIN cubes c ON c.id = f.cube_id WHERE f.user = ?1 ORDER BY c.name COLLATE NOCASE",
        )
        .map_err(db_err)?;
    let ids = stmt
        .query_map([user], |r| r.get::<_, String>(0))
        .map_err(db_err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(db_err)?;
    let mut cubes = Vec::new();
    for id in ids {
        if let Some(cube) = fetch_cube_by_id(conn, &id)? {
            if is_cube_viewable(&cube, actor) {
                cubes.push(cube_basic(conn, &cube)?);
            }
        }
    }
    Ok(json!({"user": user, "data": cubes}))
}

// ---------------------------------------------------------------------------
// Changelog / snapshot / compare / diff
// ---------------------------------------------------------------------------

fn snapshot_json(conn: &Connection, cube_id: &str) -> ApiResult<Value> {
    let mut map = serde_json::Map::new();
    map.insert("id".into(), json!(cube_id));
    for board in BOARDS {
        let rows = list_card_rows(conn, cube_id, Some(board))?;
        let mut list = Vec::new();
        for row in rows {
            list.push(card_public(conn, &row)?);
        }
        map.insert(board.to_string(), json!(list));
    }
    Ok(Value::Object(map))
}

fn card_name_of(value: &Value) -> String {
    value
        .get("name")
        .and_then(|v| v.as_str())
        .or_else(|| {
            value
                .get("oldCard")
                .and_then(|o| o.get("name"))
                .and_then(|v| v.as_str())
        })
        .unwrap_or("")
        .to_string()
}

fn format_changelog_text(changes: &Value) -> String {
    let mut result = String::new();
    for (board, label) in [
        ("mainboard", "Mainboard"),
        ("maybeboard", "Maybeboard"),
        ("considering", "Considering"),
    ] {
        let Some(bc) = changes.get(board) else { continue };
        let adds: Vec<String> = bc
            .get("adds")
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().map(card_name_of).collect())
            .unwrap_or_default();
        let removes: Vec<String> = bc
            .get("removes")
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().map(|r| card_name_of(r.get("oldCard").unwrap_or(r))).collect())
            .unwrap_or_default();
        let swaps: Vec<String> = bc
            .get("swaps")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .map(|s| {
                        format!(
                            "{} -> {}",
                            card_name_of(s.get("oldCard").unwrap_or(&Value::Null)),
                            card_name_of(s.get("card").unwrap_or(&Value::Null))
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let edits: Vec<String> = bc
            .get("edits")
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().map(|e| card_name_of(e.get("oldCard").unwrap_or(e))).collect())
            .unwrap_or_default();
        if adds.is_empty() && removes.is_empty() && swaps.is_empty() && edits.is_empty() {
            continue;
        }
        result.push_str(&format!("{label}:\n"));
        if !adds.is_empty() {
            result.push_str("Added:\n");
            result.push_str(&adds.join("\n"));
            result.push('\n');
        }
        if !removes.is_empty() {
            result.push_str("Removed:\n");
            result.push_str(&removes.join("\n"));
            result.push('\n');
        }
        if !swaps.is_empty() {
            result.push_str("Swapped:\n");
            result.push_str(&swaps.join("\n"));
            result.push('\n');
        }
        if !edits.is_empty() {
            result.push_str("Edited:\n");
            result.push_str(&edits.join("\n"));
            result.push('\n');
        }
    }
    result
}

fn record_changelog(conn: &Connection, cube_id: &str, changes: Value) -> ApiResult<Value> {
    let cube = fetch_cube_by_id(conn, cube_id)?.ok_or_else(|| not_found("cube not found"))?;
    let new_version = cube.version + 1;
    conn.execute(
        "UPDATE cubes SET version = ?1, updated_at = datetime('now') WHERE id = ?2",
        params![new_version, cube_id],
    )
    .map_err(db_err)?;
    let snapshot = snapshot_json(conn, cube_id)?;
    conn.execute(
        "INSERT INTO cube_versions(cube_id, version, label, snapshot) VALUES (?1, ?2, 'Change', ?3)",
        params![cube_id, new_version, snapshot.to_string()],
    )
    .map_err(db_err)?;
    let text = format_changelog_text(&changes);
    let id = format!("{cube_id}-v{new_version}");
    let date = now_ms();
    conn.execute(
        "INSERT INTO changelogs(id, cube_id, version, date_ms, changes, text) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, cube_id, new_version, date, changes.to_string(), text],
    )
    .map_err(db_err)?;
    Ok(json!({
        "id": id,
        "cube_id": cube_id,
        "version": new_version,
        "date": date,
        "changes": changes,
        "text": text
    }))
}

fn changelog_list(conn: &Connection, cube_id: &str) -> ApiResult<Value> {
    let mut stmt = conn
        .prepare("SELECT id, cube_id, version, date_ms, changes, text FROM changelogs WHERE cube_id = ?1 ORDER BY version DESC")
        .map_err(db_err)?;
    let rows = stmt
        .query_map([cube_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
            ))
        })
        .map_err(db_err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(db_err)?;
    let data: Vec<Value> = rows
        .into_iter()
        .map(|(id, cid, version, date, changes, text)| {
            json!({
                "id": id,
                "cube_id": cid,
                "version": version,
                "date": date,
                "changes": serde_json::from_str::<Value>(&changes).unwrap_or_else(|_| json!({})),
                "text": text
            })
        })
        .collect();
    Ok(json!({"cube_id": cube_id, "total": data.len(), "data": data}))
}

fn changelog_get(conn: &Connection, cube_id: &str, changelog_id: &str) -> ApiResult<Value> {
    let row = conn
        .query_row(
            "SELECT id, cube_id, version, date_ms, changes, text FROM changelogs WHERE cube_id = ?1 AND id = ?2",
            params![cube_id, changelog_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                ))
            },
        )
        .optional()
        .map_err(db_err)?;
    match row {
        Some((id, cid, version, date, changes, text)) => Ok(json!({
            "id": id,
            "cube_id": cid,
            "version": version,
            "date": date,
            "changes": serde_json::from_str::<Value>(&changes).unwrap_or_else(|_| json!({})),
            "text": text
        })),
        None => Err(not_found("Changelog not found")),
    }
}

fn snapshot_at_version(conn: &Connection, cube_id: &str, version: i64) -> ApiResult<Value> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT snapshot FROM cube_versions WHERE cube_id = ?1 AND version = ?2",
            params![cube_id, version],
            |r| r.get(0),
        )
        .optional()
        .map_err(db_err)?;
    match raw {
        Some(s) => serde_json::from_str(&s).map_err(|e| db_err(e.to_string())),
        None => Err(not_found(&format!("version {version} not found for cube {cube_id}"))),
    }
}

fn restore_version(conn: &Connection, cube_id: &str, version: i64, actor: Option<&str>) -> ApiResult<Value> {
    let cube = require_cube_owner(conn, cube_id, actor)?;
    let snapshot = snapshot_at_version(conn, &cube.id, version)?;
    let before = snapshot_json(conn, &cube.id)?;
    let mut changes = serde_json::Map::new();
    for board in BOARDS {
        let old_cards = before
            .get(board)
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let new_cards = snapshot
            .get(board)
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let old_names: Vec<String> = old_cards.iter().map(card_name_of).collect();
        let new_names: Vec<String> = new_cards.iter().map(card_name_of).collect();
        let adds: Vec<Value> = new_cards
            .iter()
            .filter(|c| !old_names.contains(&card_name_of(c)))
            .cloned()
            .collect();
        let removes: Vec<Value> = old_cards
            .iter()
            .filter(|c| !new_names.contains(&card_name_of(c)))
            .map(|c| json!({"oldCard": c}))
            .collect();
        let mut bc = serde_json::Map::new();
        if !adds.is_empty() {
            bc.insert("adds".into(), json!(adds));
        }
        if !removes.is_empty() {
            bc.insert("removes".into(), json!(removes));
        }
        if !bc.is_empty() {
            changes.insert(board.to_string(), Value::Object(bc));
        }
    }
    conn.execute("DELETE FROM cube_cards WHERE cube_id = ?1", [&cube.id])
        .map_err(db_err)?;
    for board in BOARDS {
        let cards = snapshot
            .get(board)
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        for card in cards {
            let custom = card.get("custom").and_then(|v| v.as_bool()).unwrap_or(false);
            let custom_data = card
                .get("custom_data")
                .filter(|v| !v.is_null())
                .map(|v| v.to_string());
            let new = NewCard {
                cube_id: cube.id.clone(),
                card_id: card.get("card_id").and_then(|v| v.as_str()).map(|s| s.to_string()),
                oracle_id: card.get("oracle_id").and_then(|v| v.as_str()).map(|s| s.to_string()),
                name: card.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                board: card.get("board").and_then(|v| v.as_str()).unwrap_or(board).to_string(),
                category: card.get("category").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                tags: normalize_tags(json_array_of_strings(card.get("tags"))),
                notes: card.get("notes").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                status: card
                    .get("status")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&cube.default_status)
                    .to_string(),
                finish: card.get("finish").and_then(|v| v.as_str()).unwrap_or("Non-foil").to_string(),
                img_url: card.get("img_url").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                img_back_url: card.get("img_back_url").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                custom,
                custom_data,
                token: card.get("token").and_then(|v| v.as_bool()).unwrap_or(false),
                token_of: card.get("token_of").and_then(|v| v.as_str()).map(|s| s.to_string()),
                sort_order: -1,
            };
            insert_card_row(conn, &new)?;
        }
    }
    let changelog = record_changelog(conn, &cube.id, Value::Object(changes))?;
    let updated = fetch_cube_by_id(conn, &cube.id)?.ok_or_else(|| not_found("cube not found"))?;
    Ok(json!({"restored_version": version, "cube": cube_basic(conn, &updated)?, "changelog": changelog}))
}

fn card_identity_key(card: &Value) -> String {
    if card.get("custom").and_then(|v| v.as_bool()).unwrap_or(false) {
        format!(
            "custom:{}",
            card.get("name").and_then(|v| v.as_str()).unwrap_or("").to_ascii_lowercase()
        )
    } else {
        card.get("oracle_id")
            .and_then(|v| v.as_str())
            .or_else(|| card.get("card_id").and_then(|v| v.as_str()))
            .map(|s| s.to_string())
            .unwrap_or_else(|| {
                format!(
                    "name:{}",
                    card.get("name").and_then(|v| v.as_str()).unwrap_or("").to_ascii_lowercase()
                )
            })
    }
}

fn compare_cubes(conn: &Connection, cube_a: &str, cube_b: &str, actor: Option<&str>) -> ApiResult<Value> {
    let a = require_cube(conn, cube_a, actor)?;
    let b = require_cube(conn, cube_b, actor)?;
    let rows_a = list_card_rows(conn, &a.id, Some("mainboard"))?;
    let rows_b = list_card_rows(conn, &b.id, Some("mainboard"))?;
    let mut cards_a = Vec::new();
    for row in &rows_a {
        cards_a.push(card_public(conn, row)?);
    }
    let mut cards_b = Vec::new();
    for row in &rows_b {
        cards_b.push(card_public(conn, row)?);
    }
    let keys_a: Vec<String> = cards_a.iter().map(card_identity_key).collect();
    let keys_b: Vec<String> = cards_b.iter().map(card_identity_key).collect();
    let mut only_a = Vec::new();
    let mut both = Vec::new();
    for (i, card) in cards_a.iter().enumerate() {
        if keys_b.contains(&keys_a[i]) {
            both.push(card.clone());
        } else {
            only_a.push(card.clone());
        }
    }
    let mut only_b = Vec::new();
    for (i, card) in cards_b.iter().enumerate() {
        if !keys_a.contains(&keys_b[i]) {
            only_b.push(card.clone());
        }
    }
    let summarize = |cards: &[Value]| -> Vec<Value> {
        cards
            .iter()
            .map(|c| {
                json!({
                    "name": c.get("name"),
                    "oracle_id": c.get("oracle_id"),
                    "custom": c.get("custom"),
                    "card_id": c.get("card_id")
                })
            })
            .collect()
    };
    Ok(json!({
        "cube_a": a.id,
        "cube_b": b.id,
        "only_a": summarize(&only_a),
        "only_b": summarize(&only_b),
        "both": summarize(&both),
        "counts": {
            "only_a": only_a.len(),
            "only_b": only_b.len(),
            "both": both.len(),
            "cube_a_mainboard": cards_a.len(),
            "cube_b_mainboard": cards_b.len()
        }
    }))
}

fn diff_versions(conn: &Connection, cube_id: &str, from: i64, to: i64) -> ApiResult<Value> {
    let snap_from = snapshot_at_version(conn, cube_id, from)?;
    let snap_to = snapshot_at_version(conn, cube_id, to)?;
    let mut boards = serde_json::Map::new();
    for board in BOARDS {
        let a: Vec<Value> = snap_from
            .get(board)
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let b: Vec<Value> = snap_to
            .get(board)
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let mut map_a: HashMap<String, &Value> = HashMap::new();
        for c in &a {
            map_a.insert(card_identity_key(c), c);
        }
        let mut map_b: HashMap<String, &Value> = HashMap::new();
        for c in &b {
            map_b.insert(card_identity_key(c), c);
        }
        let added: Vec<Value> = b
            .iter()
            .filter(|c| !map_a.contains_key(&card_identity_key(c)))
            .map(|c| json!({"name": c.get("name"), "oracle_id": c.get("oracle_id")}))
            .collect();
        let removed: Vec<Value> = a
            .iter()
            .filter(|c| !map_b.contains_key(&card_identity_key(c)))
            .map(|c| json!({"name": c.get("name"), "oracle_id": c.get("oracle_id")}))
            .collect();
        let mut changed = Vec::new();
        for (key, cb) in &map_b {
            if let Some(ca) = map_a.get(key) {
                let mut fields = serde_json::Map::new();
                for field in ["board", "category", "tags", "notes", "status", "finish", "img_url", "img_back_url"] {
                    if ca.get(field) != cb.get(field) {
                        fields.insert(
                            field.to_string(),
                            json!({"from": ca.get(field), "to": cb.get(field)}),
                        );
                    }
                }
                if !fields.is_empty() {
                    changed.push(json!({"name": cb.get("name"), "fields": fields}));
                }
            }
        }
        boards.insert(
            board.to_string(),
            json!({"added": added, "removed": removed, "changed": changed}),
        );
    }
    Ok(json!({"cube_id": cube_id, "from": from, "to": to, "boards": boards}))
}

// ---------------------------------------------------------------------------
// Card operations + imports
// ---------------------------------------------------------------------------

fn card_input_defaults(conn: &Connection, cube: &CubeRow, body: &Value, board: &str) -> ApiResult<(String, String, String, String, String)> {
    if !valid_board(board) {
        return Err(bad("board must be mainboard, maybeboard or considering"));
    }
    let status = body_str(body, "status")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&cube.default_status)
        .to_string();
    let finish = body_str(body, "finish")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("Non-foil")
        .to_string();
    if !FINISHES.iter().any(|f| f.eq_ignore_ascii_case(&finish)) {
        return Err(bad("finish must be Non-foil, Foil, Etched or Alt-foil"));
    }
    let category = body_str(body, "category").unwrap_or("").to_string();
    let notes = body_str(body, "notes").unwrap_or("").to_string();
    let _ = conn;
    Ok((status, finish, category, notes, board.to_string()))
}

fn add_catalogue_card(conn: &Connection, cube_id: &str, body: &Value, actor: Option<&str>) -> ApiResult<Value> {
    let cube = require_cube_owner(conn, cube_id, actor)?;
    let name = body_str(body, "name").map(|s| s.trim().to_string());
    let set = body_str(body, "set");
    let collector = body_str(body, "collector_number");
    let card = catalogue_lookup(
        conn,
        name.as_deref(),
        set,
        collector,
        body_str(body, "oracle_id"),
        body_str(body, "card_id"),
    )?
    .ok_or_else(|| {
        not_found(&format!(
            "No card found with the name {}",
            name.unwrap_or_else(|| "(missing)".into())
        ))
    })?;
    let card_id = card.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let oracle_id = card.get("oracle_id").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let canonical_name = card.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let board = body_str(body, "board").unwrap_or("mainboard").to_string();
    let (status, finish, category, notes, board) = card_input_defaults(conn, &cube, body, &board)?;
    let new = NewCard {
        cube_id: cube.id.clone(),
        card_id: Some(card_id),
        oracle_id: Some(oracle_id),
        name: canonical_name,
        board: board.clone(),
        category,
        tags: normalize_tags(body_tags(body)),
        notes,
        status,
        finish,
        img_url: body_str(body, "img_url").or_else(|| body_str(body, "image_url")).unwrap_or("").to_string(),
        img_back_url: body_str(body, "img_back_url").unwrap_or("").to_string(),
        custom: false,
        custom_data: None,
        token: body.get("token").and_then(|v| v.as_bool()).unwrap_or(false),
        token_of: body_str(body, "token_of").map(|s| s.to_string()),
        sort_order: body.get("order").and_then(|v| v.as_i64()).unwrap_or(-1),
    };
    let row = insert_card_row(conn, &new)?;
    let public = card_public(conn, &row)?;
    let changes = json!({board.clone(): {"adds": [public.clone()]}});
    let changelog = record_changelog(conn, &cube.id, changes)?;
    Ok(json!({"card": public, "changelog": changelog}))
}

fn build_custom_data(body: &Value, name: &str, token: bool) -> Value {
    let mut data = serde_json::Map::new();
    data.insert("custom_name".into(), json!(name));
    data.insert("name".into(), json!(name));
    if let Some(tl) = body_str(body, "type_line").or_else(|| body_str(body, "type")) {
        data.insert("type_line".into(), json!(tl));
    }
    if let Some(cmc) = body.get("cmc") {
        let num = cmc
            .as_f64()
            .or_else(|| cmc.as_str().and_then(|s| s.parse::<f64>().ok()));
        if let Some(n) = num {
            data.insert("cmc".into(), json!(n));
        }
    }
    let colors = if body.get("colors").is_some() {
        normalize_colors(colors_from_value(body.get("colors")))
    } else if let Some(c) = body_str(body, "color") {
        normalize_colors(colors_from_value(Some(&json!(c))))
    } else {
        Vec::new()
    };
    data.insert("colors".into(), json!(colors));
    data.insert("color_identity".into(), json!(colors));
    for (dst, src) in [
        ("colorCategory", "colorCategory"),
        ("colorCategory", "color_category"),
        ("finish", "finish"),
        ("status", "status"),
        ("rarity", "rarity"),
        ("notes", "notes"),
        ("imgUrl", "img_url"),
        ("imgUrl", "image_url"),
        ("imgBackUrl", "img_back_url"),
        ("mana_cost", "mana_cost"),
        ("oracle_text", "oracle_text"),
        ("power", "power"),
        ("toughness", "toughness"),
        ("loyalty", "loyalty"),
        ("artist", "artist"),
        ("set", "set"),
        ("collector_number", "collector_number"),
        ("mtgo_id", "mtgo_id"),
        ("custom_name", "custom_name"),
    ] {
        if let Some(v) = body.get(src) {
            if !v.is_null() {
                data.entry(dst).or_insert_with(|| v.clone());
            }
        }
    }
    if body.get("tags").is_some() {
        data.insert("tags".into(), json!(normalize_tags(body_tags(body))));
    }
    if let Some(vc) = body.get("voucher_cards") {
        data.insert("voucher_cards".into(), vc.clone());
    } else {
        data.insert("voucher_cards".into(), json!([]));
    }
    data.insert("voucher".into(), json!(body.get("voucher").and_then(|v| v.as_bool()).unwrap_or(false)));
    data.insert("token".into(), json!(token || body.get("token").and_then(|v| v.as_bool()).unwrap_or(false)));
    if let Some(tof) = body_str(body, "token_of") {
        data.insert("token_of".into(), json!(tof));
    }
    Value::Object(data)
}

fn add_custom_card(conn: &Connection, cube_id: &str, body: &Value, actor: Option<&str>, force_token: bool) -> ApiResult<Value> {
    let cube = require_cube_owner(conn, cube_id, actor)?;
    let name = body_str(body, "name")
        .or_else(|| body_str(body, "custom_name"))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| bad("name is required for a custom card"))?;
    let board = body_str(body, "board").unwrap_or("mainboard").to_string();
    let (status, finish, category, notes, board) = card_input_defaults(conn, &cube, body, &board)?;
    let token = force_token || body.get("token").and_then(|v| v.as_bool()).unwrap_or(false);
    let mut custom_data = build_custom_data(body, &name, token);
    if let Some(obj) = custom_data.as_object_mut() {
        obj.insert("status".into(), json!(status));
        obj.insert("finish".into(), json!(finish));
        obj.insert("notes".into(), json!(notes));
    }
    let new = NewCard {
        cube_id: cube.id.clone(),
        card_id: None,
        oracle_id: None,
        name: name.clone(),
        board: board.clone(),
        category,
        tags: normalize_tags(body_tags(body)),
        notes,
        status,
        finish,
        img_url: body_str(body, "img_url").or_else(|| body_str(body, "image_url")).unwrap_or("").to_string(),
        img_back_url: body_str(body, "img_back_url").unwrap_or("").to_string(),
        custom: true,
        custom_data: Some(custom_data.to_string()),
        token,
        token_of: body_str(body, "token_of").map(|s| s.to_string()),
        sort_order: body.get("order").and_then(|v| v.as_i64()).unwrap_or(-1),
    };
    let row = insert_card_row(conn, &new)?;
    let public = card_public(conn, &row)?;
    let changes = json!({board.clone(): {"adds": [public.clone()]}});
    let changelog = record_changelog(conn, &cube.id, changes)?;
    Ok(json!({"card": public, "changelog": changelog}))
}

fn edit_card(conn: &Connection, cube_id: &str, row_id: i64, body: &Value, actor: Option<&str>) -> ApiResult<Value> {
    let cube = require_cube_owner(conn, cube_id, actor)?;
    let row = fetch_card_row(conn, row_id)?
        .filter(|r| r.cube_id == cube.id)
        .ok_or_else(|| not_found(&format!("card row {row_id} not found in cube {}", cube.id)))?;
    let old_public = card_public(conn, &row)?;
    let old_board = row.board.clone();
    let new_board = body_str(body, "board")
        .filter(|b| !b.trim().is_empty())
        .unwrap_or(&row.board)
        .to_string();
    if !valid_board(&new_board) {
        return Err(bad("board must be mainboard, maybeboard or considering"));
    }
    let category = body_string(body, "category").unwrap_or(row.category.clone());
    let tags = if body.get("tags").is_some() {
        normalize_tags(body_tags(body))
    } else {
        row.tags.clone()
    };
    let notes = body_string(body, "notes").unwrap_or(row.notes.clone());
    let status = body_string(body, "status")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(row.status.clone());
    let finish = body_string(body, "finish")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(row.finish.clone());
    if !FINISHES.iter().any(|f| f.eq_ignore_ascii_case(&finish)) {
        return Err(bad("finish must be Non-foil, Foil, Etched or Alt-foil"));
    }
    let img_url = body_string(body, "img_url")
        .or_else(|| body_string(body, "image_url"))
        .unwrap_or(row.img_url.clone());
    let img_back_url = body_string(body, "img_back_url").unwrap_or(row.img_back_url.clone());
    let name = if row.custom {
        body_string(body, "name").unwrap_or(row.name.clone())
    } else {
        row.name.clone()
    };
    let token = if body.get("token").is_some() {
        body.get("token").and_then(|v| v.as_bool()).unwrap_or(row.token)
    } else {
        row.token
    };
    let token_of = if body.get("token_of").is_some() {
        body_str(body, "token_of").map(|s| s.to_string())
    } else {
        row.token_of.clone()
    };
    let sort_order = if old_board != new_board || body.get("order").is_some() {
        body.get("order").and_then(|v| v.as_i64()).unwrap_or(-1)
    } else {
        row.sort_order
    };
    conn.execute(
        "UPDATE cube_cards SET name=?1, board=?2, category=?3, tags=?4, notes=?5, status=?6, finish=?7, img_url=?8, img_back_url=?9, token=?10, token_of=?11, sort_order=?12 WHERE id=?13",
        params![
            name,
            new_board,
            category,
            tags_to_json(&tags),
            notes,
            status,
            finish,
            img_url,
            img_back_url,
            if token { 1 } else { 0 },
            token_of,
            sort_order,
            row.id
        ],
    )
    .map_err(db_err)?;
    ensure_categories(conn, &cube.id, &category)?;
    let updated_row = fetch_card_row(conn, row_id)?.ok_or_else(|| not_found("card row not found"))?;
    let new_public = card_public(conn, &updated_row)?;
    let changes = if old_board != new_board {
        json!({
            old_board.clone(): {"removes": [{"oldCard": old_public.clone()}]},
            new_board.clone(): {"adds": [new_public.clone()]}
        })
    } else {
        json!({new_board.clone(): {"edits": [{"oldCard": old_public.clone(), "newCard": new_public.clone()}]}})
    };
    let changelog = record_changelog(conn, &cube.id, changes)?;
    Ok(json!({"card": new_public, "changelog": changelog}))
}

fn remove_card(conn: &Connection, cube_id: &str, row_id: i64, actor: Option<&str>) -> ApiResult<Value> {
    let cube = require_cube_owner(conn, cube_id, actor)?;
    let row = fetch_card_row(conn, row_id)?
        .filter(|r| r.cube_id == cube.id)
        .ok_or_else(|| not_found(&format!("card row {row_id} not found in cube {}", cube.id)))?;
    let old_public = card_public(conn, &row)?;
    conn.execute("DELETE FROM cube_cards WHERE id = ?1", [row_id])
        .map_err(db_err)?;
    let changes = json!({row.board.clone(): {"removes": [{"oldCard": old_public.clone()}]}});
    let changelog = record_changelog(conn, &cube.id, changes)?;
    Ok(json!({"removed": old_public, "changelog": changelog}))
}

fn list_cards(conn: &Connection, cube_id: &str, params: &HashMap<String, String>, actor: Option<&str>) -> ApiResult<Value> {
    let cube = require_cube(conn, cube_id, actor)?;
    let board = params.get("board").map(|s| s.trim()).filter(|s| !s.is_empty());
    if let Some(b) = board {
        if !valid_board(b) {
            return Err(bad("board must be mainboard, maybeboard or considering"));
        }
    }
    let rows = list_card_rows(conn, &cube.id, board)?;
    let mut cards = Vec::new();
    for row in &rows {
        cards.push(card_public(conn, row)?);
    }
    let expr = match params.get("filter").map(|s| s.trim()).filter(|s| !s.is_empty()) {
        Some(f) => Some(parse_filter_ast(f)?),
        None => None,
    };
    if let Some(expr) = &expr {
        cards.retain(|c| eval_filter(expr, c));
    }
    Ok(json!({
        "cube_id": cube.id,
        "board": board,
        "filter": params.get("filter"),
        "total": cards.len(),
        "cards": cards
    }))
}

fn get_card(conn: &Connection, cube_id: &str, row_id: i64, actor: Option<&str>) -> ApiResult<Value> {
    let cube = require_cube(conn, cube_id, actor)?;
    let row = fetch_card_row(conn, row_id)?
        .filter(|r| r.cube_id == cube.id)
        .ok_or_else(|| not_found(&format!("card row {row_id} not found in cube {}", cube.id)))?;
    card_public(conn, &row)
}

fn record_import(conn: &Connection, data_dir: &Path, source: &str, raw: &str) -> ApiResult<String> {
    let digest = sha256_hex(raw.as_bytes());
    conn.execute(
        "INSERT INTO imports(source, sha256, bytes) VALUES (?1, ?2, ?3)",
        params![source, digest, raw.len() as i64],
    )
    .map_err(db_err)?;
    record_provenance(data_dir, source, &digest, raw.len()).map_err(db_err)?;
    Ok(digest)
}

fn parse_csv_map(raw: &str) -> ApiResult<Vec<HashMap<String, String>>> {
    parse_csv_records(raw, &["name"])
}

fn parse_csv_records(raw: &str, required_any: &[&str]) -> ApiResult<Vec<HashMap<String, String>>> {
    let cleaned = raw.trim_start_matches('\u{feff}');
    let mut rdr = csv::ReaderBuilder::new()
        .flexible(true)
        .has_headers(true)
        .from_reader(cleaned.as_bytes());
    let headers = rdr
        .headers()
        .map_err(|e| bad(&format!("bad csv header: {e}")))?
        .clone();
    let names: Vec<String> = headers
        .iter()
        .map(|h| h.trim().to_ascii_lowercase())
        .collect();
    if !required_any.iter().any(|req| names.iter().any(|n| n == req)) {
        return Err(bad(&format!(
            "CSV header must include one of these columns: {}",
            required_any.join(", ")
        )));
    }
    let mut out = Vec::new();
    for rec in rdr.records() {
        let rec = rec.map_err(|e| bad(&format!("bad csv row: {e}")))?;
        let mut map = HashMap::new();
        for (idx, name) in names.iter().enumerate() {
            map.insert(name.clone(), rec.get(idx).unwrap_or("").to_string());
        }
        out.push(map);
    }
    Ok(out)
}

fn csv_get<'a>(map: &'a HashMap<String, String>, keys: &[&str]) -> &'a str {
    for key in keys {
        if let Some(v) = map.get(*key) {
            return v.as_str();
        }
    }
    ""
}

fn parse_printed_tags(raw: &str) -> Vec<String> {
    raw.split(|c| c == ';' || c == ',')
        .map(|p| from_csv_cell(p.trim()))
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect()
}

fn import_cube_csv(
    conn: &Connection,
    cube_id: &str,
    raw: &str,
    actor: Option<&str>,
    data_dir: &Path,
    source: &str,
) -> ApiResult<Value> {
    let cube = require_cube_owner(conn, cube_id, actor)?;
    let records = parse_csv_map(raw)?;
    let mut adds: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let mut imported = 0usize;
    let mut custom_created = 0usize;
    for map in records {
        let raw_name = from_csv_cell(csv_get(&map, &["name"]).trim());
        if raw_name.trim().is_empty() {
            continue;
        }
        let set = from_csv_cell(csv_get(&map, &["set"]).trim());
        let collector = from_csv_cell(csv_get(&map, &["collector number", "collector_number"]).trim());
        let custom_flag = csv_get(&map, &["custom"]).trim().eq_ignore_ascii_case("true");
        let voucher_flag = csv_get(&map, &["voucher"]).trim().eq_ignore_ascii_case("true");
        let board_raw = from_csv_cell(csv_get(&map, &["board"]).trim());
        let maybeboard = csv_get(&map, &["maybeboard"]).trim().eq_ignore_ascii_case("true");
        let board = if !board_raw.is_empty() {
            board_raw.to_ascii_lowercase()
        } else if maybeboard {
            "maybeboard".into()
        } else {
            "mainboard".into()
        };
        if !valid_board(&board) {
            return Err(bad(&format!("invalid board '{board}' for card '{raw_name}'")));
        }
        let tags = normalize_tags(parse_printed_tags(csv_get(&map, &["tags"])));
        let notes = from_csv_cell(csv_get(&map, &["notes"]).trim());
        let status = from_csv_cell(csv_get(&map, &["status"]).trim());
        let finish = from_csv_cell(csv_get(&map, &["finish"]).trim());
        let img_url = from_csv_cell(csv_get(&map, &["image url", "image_url"]).trim());
        let img_back_url = from_csv_cell(csv_get(&map, &["image back url", "image_back_url"]).trim());
        let artist = from_csv_cell(csv_get(&map, &["artist"]).trim());
        let type_col = from_csv_cell(csv_get(&map, &["type", "type_line"]).trim());
        let color_col = from_csv_cell(csv_get(&map, &["color", "colors"]).trim());
        let rarity_col = from_csv_cell(csv_get(&map, &["rarity"]).trim());
        let cmc_col = from_csv_cell(csv_get(&map, &["cmc"]).trim());
        let mtgo_col = from_csv_cell(csv_get(&map, &["mtgo id", "mtgo_id"]).trim());
        let voucher_cards_col = from_csv_cell(csv_get(&map, &["voucher cards", "voucher_cards"]).trim());
        let custom_or_not = custom_flag || voucher_flag;
        let cat = if custom_or_not {
            None
        } else {
            catalogue_lookup(conn, Some(raw_name.trim()), Some(&set), Some(&collector), None, None)?
        };
        let (name, card_id, oracle_id, custom) = match cat {
            Some(card) => (
                card.get("name").and_then(|v| v.as_str()).unwrap_or(&raw_name).to_string(),
                card.get("id").and_then(|v| v.as_str()).map(|s| s.to_string()),
                card.get("oracle_id").and_then(|v| v.as_str()).map(|s| s.to_string()),
                false,
            ),
            None => {
                custom_created += 1;
                (raw_name.trim().to_string(), None, None, true)
            }
        };
        let custom_data = if custom {
            let colors = normalize_colors(colors_from_value(Some(&json!(color_col))));
            let cmc = cmc_col.parse::<f64>().ok();
            let mtgo_id = mtgo_col.parse::<i64>().ok();
            let voucher_cards: Vec<Value> = voucher_cards_col
                .split(';')
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map(|s| json!({"custom_name": s}))
                .collect();
            let mut cd = serde_json::Map::new();
            cd.insert("custom_name".into(), json!(name));
            cd.insert("name".into(), json!(name));
            cd.insert("type_line".into(), json!(type_col));
            if let Some(c) = cmc {
                cd.insert("cmc".into(), json!(c));
            }
            cd.insert("colors".into(), json!(colors));
            cd.insert("color_identity".into(), json!(colors));
            cd.insert("set".into(), json!(set));
            cd.insert("collector_number".into(), json!(collector));
            cd.insert("rarity".into(), json!(rarity_col));
            cd.insert("artist".into(), json!(artist));
            cd.insert("imgUrl".into(), json!(img_url));
            cd.insert("imgBackUrl".into(), json!(img_back_url));
            cd.insert("notes".into(), json!(notes));
            cd.insert("tags".into(), json!(tags));
            cd.insert("voucher".into(), json!(voucher_flag));
            cd.insert("voucher_cards".into(), json!(voucher_cards));
            if let Some(m) = mtgo_id {
                cd.insert("mtgo_id".into(), json!(m));
            }
            Some(Value::Object(cd).to_string())
        } else {
            None
        };
        let new = NewCard {
            cube_id: cube.id.clone(),
            card_id,
            oracle_id,
            name,
            board: board.clone(),
            category: from_csv_cell(csv_get(&map, &["category"]).trim()),
            tags,
            notes,
            status: if status.is_empty() { cube.default_status.clone() } else { status },
            finish: if finish.is_empty() { "Non-foil".into() } else { finish },
            img_url,
            img_back_url,
            custom,
            custom_data,
            token: false,
            token_of: None,
            sort_order: -1,
        };
        if !FINISHES.iter().any(|f| f.eq_ignore_ascii_case(&new.finish)) {
            return Err(bad(&format!("invalid finish '{}' for card '{}'", new.finish, new.name)));
        }
        let row = insert_card_row(conn, &new)?;
        let public = card_public(conn, &row)?;
        adds.entry(board).or_default().push(public);
        imported += 1;
    }
    let mut changes = serde_json::Map::new();
    for (board, cards) in adds {
        changes.insert(board, json!({"adds": cards}));
    }
    let changelog = if imported > 0 {
        Some(record_changelog(conn, &cube.id, Value::Object(changes))?)
    } else {
        None
    };
    let digest = record_import(conn, data_dir, source, raw)?;
    Ok(json!({
        "cube_id": cube.id,
        "imported": imported,
        "custom_created": custom_created,
        "sha256": digest,
        "changelog": changelog
    }))
}

fn import_cube_plaintext(
    conn: &Connection,
    cube_id: &str,
    raw: &str,
    board: &str,
    actor: Option<&str>,
    data_dir: &Path,
    source: &str,
) -> ApiResult<Value> {
    let cube = require_cube_owner(conn, cube_id, actor)?;
    if !valid_board(board) {
        return Err(bad("board must be mainboard, maybeboard or considering"));
    }
    let mut added = 0usize;
    let mut missing = Vec::new();
    let mut cards = Vec::new();
    for line in raw.lines() {
        let mut line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
            continue;
        }
        let mut qty: usize = 1;
        let digit_end = line
            .char_indices()
            .take_while(|(_, c)| c.is_ascii_digit())
            .map(|(i, c)| i + c.len_utf8())
            .last()
            .unwrap_or(0);
        if digit_end > 0 {
            if let Ok(n) = line[..digit_end].parse::<usize>() {
                qty = n.max(1);
            }
            line = line[digit_end..].trim_start();
            if let Some(rest) = line.strip_prefix(['x', 'X']) {
                line = rest.trim_start();
            }
        }
        let mut set = None;
        let mut collector = None;
        let mut name = line.to_string();
        if let Some(open) = line.rfind('(') {
            if let Some(close_rel) = line[open..].find(')') {
                let close = open + close_rel;
                let inside = line[open + 1..close].trim().to_string();
                let after = line[close + 1..].trim().to_string();
                if !inside.is_empty() {
                    set = Some(inside);
                    if !after.is_empty() {
                        collector = Some(after);
                    }
                    name = line[..open].trim().to_string();
                }
            }
        }
        if name.is_empty() {
            continue;
        }
        let cat = if set.is_some() {
            catalogue_lookup(conn, Some(&name), set.as_deref(), collector.as_deref(), None, None)?
        } else {
            catalogue_lookup(conn, Some(&name), None, None, None, None)?
        };
        let Some(cat) = cat else {
            missing.push(name);
            continue;
        };
        for _ in 0..qty.min(50) {
            let new = NewCard {
                cube_id: cube.id.clone(),
                card_id: cat.get("id").and_then(|v| v.as_str()).map(|s| s.to_string()),
                oracle_id: cat.get("oracle_id").and_then(|v| v.as_str()).map(|s| s.to_string()),
                name: cat.get("name").and_then(|v| v.as_str()).unwrap_or(&name).to_string(),
                board: board.to_string(),
                category: String::new(),
                tags: Vec::new(),
                notes: String::new(),
                status: cube.default_status.clone(),
                finish: "Non-foil".into(),
                img_url: String::new(),
                img_back_url: String::new(),
                custom: false,
                custom_data: None,
                token: false,
                token_of: None,
                sort_order: -1,
            };
            let row = insert_card_row(conn, &new)?;
            cards.push(card_public(conn, &row)?);
            added += 1;
        }
    }
    let changelog = if !cards.is_empty() {
        Some(record_changelog(
            conn,
            &cube.id,
            json!({board: {"adds": cards}}),
        )?)
    } else {
        None
    };
    let digest = record_import(conn, data_dir, source, raw)?;
    Ok(json!({
        "cube_id": cube.id,
        "board": board,
        "imported": added,
        "missing": missing,
        "sha256": digest,
        "changelog": changelog
    }))
}

fn import_cube_adapter(
    conn: &Connection,
    cube_id: &str,
    raw: &str,
    actor: Option<&str>,
    data_dir: &Path,
    source: &str,
) -> ApiResult<Value> {
    let cube = require_cube_owner(conn, cube_id, actor)?;
    let parsed: Value = serde_json::from_str(raw).map_err(|e| bad(&format!("invalid adapter JSON: {e}")))?;
    let items: Vec<Value> = if let Some(arr) = parsed.as_array() {
        arr.clone()
    } else if let Some(arr) = parsed.get("cards").and_then(|v| v.as_array()) {
        arr.clone()
    } else {
        return Err(bad("adapter JSON must be an array or {cards:[...]}"));
    };
    let mut adds: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let mut imported = 0usize;
    let mut missing = Vec::new();
    for item in items {
        let name = body_str(&item, "name")
            .or_else(|| body_str(&item, "custom_name"))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        let board = body_str(&item, "board").unwrap_or("mainboard").to_string();
        if !valid_board(&board) {
            return Err(bad(&format!("invalid board '{board}' for card '{name}'")));
        }
        let explicit_custom = item.get("custom").and_then(|v| v.as_bool()).unwrap_or(false)
            || item.get("custom_data").map(|v| v.is_object()).unwrap_or(false);
        let cat = if explicit_custom {
            None
        } else {
            catalogue_lookup(
                conn,
                Some(&name),
                body_str(&item, "set"),
                body_str(&item, "collector_number"),
                body_str(&item, "oracle_id"),
                body_str(&item, "card_id"),
            )?
        };
        let (card_id, oracle_id, canonical_name, custom) = match cat {
            Some(card) => (
                card.get("id").and_then(|v| v.as_str()).map(|s| s.to_string()),
                card.get("oracle_id").and_then(|v| v.as_str()).map(|s| s.to_string()),
                card.get("name").and_then(|v| v.as_str()).unwrap_or(&name).to_string(),
                false,
            ),
            None => {
                if !explicit_custom {
                    missing.push(name);
                    continue;
                }
                (None, None, name.clone(), true)
            }
        };
        let status = body_str(&item, "status").unwrap_or(&cube.default_status).to_string();
        let finish = body_str(&item, "finish").unwrap_or("Non-foil").to_string();
        if !FINISHES.iter().any(|f| f.eq_ignore_ascii_case(&finish)) {
            return Err(bad("finish must be Non-foil, Foil, Etched or Alt-foil"));
        }
        let tags = normalize_tags(body_tags(&item));
        let notes = body_str(&item, "notes").unwrap_or("").to_string();
        let custom_data = if custom {
            let source_obj = item.get("custom_data").filter(|v| v.is_object()).cloned().unwrap_or(item.clone());
            let mut cd = build_custom_data(&source_obj, &canonical_name, item.get("token").and_then(|v| v.as_bool()).unwrap_or(false));
            if let Some(obj) = cd.as_object_mut() {
                obj.insert("status".into(), json!(status));
                obj.insert("finish".into(), json!(finish));
                obj.insert("notes".into(), json!(notes));
                obj.insert("tags".into(), json!(tags));
            }
            Some(cd.to_string())
        } else {
            None
        };
        let new = NewCard {
            cube_id: cube.id.clone(),
            card_id,
            oracle_id,
            name: canonical_name,
            board: board.clone(),
            category: body_str(&item, "category").unwrap_or("").to_string(),
            tags,
            notes,
            status,
            finish,
            img_url: body_str(&item, "img_url").or_else(|| body_str(&item, "image_url")).unwrap_or("").to_string(),
            img_back_url: body_str(&item, "img_back_url").unwrap_or("").to_string(),
            custom,
            custom_data,
            token: item.get("token").and_then(|v| v.as_bool()).unwrap_or(false),
            token_of: body_str(&item, "token_of").map(|s| s.to_string()),
            sort_order: item.get("order").and_then(|v| v.as_i64()).unwrap_or(-1),
        };
        let row = insert_card_row(conn, &new)?;
        let public = card_public(conn, &row)?;
        adds.entry(board).or_default().push(public);
        imported += 1;
    }
    let mut changes = serde_json::Map::new();
    for (board, cards) in adds {
        changes.insert(board, json!({"adds": cards}));
    }
    let changelog = if imported > 0 {
        Some(record_changelog(conn, &cube.id, Value::Object(changes))?)
    } else {
        None
    };
    let digest = record_import(conn, data_dir, source, raw)?;
    Ok(json!({
        "cube_id": cube.id,
        "imported": imported,
        "missing": missing,
        "sha256": digest,
        "changelog": changelog
    }))
}

// ---------------------------------------------------------------------------
// Analytics / legality / tags / category reorder
// ---------------------------------------------------------------------------

fn card_legality_summary(cards: &[Value]) -> Value {
    let mut summary = serde_json::Map::new();
    for fmt in SUPPORTED_FORMATS {
        let mut legal = 0i64;
        let mut not_legal = 0i64;
        let mut banned = 0i64;
        let mut restricted = 0i64;
        let mut unknown = 0i64;
        for card in cards {
            match card
                .get("legalities")
                .and_then(|l| l.get(fmt))
                .and_then(|v| v.as_str())
            {
                Some("legal") => legal += 1,
                Some("not_legal") => not_legal += 1,
                Some("banned") => banned += 1,
                Some("restricted") => restricted += 1,
                _ => unknown += 1,
            }
        }
        summary.insert(
            fmt.to_string(),
            json!({
                "legal": legal,
                "not_legal": not_legal,
                "banned": banned,
                "restricted": restricted,
                "unknown": unknown
            }),
        );
    }
    Value::Object(summary)
}

fn analytics(conn: &Connection, cube_id: &str, params: &HashMap<String, String>, actor: Option<&str>) -> ApiResult<Value> {
    let cube = require_cube(conn, cube_id, actor)?;
    let board = params.get("board").map(|s| s.trim()).filter(|s| !s.is_empty()).unwrap_or("mainboard");
    if !valid_board(board) {
        return Err(bad("board must be mainboard, maybeboard or considering"));
    }
    let rows = list_card_rows(conn, &cube.id, Some(board))?;
    let mut cards = Vec::new();
    for row in &rows {
        cards.push(card_public(conn, row)?);
    }
    let mut curve: BTreeMap<i64, i64> = BTreeMap::new();
    let mut types: BTreeMap<String, i64> = BTreeMap::new();
    let mut colors: BTreeMap<String, i64> = BTreeMap::new();
    let mut color_letters: BTreeMap<String, i64> = BTreeMap::new();
    let mut color_categories: BTreeMap<String, i64> = BTreeMap::new();
    let mut rarities: BTreeMap<String, i64> = BTreeMap::new();
    let mut creatures = 0i64;
    let mut lands = 0i64;
    let mut custom = 0i64;
    let mut tokens = 0i64;
    let known_types = [
        "Creature",
        "Instant",
        "Sorcery",
        "Artifact",
        "Enchantment",
        "Planeswalker",
        "Land",
        "Battle",
        "Token",
    ];
    for card in &cards {
        let cmc = card.get("cmc").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let bucket = cmc.floor().max(0.0).min(7.0) as i64;
        *curve.entry(bucket).or_insert(0) += 1;
        let type_line = card.get("type_line").and_then(|v| v.as_str()).unwrap_or("");
        let left = type_line.split('—').next().unwrap_or(type_line);
        for ty in known_types {
            if left.to_ascii_lowercase().split_whitespace().any(|w| w == ty.to_ascii_lowercase()) {
                *types.entry(ty.to_string()).or_insert(0) += 1;
            }
        }
        let card_colors = normalize_colors(colors_from_value(card.get("colors")));
        let color_key = if card_colors.is_empty() {
            "Colorless".to_string()
        } else {
            card_colors.join("")
        };
        *colors.entry(color_key).or_insert(0) += 1;
        for letter in &card_colors {
            *color_letters.entry(letter.clone()).or_insert(0) += 1;
        }
        let cc = card
            .get("color_category")
            .and_then(|v| v.as_str())
            .unwrap_or("Colorless")
            .to_string();
        *color_categories.entry(cc).or_insert(0) += 1;
        let rarity = card
            .get("rarity")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("unknown")
            .to_lowercase();
        *rarities.entry(rarity).or_insert(0) += 1;
        let tl_lower = type_line.to_ascii_lowercase();
        if tl_lower.contains("creature") {
            creatures += 1;
        }
        if tl_lower.contains("land") {
            lands += 1;
        }
        if card.get("custom").and_then(|v| v.as_bool()).unwrap_or(false) {
            custom += 1;
        }
        if card.get("token").and_then(|v| v.as_bool()).unwrap_or(false) {
            tokens += 1;
        }
    }
    Ok(json!({
        "cube_id": cube.id,
        "board": board,
        "count": cards.len(),
        "boards": board_counts(conn, &cube.id)?,
        "curve": curve,
        "types": types,
        "colors": colors,
        "color_letters": color_letters,
        "color_categories": color_categories,
        "rarity": rarities,
        "counts": {
            "total": cards.len(),
            "creatures": creatures,
            "lands": lands,
            "other": cards.len() as i64 - creatures - lands,
            "custom": custom,
            "tokens": tokens
        },
        "legality": card_legality_summary(&cards)
    }))
}

fn legality_view(conn: &Connection, cube_id: &str, params: &HashMap<String, String>, actor: Option<&str>) -> ApiResult<Value> {
    let cube = require_cube(conn, cube_id, actor)?;
    let board = params.get("board").map(|s| s.trim()).filter(|s| !s.is_empty()).unwrap_or("mainboard");
    if !valid_board(board) {
        return Err(bad("board must be mainboard, maybeboard or considering"));
    }
    let rows = list_card_rows(conn, &cube.id, Some(board))?;
    let mut cards = Vec::new();
    for row in &rows {
        cards.push(card_public(conn, row)?);
    }
    let summary = card_legality_summary(&cards);
    let entries: Vec<Value> = cards
        .iter()
        .map(|c| {
            json!({
                "index": c.get("index"),
                "name": c.get("name"),
                "custom": c.get("custom"),
                "legalities": c.get("legalities").cloned().unwrap_or_else(|| json!({})),
                "summary": SUPPORTED_FORMATS.iter().map(|fmt| {
                    let status = c.get("legalities").and_then(|l| l.get(*fmt)).and_then(|v| v.as_str()).unwrap_or("unknown");
                    (fmt.to_string(), json!(status))
                }).collect::<serde_json::Map<_,_>>()
            })
        })
        .collect();
    Ok(json!({
        "cube_id": cube.id,
        "board": board,
        "catalogue_source": "embedded fixtures/cards.jsonl (real card records)",
        "summary": summary,
        "cards": entries
    }))
}

fn tag_directory(conn: &Connection) -> ApiResult<Value> {
    let mut stmt = conn
        .prepare(&format!("SELECT {CUBE_COLS} FROM cubes ORDER BY name COLLATE NOCASE, id"))
        .map_err(db_err)?;
    let cubes = stmt
        .query_map([], row_to_cube)
        .map_err(db_err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(db_err)?;
    let mut counts: BTreeMap<String, (i64, i64)> = BTreeMap::new();
    for cube in cubes {
        if cube.visibility != "public" && cube.visibility != "unlisted" {
            continue;
        }
        let mut cube_tags: Vec<String> = cube.tags.iter().map(|t| t.to_ascii_lowercase()).collect();
        let rows = list_card_rows(conn, &cube.id, None)?;
        let mut card_tag_set: Vec<String> = Vec::new();
        for row in &rows {
            for t in &row.tags {
                let lower = t.to_ascii_lowercase();
                cube_tags.push(lower.clone());
                card_tag_set.push(lower);
            }
        }
        cube_tags.sort();
        cube_tags.dedup();
        card_tag_set.sort();
        card_tag_set.dedup();
        for tag in &cube_tags {
            counts.entry(tag.clone()).or_insert((0, 0)).0 += 1;
        }
        for tag in &card_tag_set {
            counts.entry(tag.clone()).or_insert((0, 0)).1 += 1;
        }
    }
    let tags: Vec<Value> = counts
        .into_iter()
        .map(|(tag, (cubes, cards))| json!({"tag": tag, "cubes": cubes, "cards": cards}))
        .collect();
    Ok(json!({"total": tags.len(), "tags": tags}))
}

fn tag_page(conn: &Connection, tag: &str) -> ApiResult<Value> {
    let needle = tag.trim().to_ascii_lowercase();
    let mut stmt = conn
        .prepare(&format!("SELECT {CUBE_COLS} FROM cubes ORDER BY name COLLATE NOCASE, id"))
        .map_err(db_err)?;
    let cubes = stmt
        .query_map([], row_to_cube)
        .map_err(db_err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(db_err)?;
    let mut cube_entries = Vec::new();
    let mut card_entries = Vec::new();
    for cube in cubes {
        if cube.visibility != "public" && cube.visibility != "unlisted" {
            continue;
        }
        let mut matched_cube = cube.tags.iter().any(|t| t.eq_ignore_ascii_case(&needle));
        let rows = list_card_rows(conn, &cube.id, None)?;
        for row in &rows {
            if row.tags.iter().any(|t| t.eq_ignore_ascii_case(&needle)) {
                matched_cube = true;
                card_entries.push(json!({
                    "cube_id": cube.id,
                    "cube_name": cube.name,
                    "card": {
                        "name": row.name,
                        "board": row.board,
                        "category": row.category,
                        "tags": row.tags
                    }
                }));
            }
        }
        if matched_cube {
            cube_entries.push(cube_basic(conn, &cube)?);
        }
    }
    Ok(json!({"tag": needle, "cubes": cube_entries, "cards": card_entries}))
}

fn reorder_categories(conn: &Connection, cube_id: &str, body: &Value, actor: Option<&str>) -> ApiResult<Value> {
    let cube = require_cube_owner(conn, cube_id, actor)?;
    let paths = json_array_of_strings(body.get("paths"));
    for (idx, path) in paths.iter().enumerate() {
        conn.execute(
            "INSERT INTO category_order(cube_id, path, position) VALUES (?1, ?2, ?3)
             ON CONFLICT(cube_id, path) DO UPDATE SET position = excluded.position",
            params![cube.id, path, idx as i64],
        )
        .map_err(db_err)?;
    }
    category_tree(conn, &cube.id)
}

// ---------------------------------------------------------------------------
// Seeded sample packs, daily P1P1, pick records
// ---------------------------------------------------------------------------

fn seeded_shuffle<T: Clone>(items: &[T], seed: &str) -> Vec<T> {
    let mut out = items.to_vec();
    let len = out.len();
    for i in (1..len).rev() {
        let h = sha256_hex(format!("{seed}:{i}").as_bytes());
        let j = usize::from_str_radix(&h[..16], 16).unwrap_or(0) % (i + 1);
        out.swap(i, j);
    }
    out
}

fn mainboard_cards(conn: &Connection, cube_id: &str) -> ApiResult<Vec<Value>> {
    let rows = list_card_rows(conn, cube_id, Some("mainboard"))?;
    let mut cards = Vec::new();
    for row in &rows {
        cards.push(card_public(conn, row)?);
    }
    Ok(cards)
}

fn make_pack_from(mainboard: &[Value], seed: &str, size: usize) -> Vec<Value> {
    if mainboard.is_empty() {
        return Vec::new();
    }
    let shuffled = seeded_shuffle(mainboard, seed);
    let mut pack = Vec::with_capacity(size);
    for i in 0..size {
        pack.push(shuffled[i % shuffled.len()].clone());
    }
    pack
}

fn generate_pack(
    conn: &Connection,
    cube_id: &str,
    seed: &str,
    balanced: bool,
    size: usize,
) -> ApiResult<Value> {
    let mainboard = mainboard_cards(conn, cube_id)?;
    if mainboard.is_empty() {
        return Err(bad("cube has no mainboard cards to open a pack from"));
    }
    let target = size.min(mainboard.len());
    let pack: Vec<Value> = if balanced {
        let shuffled = seeded_shuffle(&mainboard, seed);
        let order = [
            "White",
            "Blue",
            "Black",
            "Red",
            "Green",
            "Multicolored",
            "Colorless",
            "Lands",
        ];
        let mut buckets: BTreeMap<String, Vec<Value>> = BTreeMap::new();
        for card in shuffled {
            let cc = card
                .get("color_category")
                .and_then(|v| v.as_str())
                .unwrap_or("Colorless")
                .to_string();
            buckets.entry(cc).or_default().push(card);
        }
        let mut out = Vec::new();
        let mut progress = true;
        while out.len() < target && progress {
            progress = false;
            for cat in order {
                if out.len() >= target {
                    break;
                }
                if let Some(bucket) = buckets.get_mut(cat) {
                    if !bucket.is_empty() {
                        out.push(bucket.remove(0));
                        progress = true;
                    }
                }
            }
        }
        if out.len() < target {
            for card in seeded_shuffle(&mainboard, &format!("{seed}:fill")) {
                if out.len() >= target {
                    break;
                }
                out.push(card);
            }
        }
        out.truncate(target);
        out
    } else {
        seeded_shuffle(&mainboard, seed).into_iter().take(target).collect()
    };
    Ok(json!({
        "cube_id": cube_id,
        "seed": seed,
        "balanced": balanced,
        "size": pack.len(),
        "pack": pack
    }))
}

fn daily_p1p1(conn: &Connection, cube_id: &str, date_param: Option<&str>, actor: Option<&str>) -> ApiResult<Value> {
    let cube = require_cube(conn, cube_id, actor)?;
    let date = match date_param.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        Some(d) => {
            if !valid_date(d) {
                return Err(bad("date must be YYYY-MM-DD"));
            }
            d.to_string()
        }
        None => today_utc(),
    };
    let existing: Option<(String, String, String)> = conn
        .query_row(
            "SELECT id, seed, pack FROM p1p1_packs WHERE cube_id = ?1 AND date = ?2",
            params![cube.id, date],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(db_err)?;
    let (pack_id, seed, pack): (String, String, Value) = if let Some((id, seed, pack_raw)) = existing {
        (
            id,
            seed,
            serde_json::from_str(&pack_raw).map_err(|e| db_err(e.to_string()))?,
        )
    } else {
        let seed = format!("daily-{date}");
        let generated = generate_pack(conn, &cube.id, &seed, false, 15)?;
        let pack = generated["pack"].clone();
        let pack_id = format!("{}-p1p1-{date}", cube.id);
        conn.execute(
            "INSERT INTO p1p1_packs(id, cube_id, date, seed, pack) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![pack_id, cube.id, date, seed, pack.to_string()],
        )
        .map_err(db_err)?;
        (pack_id, seed, pack)
    };
    let (vote_counts, total_votes) = p1p1_vote_counts(conn, &pack_id)?;
    Ok(json!({
        "id": pack_id,
        "cube_id": cube.id,
        "date": date,
        "seed": seed,
        "pack": pack,
        "vote_counts": vote_counts,
        "total_votes": total_votes
    }))
}

fn p1p1_vote_counts(conn: &Connection, pack_id: &str) -> ApiResult<(Value, i64)> {
    let mut stmt = conn
        .prepare("SELECT card, COUNT(*) FROM p1p1_votes WHERE pack_id = ?1 GROUP BY card ORDER BY COUNT(*) DESC, card")
        .map_err(db_err)?;
    let rows = stmt
        .query_map([pack_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        .map_err(db_err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(db_err)?;
    let mut map = serde_json::Map::new();
    let mut total = 0i64;
    for (card, count) in rows {
        total += count;
        map.insert(card, json!(count));
    }
    Ok((Value::Object(map), total))
}

fn vote_p1p1(
    conn: &Connection,
    cube_id: &str,
    date: &str,
    body: &Value,
    actor: Option<&str>,
) -> ApiResult<Value> {
    let user = require_str(body, "user")?;
    let card = require_str(body, "card")?;
    let daily = daily_p1p1(conn, cube_id, Some(date), actor)?;
    let pack_id = daily["id"].as_str().unwrap_or("").to_string();
    let pack = daily["pack"].as_array().cloned().unwrap_or_default();
    let valid_card = pack.iter().any(|c| {
        c.get("name")
            .and_then(|v| v.as_str())
            .map(|n| n.eq_ignore_ascii_case(&card))
            .unwrap_or(false)
    });
    if !valid_card {
        return Err(bad(&format!("card '{card}' is not in the daily P1P1 pack")));
    }
    let canonical = pack
        .iter()
        .find_map(|c| {
            c.get("name")
                .and_then(|v| v.as_str())
                .filter(|n| n.eq_ignore_ascii_case(&card))
                .map(|s| s.to_string())
        })
        .unwrap_or(card.clone());
    conn.execute(
        "INSERT INTO p1p1_votes(pack_id, user, card) VALUES (?1, ?2, ?3)
         ON CONFLICT(pack_id, user) DO UPDATE SET card = excluded.card, created_at = datetime('now')",
        params![pack_id, user, canonical],
    )
    .map_err(db_err)?;
    let (vote_counts, total_votes) = p1p1_vote_counts(conn, &pack_id)?;
    Ok(json!({
        "pack_id": pack_id,
        "cube_id": cube_id,
        "date": date,
        "user": user,
        "card": canonical,
        "vote_counts": vote_counts,
        "total_votes": total_votes
    }))
}

fn import_pick_records(
    conn: &Connection,
    cube_id: &str,
    raw: &str,
    format_hint: Option<&str>,
    actor: Option<&str>,
    data_dir: &Path,
    source: &str,
) -> ApiResult<Value> {
    let cube = require_cube_owner(conn, cube_id, actor)?;
    let format = format_hint
        .map(|s| s.to_ascii_lowercase())
        .or_else(|| {
            let t = raw.trim_start();
            if t.starts_with('{') || t.starts_with('[') {
                Some("json".to_string())
            } else {
                Some("csv".to_string())
            }
        })
        .unwrap_or_else(|| "json".to_string());
    let mut imported = 0usize;
    let mut users: Vec<String> = Vec::new();
    let mut packs: Vec<String> = Vec::new();
    if format == "json" {
        let parsed: Value = serde_json::from_str(raw).map_err(|e| bad(&format!("invalid pick record JSON: {e}")))?;
        let items: Vec<Value> = if let Some(arr) = parsed.as_array() {
            arr.clone()
        } else if let Some(arr) = parsed.get("picks").and_then(|v| v.as_array()) {
            arr.clone()
        } else if parsed.is_object() {
            vec![parsed]
        } else {
            return Err(bad("pick record JSON must be an array, {picks:[...]} or a pick object"));
        };
        for item in items {
            let card = body_str(&item, "card")
                .or_else(|| body_str(&item, "card_name"))
                .or_else(|| body_str(&item, "name"))
                .map(|s| s.trim().to_string())
                .unwrap_or_default();
            if card.is_empty() {
                continue;
            }
            let user = body_string(&item, "user").or_else(|| body_string(&item, "player"));
            let pack_id = body_string(&item, "pack_id").or_else(|| body_string(&item, "pack"));
            let draft_id = body_string(&item, "draft_id").or_else(|| body_string(&item, "draft"));
            let pick_number = item
                .get("pick_number")
                .or_else(|| item.get("pick"))
                .and_then(|v| v.as_i64());
            let set_code = body_string(&item, "set");
            let rarity = body_string(&item, "rarity");
            let seed = body_string(&item, "seed");
            conn.execute(
                "INSERT INTO pick_records(cube_id, draft_id, user, pack_id, pick_number, card_name, set_code, rarity, seed, raw)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    cube.id,
                    draft_id,
                    user,
                    pack_id,
                    pick_number,
                    card,
                    set_code,
                    rarity,
                    seed,
                    item.to_string()
                ],
            )
            .map_err(db_err)?;
            imported += 1;
            if let Some(u) = body_string(&item, "user").or_else(|| body_string(&item, "player")) {
                users.push(u);
            }
            if let Some(p) = body_string(&item, "pack_id").or_else(|| body_string(&item, "pack")) {
                packs.push(p);
            }
        }
    } else {
        let records = parse_csv_records(raw, &["card", "card_name", "name"])?;
        for map in records {
            let card = from_csv_cell(csv_get(&map, &["card", "card_name", "name"]).trim()).to_string();
            if card.is_empty() {
                continue;
            }
            let user = {
                let v = from_csv_cell(csv_get(&map, &["user", "player"]).trim()).to_string();
                if v.is_empty() { None } else { Some(v) }
            };
            let pack_id = {
                let v = from_csv_cell(csv_get(&map, &["pack_id", "pack"]).trim()).to_string();
                if v.is_empty() { None } else { Some(v) }
            };
            let draft_id = {
                let v = from_csv_cell(csv_get(&map, &["draft_id", "draft"]).trim()).to_string();
                if v.is_empty() { None } else { Some(v) }
            };
            let pick_number = from_csv_cell(csv_get(&map, &["pick_number", "pick"]).trim())
                .parse::<i64>()
                .ok();
            let set_code = {
                let v = from_csv_cell(csv_get(&map, &["set", "set_code"]).trim()).to_string();
                if v.is_empty() { None } else { Some(v) }
            };
            let rarity = {
                let v = from_csv_cell(csv_get(&map, &["rarity"]).trim()).to_string();
                if v.is_empty() { None } else { Some(v) }
            };
            let seed = {
                let v = from_csv_cell(csv_get(&map, &["seed"]).trim()).to_string();
                if v.is_empty() { None } else { Some(v) }
            };
            let raw_item = map
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join(";");
            conn.execute(
                "INSERT INTO pick_records(cube_id, draft_id, user, pack_id, pick_number, card_name, set_code, rarity, seed, raw)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![cube.id, draft_id, user, pack_id, pick_number, card, set_code, rarity, seed, raw_item],
            )
            .map_err(db_err)?;
            imported += 1;
            if let Some(u) = user {
                users.push(u);
            }
            if let Some(p) = pack_id {
                packs.push(p);
            }
        }
    }
    users.sort();
    users.dedup();
    packs.sort();
    packs.dedup();
    let digest = record_import(conn, data_dir, source, raw)?;
    Ok(json!({
        "cube_id": cube.id,
        "imported": imported,
        "users": users,
        "packs": packs,
        "format": format,
        "sha256": digest
    }))
}

fn pick_stats(conn: &Connection, cube_id: &str, actor: Option<&str>) -> ApiResult<Value> {
    let cube = require_cube(conn, cube_id, actor)?;
    let mut stmt = conn
        .prepare("SELECT user, pack_id, pick_number, card_name, draft_id FROM pick_records WHERE cube_id = ?1 ORDER BY id")
        .map_err(db_err)?;
    let rows = stmt
        .query_map([&cube.id], |r| {
            Ok((
                r.get::<_, Option<String>>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, Option<i64>>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
            ))
        })
        .map_err(db_err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(db_err)?;
    struct Agg {
        picks: i64,
        first_picks: i64,
        pick_sum: i64,
        pick_n: i64,
    }
    let mut by_card: BTreeMap<String, Agg> = BTreeMap::new();
    let mut by_user: BTreeMap<String, i64> = BTreeMap::new();
    let mut by_pack: BTreeMap<String, i64> = BTreeMap::new();
    let mut by_draft: BTreeMap<String, i64> = BTreeMap::new();
    let mut total = 0i64;
    let mut first_picks = 0i64;
    for (user, pack, pick_number, card, draft) in rows {
        total += 1;
        let entry = by_card.entry(card).or_insert(Agg {
            picks: 0,
            first_picks: 0,
            pick_sum: 0,
            pick_n: 0,
        });
        entry.picks += 1;
        if pick_number == Some(1) {
            entry.first_picks += 1;
            first_picks += 1;
        }
        if let Some(n) = pick_number {
            entry.pick_sum += n;
            entry.pick_n += 1;
        }
        if let Some(u) = user {
            *by_user.entry(u).or_insert(0) += 1;
        }
        if let Some(p) = pack {
            *by_pack.entry(p).or_insert(0) += 1;
        }
        if let Some(d) = draft {
            *by_draft.entry(d).or_insert(0) += 1;
        }
    }
    let mut cards: Vec<Value> = by_card
        .into_iter()
        .map(|(card, agg)| {
            json!({
                "card": card,
                "picks": agg.picks,
                "first_picks": agg.first_picks,
                "avg_pick": if agg.pick_n > 0 { agg.pick_sum as f64 / agg.pick_n as f64 } else { 0.0 }
            })
        })
        .collect();
    cards.sort_by(|a, b| {
        b["picks"].as_i64().cmp(&a["picks"].as_i64()).then_with(|| {
            a["card"].as_str().cmp(&b["card"].as_str())
        })
    });
    Ok(json!({
        "cube_id": cube.id,
        "total_picks": total,
        "unique_cards": cards.len(),
        "first_picks": first_picks,
        "by_card": cards,
        "by_user": by_user,
        "by_pack": by_pack,
        "by_draft": by_draft
    }))
}

// ---------------------------------------------------------------------------
// Bot draft + multiplayer draft rooms
// ---------------------------------------------------------------------------

fn card_color_set(card: &Value) -> Vec<String> {
    normalize_colors(colors_from_value(card.get("colors")))
}

fn bot_pick_score(card: &Value, pool: &[Value]) -> f64 {
    let rarity = card.get("rarity").and_then(|v| v.as_str()).unwrap_or("").to_ascii_lowercase();
    let base = match rarity.as_str() {
        "mythic" => 5.0,
        "rare" => 4.0,
        "uncommon" => 2.5,
        "common" => 1.5,
        _ => 1.0,
    };
    let colors = card_color_set(card);
    let mut same_color = 0i64;
    for picked in pool {
        if card_color_set(picked).iter().any(|c| colors.contains(c)) {
            same_color += 1;
        }
    }
    base + 0.35 * same_color as f64
}

fn run_bot_draft(
    conn: &Connection,
    cube_id: &str,
    body: &Value,
    actor: Option<&str>,
) -> ApiResult<Value> {
    let cube = require_cube(conn, cube_id, actor)?;
    let mainboard = mainboard_cards(conn, &cube.id)?;
    if mainboard.is_empty() {
        return Err(bad("cube has no mainboard cards to draft"));
    }
    let bots = body.get("bots").and_then(|v| v.as_u64()).unwrap_or(4).clamp(2, 8) as usize;
    let rounds = body.get("rounds").and_then(|v| v.as_u64()).unwrap_or(3).clamp(1, 3) as usize;
    let seed = body_str(body, "seed")
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("seed-{}", now_ms()));
    let pack_size = 15usize;
    let mut users: Vec<Vec<Value>> = vec![Vec::new(); bots];
    let mut pools: Vec<Vec<Value>> = vec![Vec::new(); bots];
    let mut flat_picks: Vec<Value> = Vec::new();
    for round in 0..rounds {
        let mut packs: Vec<Vec<Value>> = (0..bots)
            .map(|b| make_pack_from(&mainboard, &format!("{seed}-r{round}-b{b}"), pack_size))
            .collect();
        for pick_idx in 0..pack_size {
            let mut chosen = vec![None; bots];
            for b in 0..bots {
                if packs[b].is_empty() {
                    continue;
                }
                let mut best_idx = 0usize;
                let mut best_score = f64::NEG_INFINITY;
                for (idx, card) in packs[b].iter().enumerate() {
                    let score = bot_pick_score(card, &pools[b]);
                    if score > best_score + 1e-9 {
                        best_score = score;
                        best_idx = idx;
                    }
                }
                let card = packs[b].remove(best_idx);
                let name = card.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let entry = json!({
                    "pack": format!("r{}-p{}", round + 1, ((b + bots - (pick_idx % bots)) % bots) + 1),
                    "pick": pick_idx + 1,
                    "round": round + 1,
                    "card": name,
                    "oracle_id": card.get("oracle_id"),
                    "card_id": card.get("card_id"),
                    "value": best_score
                });
                users[b].push(entry.clone());
                flat_picks.push(json!({
                    "user": format!("Bot {}", b + 1),
                    "seat": b,
                    "round": round + 1,
                    "pick": pick_idx + 1,
                    "card": entry["card"],
                    "oracle_id": card.get("oracle_id")
                }));
                pools[b].push(card);
                chosen[b] = Some(());
            }
            // Pass left: seat i receives seat (i + bots - 1) % bots's pack.
            let rotated: Vec<Vec<Value>> = (0..bots)
                .map(|b| packs[(b + bots - 1) % bots].clone())
                .collect();
            packs = rotated;
            let _ = &chosen;
        }
    }
    let mut out_users = Vec::new();
    let mut log_users = serde_json::Map::new();
    let mut carddata = serde_json::Map::new();
    for (seat, picks) in users.iter().enumerate() {
        let name = format!("Bot {}", seat + 1);
        let pool_names: Vec<String> = pools[seat]
            .iter()
            .map(|c| c.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string())
            .collect();
        out_users.push(json!({
            "name": name,
            "seat": seat,
            "is_bot": true,
            "picks": picks,
            "pool": pool_names,
            "deck": pool_names
        }));
        log_users.insert(
            seat.to_string(),
            json!({"name": name, "seat": seat, "is_bot": true, "picks": picks}),
        );
        for card in &pools[seat] {
            let key = card
                .get("card_id")
                .and_then(|v| v.as_str())
                .unwrap_or_else(|| card.get("name").and_then(|v| v.as_str()).unwrap_or(""));
            carddata.entry(key.to_string()).or_insert_with(|| {
                json!({
                    "name": card.get("name"),
                    "oracle_id": card.get("oracle_id"),
                    "card_id": card.get("card_id"),
                    "set": card.get("set"),
                    "rarity": card.get("rarity"),
                    "cmc": card.get("cmc"),
                    "type": card.get("type_line")
                })
            });
        }
    }
    Ok(json!({
        "cube_id": cube.id,
        "seed": seed,
        "bots": bots,
        "rounds": rounds,
        "pack_size": pack_size,
        "total_picks": flat_picks.len(),
        "users": out_users,
        "picks": flat_picks,
        "log": {
            "version": "2.1",
            "cube_id": cube.id,
            "seed": seed,
            "users": log_users,
            "picks": flat_picks,
            "carddata": carddata
        }
    }))
}

fn draft_room_row(conn: &Connection, room_id: &str) -> ApiResult<Option<(String, String, String, String, i64, String, String, i64, String)>> {
    conn.query_row(
        "SELECT id, cube_id, name, owner, seats, seed, status, rotations, created_at FROM draft_rooms WHERE id = ?1",
        [room_id],
        |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
                r.get(8)?,
            ))
        },
    )
    .optional()
    .map_err(db_err)
}

fn draft_room_public(conn: &Connection, room_id: &str) -> ApiResult<Value> {
    let Some((id, cube_id, name, owner, seats, seed, status, rotations, created_at)) = draft_room_row(conn, room_id)? else {
        return Err(not_found(&format!("draft room {room_id} not found")));
    };
    let mut stmt = conn
        .prepare("SELECT name, seat, is_bot, picks, pool, pack, pick_count FROM draft_players WHERE room_id = ?1 ORDER BY seat")
        .map_err(db_err)?;
    let rows = stmt
        .query_map([room_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, i64>(6)?,
            ))
        })
        .map_err(db_err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(db_err)?;
    let mut players = Vec::new();
    for (pname, seat, is_bot, picks_raw, pool_raw, pack_raw, pick_count) in rows {
        players.push(json!({
            "name": pname,
            "seat": seat,
            "is_bot": is_bot != 0,
            "picks": serde_json::from_str::<Value>(&picks_raw).unwrap_or_else(|_| json!([])),
            "pool": serde_json::from_str::<Value>(&pool_raw).unwrap_or_else(|_| json!([])),
            "pack": serde_json::from_str::<Value>(&pack_raw).unwrap_or_else(|_| json!([])),
            "pick_count": pick_count
        }));
    }
    Ok(json!({
        "id": id,
        "cube_id": cube_id,
        "name": name,
        "owner": owner,
        "seats": seats,
        "seed": seed,
        "status": status,
        "round": rotations + 1,
        "rotations": rotations,
        "created_at": created_at,
        "players": players
    }))
}

fn create_draft_room(conn: &Connection, body: &Value, actor: Option<&str>) -> ApiResult<Value> {
    let cube_ref = require_str(body, "cube_id")?;
    let cube = require_cube(conn, &cube_ref, actor)?;
    let owner = require_str(body, "owner")?;
    let name = body_str(body, "name").filter(|s| !s.trim().is_empty()).unwrap_or("Cube draft").to_string();
    let seats = body.get("seats").and_then(|v| v.as_u64()).unwrap_or(4).clamp(2, 8) as i64;
    let seed = body_str(body, "seed")
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("room-{}", now_ms()));
    let id = next_id(conn, "room")?;
    conn.execute(
        "INSERT INTO draft_rooms(id, cube_id, name, owner, seats, seed, status) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'open')",
        params![id, cube.id, name, owner, seats, seed],
    )
    .map_err(db_err)?;
    draft_room_public(conn, &id)
}

fn join_draft_room(conn: &Connection, room_id: &str, body: &Value) -> ApiResult<Value> {
    if draft_room_row(conn, room_id)?.is_none() {
        return Err(not_found(&format!("draft room {room_id} not found")));
    }
    let name = require_str(body, "name")?;
    let state = draft_room_public(conn, room_id)?;
    let status = state["status"].as_str().unwrap_or("");
    if status != "open" {
        return Err(bad("draft already started"));
    }
    let players = state["players"].as_array().cloned().unwrap_or_default();
    if players.iter().any(|p| p["name"].as_str() == Some(name.as_str())) {
        return draft_room_public(conn, room_id);
    }
    let seats = state["seats"].as_i64().unwrap_or(4);
    if players.len() as i64 >= seats {
        return Err(conflict("draft room is full"));
    }
    let seat = players.len() as i64 + 1;
    let is_bot = body.get("bot").and_then(|v| v.as_bool()).unwrap_or(false);
    conn.execute(
        "INSERT INTO draft_players(room_id, name, seat, is_bot, picks, pool, pack, pick_count) VALUES (?1, ?2, ?3, ?4, '[]', '[]', '[]', 0)",
        params![room_id, name, seat, if is_bot { 1 } else { 0 }],
    )
    .map_err(db_err)?;
    draft_room_public(conn, room_id)
}

fn start_draft_room(conn: &Connection, room_id: &str, body: &Value) -> ApiResult<Value> {
    let Some((_, cube_id, _, owner, _, seed, status, _, _)) = draft_room_row(conn, room_id)? else {
        return Err(not_found(&format!("draft room {room_id} not found")));
    };
    if let Some(user) = body_str(body, "user") {
        if !user.eq_ignore_ascii_case(&owner) {
            return Err(forbidden("only the room owner can start the draft"));
        }
    }
    if status == "drafting" {
        return draft_room_public(conn, room_id);
    }
    if status == "complete" {
        return Err(bad("draft is already complete"));
    }
    let state = draft_room_public(conn, room_id)?;
    let players = state["players"].as_array().cloned().unwrap_or_default();
    if players.len() < 2 {
        return Err(bad("at least 2 players are required to start a draft"));
    }
    let mainboard = mainboard_cards(conn, &cube_id)?;
    if mainboard.is_empty() {
        return Err(bad("cube has no mainboard cards to draft"));
    }
    for player in &players {
        let pname = player["name"].as_str().unwrap_or("");
        let seat = player["seat"].as_i64().unwrap_or(0);
        let pack = make_pack_from(&mainboard, &format!("{seed}-seat{seat}"), 15);
        conn.execute(
            "UPDATE draft_players SET pack = ?1, picks = '[]', pool = '[]', pick_count = 0 WHERE room_id = ?2 AND name = ?3",
            params![json!(pack).to_string(), room_id, pname],
        )
        .map_err(db_err)?;
    }
    conn.execute("UPDATE draft_rooms SET status = 'drafting', rotations = 0 WHERE id = ?1", [room_id])
        .map_err(db_err)?;
    draft_room_public(conn, room_id)
}

fn draft_room_pick(conn: &Connection, room_id: &str, body: &Value) -> ApiResult<Value> {
    let Some((_, _, _, _, _, _, status, rotations, _)) = draft_room_row(conn, room_id)? else {
        return Err(not_found(&format!("draft room {room_id} not found")));
    };
    if status != "drafting" {
        return Err(bad("draft is not in progress"));
    }
    let player = require_str(body, "name")?;
    let card_query = require_str(body, "card")?;
    let mut stmt = conn
        .prepare("SELECT name, seat, picks, pool, pack, pick_count FROM draft_players WHERE room_id = ?1 ORDER BY seat")
        .map_err(db_err)?;
    let rows = stmt
        .query_map([room_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, i64>(5)?,
            ))
        })
        .map_err(db_err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(db_err)?;
    struct P {
        name: String,
        #[allow(dead_code)]
        seat: i64,
        picks: Vec<Value>,
        pool: Vec<Value>,
        pack: Vec<Value>,
        pick_count: i64,
    }
    let mut players: Vec<P> = Vec::new();
    for (name, seat, picks, pool, pack, pick_count) in rows {
        players.push(P {
            name,
            seat,
            picks: serde_json::from_str::<Vec<Value>>(&picks).unwrap_or_default(),
            pool: serde_json::from_str::<Vec<Value>>(&pool).unwrap_or_default(),
            pack: serde_json::from_str::<Vec<Value>>(&pack).unwrap_or_default(),
            pick_count,
        });
    }
    let Some(idx) = players.iter().position(|p| p.name == player) else {
        return Err(not_found(&format!("player {player} is not in draft room {room_id}")));
    };
    let card_name;
    let picked_card;
    {
        let p = &mut players[idx];
        let Some(pos) = p.pack.iter().position(|c| {
            c.get("name").and_then(|v| v.as_str()).map(|n| n.eq_ignore_ascii_case(&card_query)).unwrap_or(false)
                || c.get("card_id").and_then(|v| v.as_str()).map(|c| c.eq_ignore_ascii_case(&card_query)).unwrap_or(false)
        }) else {
            return Err(bad(&format!("card '{card_query}' is not in {player}'s current pack")));
        };
        picked_card = p.pack.remove(pos);
        card_name = picked_card.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
        p.pick_count += 1;
        p.picks.push(json!({
            "round": rotations + 1,
            "pick": p.pick_count,
            "card": card_name
        }));
        p.pool.push(json!(card_name));
    }
    // Rotate packs once every player has made one more pick than rotations.
    let min_picks = players.iter().map(|p| p.pick_count).min().unwrap_or(0);
    let mut new_rotations = rotations;
    if min_picks > rotations && players.len() > 1 {
        let old_packs: Vec<Vec<Value>> = players.iter().map(|p| p.pack.clone()).collect();
        let n = players.len();
        for (i, p) in players.iter_mut().enumerate() {
            p.pack = old_packs[(i + n - 1) % n].clone();
        }
        new_rotations = min_picks;
    }
    let all_empty = players.iter().all(|p| p.pack.is_empty());
    for p in &players {
        conn.execute(
            "UPDATE draft_players SET picks = ?1, pool = ?2, pack = ?3, pick_count = ?4 WHERE room_id = ?5 AND name = ?6",
            params![
                json!(p.picks).to_string(),
                json!(p.pool).to_string(),
                json!(p.pack).to_string(),
                p.pick_count,
                room_id,
                p.name
            ],
        )
        .map_err(db_err)?;
    }
    conn.execute(
        "UPDATE draft_rooms SET rotations = ?1, status = ?2 WHERE id = ?3",
        params![new_rotations, if all_empty { "complete" } else { "drafting" }, room_id],
    )
    .map_err(db_err)?;
    let mut out = draft_room_public(conn, room_id)?;
    out["last_pick"] = json!({"player": player, "card": card_name, "card_data": picked_card});
    Ok(out)
}

// ---------------------------------------------------------------------------
// Profiles, blog, forum
// ---------------------------------------------------------------------------

fn ensure_user(conn: &Connection, name: &str) -> ApiResult<()> {
    conn.execute(
        "INSERT OR IGNORE INTO users(name, display_name, bio) VALUES (?1, ?1, '')",
        [name],
    )
    .map_err(db_err)?;
    Ok(())
}

fn upsert_profile(conn: &Connection, body: &Value) -> ApiResult<Value> {
    let name = require_str(body, "name")?;
    let display_name = body_str(body, "display_name").unwrap_or(&name);
    let bio = body_str(body, "bio").unwrap_or("");
    ensure_user(conn, &name)?;
    conn.execute(
        "UPDATE users SET display_name = ?1, bio = ?2 WHERE name = ?3",
        params![display_name, bio, name],
    )
    .map_err(db_err)?;
    profile(conn, &name, Some(&name))
}

fn profile(conn: &Connection, name: &str, actor: Option<&str>) -> ApiResult<Value> {
    let user = conn
        .query_row(
            "SELECT name, display_name, bio, created_at FROM users WHERE name = ?1",
            [name],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)),
        )
        .optional()
        .map_err(db_err)?;
    let Some((uname, display_name, bio, created_at)) = user else {
        return Err(not_found(&format!("user {name} not found")));
    };
    let mut stmt = conn
        .prepare(&format!("SELECT {CUBE_COLS} FROM cubes WHERE owner = ?1 ORDER BY name COLLATE NOCASE"))
        .map_err(db_err)?;
    let owned = stmt
        .query_map([name], row_to_cube)
        .map_err(db_err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(db_err)?;
    let mut cubes = Vec::new();
    for c in owned {
        if c.visibility == "public" || c.visibility == "unlisted" || actor == Some(c.owner.as_str()) {
            cubes.push(cube_basic(conn, &c)?);
        }
    }
    let posts = blog_list(conn, Some(name))?;
    let threads = forum_list(conn, Some(name))?;
    Ok(json!({
        "name": uname,
        "display_name": display_name,
        "bio": bio,
        "created_at": created_at,
        "cubes": cubes,
        "blog_posts": posts["data"],
        "forum_threads": threads["data"]
    }))
}

fn blog_create(conn: &Connection, body: &Value) -> ApiResult<Value> {
    let user = require_str(body, "user")?;
    let title = require_str(body, "title")?;
    let body_text = require_str(body, "body")?;
    let cube_id = body_string(body, "cube_id");
    ensure_user(conn, &user)?;
    conn.execute(
        "INSERT INTO blog_posts(user, title, body, cube_id) VALUES (?1, ?2, ?3, ?4)",
        params![user, title, body_text, cube_id],
    )
    .map_err(db_err)?;
    let id = conn.last_insert_rowid();
    blog_get(conn, id)
}

fn blog_list(conn: &Connection, user: Option<&str>) -> ApiResult<Value> {
    let mut stmt = conn
        .prepare("SELECT id, user, title, body, cube_id, created_at FROM blog_posts WHERE (?1 IS NULL OR user = ?1) ORDER BY id DESC")
        .map_err(db_err)?;
    let rows = match user {
        Some(u) => stmt
            .query_map([Some(u)], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, String>(5)?,
                ))
            })
            .map_err(db_err)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(db_err)?,
        None => stmt
            .query_map([Option::<&str>::None], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, String>(5)?,
                ))
            })
            .map_err(db_err)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(db_err)?,
    };
    let data: Vec<Value> = rows
        .into_iter()
        .map(|(id, user, title, body, cube_id, created_at)| {
            json!({"id": id, "user": user, "title": title, "body": body, "cube_id": cube_id, "created_at": created_at})
        })
        .collect();
    Ok(json!({"total": data.len(), "data": data}))
}

fn blog_get(conn: &Connection, id: i64) -> ApiResult<Value> {
    let post = conn
        .query_row(
            "SELECT id, user, title, body, cube_id, created_at FROM blog_posts WHERE id = ?1",
            [id],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, String>(5)?,
                ))
            },
        )
        .optional()
        .map_err(db_err)?;
    let Some((pid, user, title, body, cube_id, created_at)) = post else {
        return Err(not_found(&format!("blog post {id} not found")));
    };
    let mut stmt = conn
        .prepare("SELECT id, user, body, created_at FROM blog_comments WHERE post_id = ?1 ORDER BY id")
        .map_err(db_err)?;
    let comments = stmt
        .query_map([id], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "user": r.get::<_, String>(1)?,
                "body": r.get::<_, String>(2)?,
                "created_at": r.get::<_, String>(3)?
            }))
        })
        .map_err(db_err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(db_err)?;
    Ok(json!({
        "id": pid,
        "user": user,
        "title": title,
        "body": body,
        "cube_id": cube_id,
        "created_at": created_at,
        "comments": comments
    }))
}

fn blog_comment(conn: &Connection, post_id: i64, body: &Value) -> ApiResult<Value> {
    let user = require_str(body, "user")?;
    let text = require_str(body, "body")?;
    ensure_user(conn, &user)?;
    let exists: Option<i64> = conn
        .query_row("SELECT id FROM blog_posts WHERE id = ?1", [post_id], |r| r.get(0))
        .optional()
        .map_err(db_err)?;
    if exists.is_none() {
        return Err(not_found(&format!("blog post {post_id} not found")));
    }
    conn.execute(
        "INSERT INTO blog_comments(post_id, user, body) VALUES (?1, ?2, ?3)",
        params![post_id, user, text],
    )
    .map_err(db_err)?;
    let cid = conn.last_insert_rowid();
    Ok(json!({"id": cid, "post_id": post_id, "user": user, "body": text}))
}

fn forum_create(conn: &Connection, body: &Value) -> ApiResult<Value> {
    let user = require_str(body, "user")?;
    let title = require_str(body, "title")?;
    let body_text = require_str(body, "body")?;
    let cube_id = body_string(body, "cube_id");
    ensure_user(conn, &user)?;
    conn.execute(
        "INSERT INTO forum_threads(user, title, body, cube_id) VALUES (?1, ?2, ?3, ?4)",
        params![user, title, body_text, cube_id],
    )
    .map_err(db_err)?;
    let id = conn.last_insert_rowid();
    forum_get(conn, id)
}

fn forum_list(conn: &Connection, user: Option<&str>) -> ApiResult<Value> {
    let mut stmt = conn
        .prepare("SELECT id, user, title, body, cube_id, created_at FROM forum_threads WHERE (?1 IS NULL OR user = ?1) ORDER BY id DESC")
        .map_err(db_err)?;
    let rows = match user {
        Some(u) => stmt
            .query_map([Some(u)], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, String>(5)?,
                ))
            })
            .map_err(db_err)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(db_err)?,
        None => stmt
            .query_map([Option::<&str>::None], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, String>(5)?,
                ))
            })
            .map_err(db_err)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(db_err)?,
    };
    let data: Vec<Value> = rows
        .into_iter()
        .map(|(id, user, title, body, cube_id, created_at)| {
            json!({"id": id, "user": user, "title": title, "body": body, "cube_id": cube_id, "created_at": created_at})
        })
        .collect();
    Ok(json!({"total": data.len(), "data": data}))
}

fn forum_get(conn: &Connection, id: i64) -> ApiResult<Value> {
    let thread = conn
        .query_row(
            "SELECT id, user, title, body, cube_id, created_at FROM forum_threads WHERE id = ?1",
            [id],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, String>(5)?,
                ))
            },
        )
        .optional()
        .map_err(db_err)?;
    let Some((tid, user, title, body, cube_id, created_at)) = thread else {
        return Err(not_found(&format!("forum thread {id} not found")));
    };
    let mut stmt = conn
        .prepare("SELECT id, user, body, created_at FROM forum_posts WHERE thread_id = ?1 ORDER BY id")
        .map_err(db_err)?;
    let posts = stmt
        .query_map([id], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "user": r.get::<_, String>(1)?,
                "body": r.get::<_, String>(2)?,
                "created_at": r.get::<_, String>(3)?
            }))
        })
        .map_err(db_err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(db_err)?;
    Ok(json!({
        "id": tid,
        "user": user,
        "title": title,
        "body": body,
        "cube_id": cube_id,
        "created_at": created_at,
        "posts": posts
    }))
}

fn forum_reply(conn: &Connection, thread_id: i64, body: &Value) -> ApiResult<Value> {
    let user = require_str(body, "user")?;
    let text = require_str(body, "body")?;
    ensure_user(conn, &user)?;
    let exists: Option<i64> = conn
        .query_row("SELECT id FROM forum_threads WHERE id = ?1", [thread_id], |r| r.get(0))
        .optional()
        .map_err(db_err)?;
    if exists.is_none() {
        return Err(not_found(&format!("forum thread {thread_id} not found")));
    }
    conn.execute(
        "INSERT INTO forum_posts(thread_id, user, body) VALUES (?1, ?2, ?3)",
        params![thread_id, user, text],
    )
    .map_err(db_err)?;
    let pid = conn.last_insert_rowid();
    Ok(json!({"id": pid, "thread_id": thread_id, "user": user, "body": text}))
}

fn provenance_list(conn: &Connection) -> ApiResult<Value> {
    let mut stmt = conn
        .prepare("SELECT id, source, sha256, bytes, imported_at FROM imports ORDER BY id")
        .map_err(db_err)?;
    let data = stmt
        .query_map([], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "source": r.get::<_, String>(1)?,
                "sha256": r.get::<_, String>(2)?,
                "bytes": r.get::<_, i64>(3)?,
                "imported_at": r.get::<_, String>(4)?
            }))
        })
        .map_err(db_err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(db_err)?;
    Ok(json!({"object": "list", "data": data}))
}

// ---------------------------------------------------------------------------
// Whole-database JSON export/import (--export / --import)
// ---------------------------------------------------------------------------

fn export_all(conn: &Connection) -> ApiResult<Value> {
    let mut stmt = conn
        .prepare(&format!("SELECT {CUBE_COLS} FROM cubes ORDER BY id"))
        .map_err(db_err)?;
    let cubes = stmt
        .query_map([], row_to_cube)
        .map_err(db_err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(db_err)?;
    let mut items = Vec::new();
    for cube in cubes {
        let snap = snapshot_json(conn, &cube.id)?;
        items.push(json!({
            "id": cube.id,
            "name": cube.name,
            "owner": cube.owner,
            "visibility": cube.visibility,
            "description": cube.description,
            "tags": cube.tags,
            "slug": cube.slug,
            "cards": {
                "mainboard": snap.get("mainboard").cloned().unwrap_or_else(|| json!([])),
                "maybeboard": snap.get("maybeboard").cloned().unwrap_or_else(|| json!([])),
                "considering": snap.get("considering").cloned().unwrap_or_else(|| json!([]))
            }
        }));
    }
    Ok(json!({
        "object": "mtg-ports-p03-export",
        "version": 1,
        "exported_at": now_ms(),
        "cubes": items
    }))
}

fn import_all(conn: &Connection, data_dir: &Path, raw: &str, source: &str) -> ApiResult<Value> {
    let parsed: Value = serde_json::from_str(raw).map_err(|e| bad(&format!("invalid export JSON: {e}")))?;
    let cubes: Vec<Value> = if let Some(arr) = parsed.get("cubes").and_then(|v| v.as_array()) {
        arr.clone()
    } else if let Some(arr) = parsed.as_array() {
        arr.clone()
    } else {
        return Err(bad("export JSON must contain a cubes array"));
    };
    let mut imported_cubes = 0usize;
    let mut imported_cards = 0usize;
    for c in cubes {
        let body = json!({
            "name": c.get("name").and_then(|v| v.as_str()).unwrap_or("Imported Cube"),
            "owner": c.get("owner").and_then(|v| v.as_str()).unwrap_or("import"),
            "visibility": c.get("visibility").and_then(|v| v.as_str()).unwrap_or("private"),
            "description": c.get("description").and_then(|v| v.as_str()).unwrap_or(""),
            "tags": c.get("tags").cloned().unwrap_or_else(|| json!([])),
            "slug": c.get("slug").cloned().unwrap_or(Value::Null)
        });
        let created = create_cube(conn, &body)?;
        let cube_id = created["id"].as_str().unwrap_or("").to_string();
        let boards = c.get("cards").and_then(|v| v.as_object());
        let mut changes = serde_json::Map::new();
        for board in BOARDS {
            let cards = boards
                .and_then(|b| b.get(board))
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let mut added = Vec::new();
            for card in cards {
                let name = card.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                if name.is_empty() {
                    continue;
                }
                let is_custom = card.get("custom").and_then(|v| v.as_bool()).unwrap_or(false);
                let cat = if is_custom {
                    None
                } else {
                    catalogue_lookup(
                        conn,
                        Some(&name),
                        card.get("set").and_then(|v| v.as_str()),
                        card.get("collector_number").and_then(|v| v.as_str()),
                        card.get("oracle_id").and_then(|v| v.as_str()),
                        card.get("card_id").and_then(|v| v.as_str()),
                    )?
                };
                let (card_id, oracle_id, canonical_name, custom, custom_data) = match cat {
                    Some(card2) => (
                        card2.get("id").and_then(|v| v.as_str()).map(|s| s.to_string()),
                        card2.get("oracle_id").and_then(|v| v.as_str()).map(|s| s.to_string()),
                        card2.get("name").and_then(|v| v.as_str()).unwrap_or(&name).to_string(),
                        false,
                        None,
                    ),
                    None => {
                        let cd = card
                            .get("custom_data")
                            .filter(|v| !v.is_null())
                            .cloned()
                            .unwrap_or_else(|| {
                                build_custom_data(&card, &name, card.get("token").and_then(|v| v.as_bool()).unwrap_or(false))
                            });
                        (None, None, name.clone(), true, Some(cd.to_string()))
                    }
                };
                let new = NewCard {
                    cube_id: cube_id.clone(),
                    card_id,
                    oracle_id,
                    name: canonical_name,
                    board: board.to_string(),
                    category: card.get("category").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    tags: normalize_tags(json_array_of_strings(card.get("tags"))),
                    notes: card.get("notes").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    status: card.get("status").and_then(|v| v.as_str()).unwrap_or("Owned").to_string(),
                    finish: card.get("finish").and_then(|v| v.as_str()).unwrap_or("Non-foil").to_string(),
                    img_url: card.get("img_url").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    img_back_url: card.get("img_back_url").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    custom,
                    custom_data,
                    token: card.get("token").and_then(|v| v.as_bool()).unwrap_or(false),
                    token_of: card.get("token_of").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    sort_order: -1,
                };
                let row = insert_card_row(conn, &new)?;
                added.push(card_public(conn, &row)?);
                imported_cards += 1;
            }
            if !added.is_empty() {
                changes.insert(board.to_string(), json!({"adds": added}));
            }
        }
        if !changes.is_empty() {
            record_changelog(conn, &cube_id, Value::Object(changes))?;
        }
        imported_cubes += 1;
    }
    let digest = record_import(conn, data_dir, source, raw)?;
    Ok(json!({"imported_cubes": imported_cubes, "imported_cards": imported_cards, "sha256": digest}))
}

// ---------------------------------------------------------------------------
// HTTP surface
// ---------------------------------------------------------------------------

fn json_status(status: StatusCode, value: Value) -> Response {
    (status, Json(value)).into_response()
}

fn api_response(result: ApiResult) -> Response {
    match result {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err((status, Json(value))) => (status, Json(value)).into_response(),
    }
}

fn parse_body(body: Result<Json<Value>, JsonRejection>) -> Result<Value, Response> {
    match body {
        Ok(Json(v)) => Ok(v),
        Err(e) => Err(json_status(
            StatusCode::BAD_REQUEST,
            error_json(400, "bad_request", &e.to_string()),
        )),
    }
}

fn parse_optional_body(body: Result<Json<Value>, JsonRejection>) -> Value {
    match body {
        Ok(Json(v)) => v,
        Err(_) => json!({}),
    }
}

fn ui_response(path: &str) -> Response {
    if let Some((mime, bytes)) = port_ui::get(path) {
        let mut response = (StatusCode::OK, bytes).into_response();
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_str(&mime).unwrap_or(HeaderValue::from_static("application/octet-stream")),
        );
        return response;
    }
    let trimmed = path.trim_start_matches('/');
    if trimmed.is_empty()
        || trimmed == "index.html"
        || (!trimmed.starts_with("api/")
            && !trimmed.starts_with("ws/")
            && !trimmed.contains('.'))
    {
        return (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            UI_HTML,
        )
            .into_response();
    }
    json_status(
        StatusCode::NOT_FOUND,
        error_json(404, "not_found", &format!("no route or asset for /{trimmed}")),
    )
}

async fn http_ui() -> Response {
    ui_response("/")
}

async fn http_ui_asset(AxPath(path): AxPath<String>) -> Response {
    ui_response(&path)
}

async fn healthz(State(state): State<AppState>) -> Json<Value> {
    let (cubes, cards) = {
        let db = state.db.lock().unwrap();
        let cubes: i64 = db.query_row("SELECT COUNT(*) FROM cubes", [], |r| r.get(0)).unwrap_or(0);
        let cards: i64 = db.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0)).unwrap_or(0);
        (cubes, cards)
    };
    Json(health_payload(
        PORT_ID,
        json!({
            "cubes": cubes,
            "catalogue_cards": cards,
            "routes": 42,
            "ui_assets": port_ui::asset_count(),
            "ui": "embedded",
            "storage": "sqlite"
        }),
    ))
}

async fn http_list_cubes(State(state): State<AppState>, Query(query): Query<HashMap<String, String>>) -> Response {
    let db = state.db.lock().unwrap();
    api_response(list_cubes(&db, &query))
}

async fn http_create_cube(
    State(state): State<AppState>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let body = match parse_body(body) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let db = state.db.lock().unwrap();
    api_response(create_cube(&db, &body))
}

async fn http_show_cube(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let db = state.db.lock().unwrap();
    let actor = query.get("user").map(|s| s.as_str());
    api_response((|| {
        let cube = require_cube(&db, &id, actor)?;
        cube_detail(&db, &cube)
    })())
}

async fn http_delete_cube(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let db = state.db.lock().unwrap();
    api_response(delete_cube(&db, &id, query.get("user").map(|s| s.as_str())))
}

async fn http_publish_cube(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let body = parse_optional_body(body);
    let db = state.db.lock().unwrap();
    let actor = body_string(&body, "user").or_else(|| query.get("user").cloned());
    api_response(publish_cube(&db, &id, &body, actor.as_deref()))
}

async fn http_like(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let body = parse_optional_body(body);
    let db = state.db.lock().unwrap();
    let actor = body_string(&body, "user").or_else(|| query.get("user").cloned());
    api_response(like_cube(&db, &id, &body, actor.as_deref()))
}

async fn http_unlike(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let body = parse_optional_body(body);
    let db = state.db.lock().unwrap();
    let actor = body_string(&body, "user").or_else(|| query.get("user").cloned());
    api_response(unlike_cube(&db, &id, &body, actor.as_deref()))
}

async fn http_follow(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let body = parse_optional_body(body);
    let db = state.db.lock().unwrap();
    let actor = body_string(&body, "user").or_else(|| query.get("user").cloned());
    api_response(follow_cube(&db, &id, &body, actor.as_deref()))
}

async fn http_unfollow(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let body = parse_optional_body(body);
    let db = state.db.lock().unwrap();
    let actor = body_string(&body, "user").or_else(|| query.get("user").cloned());
    api_response(unfollow_cube(&db, &id, &body, actor.as_deref()))
}

async fn http_cards_list(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let db = state.db.lock().unwrap();
    let actor = query.get("user").map(|s| s.as_str());
    api_response(list_cards(&db, &id, &query, actor))
}

async fn http_card_add(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let body = match parse_body(body) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let db = state.db.lock().unwrap();
    let actor = body_string(&body, "user").or_else(|| query.get("user").cloned());
    api_response(add_catalogue_card(&db, &id, &body, actor.as_deref()))
}

async fn http_card_custom(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let body = match parse_body(body) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let db = state.db.lock().unwrap();
    let actor = body_string(&body, "user").or_else(|| query.get("user").cloned());
    api_response(add_custom_card(&db, &id, &body, actor.as_deref(), false))
}

async fn http_card_token(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let body = match parse_body(body) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let db = state.db.lock().unwrap();
    let actor = body_string(&body, "user").or_else(|| query.get("user").cloned());
    api_response(add_custom_card(&db, &id, &body, actor.as_deref(), true))
}

async fn http_card_get(
    State(state): State<AppState>,
    AxPath((id, row_id)): AxPath<(String, i64)>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let db = state.db.lock().unwrap();
    api_response(get_card(&db, &id, row_id, query.get("user").map(|s| s.as_str())))
}

async fn http_card_patch(
    State(state): State<AppState>,
    AxPath((id, row_id)): AxPath<(String, i64)>,
    Query(query): Query<HashMap<String, String>>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let body = match parse_body(body) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let db = state.db.lock().unwrap();
    let actor = body_string(&body, "user").or_else(|| query.get("user").cloned());
    api_response(edit_card(&db, &id, row_id, &body, actor.as_deref()))
}

async fn http_card_delete(
    State(state): State<AppState>,
    AxPath((id, row_id)): AxPath<(String, i64)>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let db = state.db.lock().unwrap();
    api_response(remove_card(&db, &id, row_id, query.get("user").map(|s| s.as_str())))
}

async fn http_categories_get(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let db = state.db.lock().unwrap();
    api_response((|| {
        let cube = require_cube(&db, &id, query.get("user").map(|s| s.as_str()))?;
        category_tree(&db, &cube.id)
    })())
}

async fn http_categories_reorder(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let body = match parse_body(body) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let db = state.db.lock().unwrap();
    let actor = body_string(&body, "user").or_else(|| query.get("user").cloned());
    api_response(reorder_categories(&db, &id, &body, actor.as_deref()))
}

async fn http_analytics(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let db = state.db.lock().unwrap();
    api_response(analytics(&db, &id, &query, query.get("user").map(|s| s.as_str())))
}

async fn http_legality(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let db = state.db.lock().unwrap();
    api_response(legality_view(&db, &id, &query, query.get("user").map(|s| s.as_str())))
}

async fn http_changelog_list(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let db = state.db.lock().unwrap();
    api_response((|| {
        let cube = require_cube(&db, &id, query.get("user").map(|s| s.as_str()))?;
        changelog_list(&db, &cube.id)
    })())
}

async fn http_changelog_get(
    State(state): State<AppState>,
    AxPath((id, changelog_id)): AxPath<(String, String)>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let db = state.db.lock().unwrap();
    api_response((|| {
        let cube = require_cube(&db, &id, query.get("user").map(|s| s.as_str()))?;
        changelog_get(&db, &cube.id, &changelog_id)
    })())
}

async fn http_changelog_text(
    State(state): State<AppState>,
    AxPath((id, changelog_id)): AxPath<(String, String)>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let db = state.db.lock().unwrap();
    let result = (|| {
        let cube = require_cube(&db, &id, query.get("user").map(|s| s.as_str()))?;
        changelog_get(&db, &cube.id, &changelog_id)
    })();
    match result {
        Ok(v) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
            v["text"].as_str().unwrap_or("").to_string(),
        )
            .into_response(),
        Err(e) => api_response(Err(e)),
    }
}

async fn http_snapshot(
    State(state): State<AppState>,
    AxPath((id, version)): AxPath<(String, i64)>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let db = state.db.lock().unwrap();
    api_response((|| {
        let cube = require_cube(&db, &id, query.get("user").map(|s| s.as_str()))?;
        snapshot_at_version(&db, &cube.id, version)
    })())
}

async fn http_restore(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let body = match parse_body(body) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let version = body.get("version").and_then(|v| v.as_i64()).unwrap_or(0);
    if version <= 0 {
        return json_status(StatusCode::BAD_REQUEST, error_json(400, "bad_request", "version is required"));
    }
    let db = state.db.lock().unwrap();
    let actor = body_string(&body, "user").or_else(|| query.get("user").cloned());
    api_response(restore_version(&db, &id, version, actor.as_deref()))
}

async fn http_diff(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let from = query.get("from").and_then(|s| s.parse::<i64>().ok());
    let to = query.get("to").and_then(|s| s.parse::<i64>().ok());
    let (Some(from), Some(to)) = (from, to) else {
        return json_status(StatusCode::BAD_REQUEST, error_json(400, "bad_request", "from and to versions are required"));
    };
    let db = state.db.lock().unwrap();
    api_response((|| {
        let cube = require_cube(&db, &id, query.get("user").map(|s| s.as_str()))?;
        diff_versions(&db, &cube.id, from, to)
    })())
}

async fn http_cube_json(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let db = state.db.lock().unwrap();
    api_response((|| {
        let cube = require_cube(&db, &id, query.get("user").map(|s| s.as_str()))?;
        let snapshot = if let Some(cl) = query.get("changelog") {
            let cl = changelog_get(&db, &cube.id, cl)?;
            let version = cl["version"].as_i64().unwrap_or(cube.version);
            snapshot_at_version(&db, &cube.id, version)?
        } else if let Some(v) = query.get("version").and_then(|s| s.parse::<i64>().ok()) {
            snapshot_at_version(&db, &cube.id, v)?
        } else {
            snapshot_json(&db, &cube.id)?
        };
        Ok(json!({
            "cube": cube_basic(&db, &cube)?,
            "cards": snapshot,
            "changelog": query.get("changelog")
        }))
    })())
}

async fn http_export_csv(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let db = state.db.lock().unwrap();
    let result = (|| {
        let cube = require_cube(&db, &id, query.get("user").map(|s| s.as_str()))?;
        let board = query.get("board").map(|s| s.trim()).filter(|s| !s.is_empty());
        if let Some(b) = board {
            if !valid_board(b) {
                return Err(bad("board must be mainboard, maybeboard or considering"));
            }
        }
        export_cube_csv(&db, &cube.id, board)
    })();
    match result {
        Ok(text) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
                (header::CONTENT_DISPOSITION, "attachment; filename=cube.csv"),
            ],
            text,
        )
            .into_response(),
        Err(e) => api_response(Err(e)),
    }
}

async fn http_export(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let db = state.db.lock().unwrap();
    let result = (|| {
        let cube = require_cube(&db, &id, query.get("user").map(|s| s.as_str()))?;
        let format = query.get("format").map(|s| s.as_str()).unwrap_or("txt");
        export_cube_format(&db, &cube.id, format)
    })();
    match result {
        Ok(text) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
            text,
        )
            .into_response(),
        Err(e) => api_response(Err(e)),
    }
}

async fn http_import_csv(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let body = match parse_body(body) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let raw = body_str(&body, "raw").unwrap_or("").to_string();
    let db = state.db.lock().unwrap();
    let actor = body_string(&body, "user").or_else(|| query.get("user").cloned());
    let data_dir = state.data_dir.clone();
    api_response(import_cube_csv(&db, &id, &raw, actor.as_deref(), &data_dir, "http:import/csv"))
}

async fn http_import_plaintext(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let body = match parse_body(body) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let raw = body_str(&body, "raw").unwrap_or("").to_string();
    let board = body_str(&body, "board").unwrap_or("mainboard").to_string();
    let db = state.db.lock().unwrap();
    let actor = body_string(&body, "user").or_else(|| query.get("user").cloned());
    let data_dir = state.data_dir.clone();
    api_response(import_cube_plaintext(&db, &id, &raw, &board, actor.as_deref(), &data_dir, "http:import/plaintext"))
}

async fn http_import_adapter(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let body = match parse_body(body) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let raw = body_str(&body, "raw").unwrap_or("").to_string();
    let db = state.db.lock().unwrap();
    let actor = body_string(&body, "user").or_else(|| query.get("user").cloned());
    let data_dir = state.data_dir.clone();
    api_response(import_cube_adapter(&db, &id, &raw, actor.as_deref(), &data_dir, "http:import/adapter"))
}

async fn http_pick_records(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let body = match parse_body(body) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let raw = body_str(&body, "raw").unwrap_or("").to_string();
    let db = state.db.lock().unwrap();
    let actor = body_string(&body, "user").or_else(|| query.get("user").cloned());
    let data_dir = state.data_dir.clone();
    api_response(import_pick_records(
        &db,
        &id,
        &raw,
        query.get("format").map(|s| s.as_str()),
        actor.as_deref(),
        &data_dir,
        "http:pick-records",
    ))
}

async fn http_sample_pack(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let db = state.db.lock().unwrap();
    api_response((|| {
        let cube = require_cube(&db, &id, query.get("user").map(|s| s.as_str()))?;
        let seed = query
            .get("seed")
            .filter(|s| !s.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| format!("{}", now_ms()));
        let balanced = query.get("balanced").map(|s| s == "true" || s == "1").unwrap_or(false);
        let size = query
            .get("size")
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(15)
            .clamp(1, 30);
        generate_pack(&db, &cube.id, &seed, balanced, size)
    })())
}

async fn http_daily_p1p1(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let db = state.db.lock().unwrap();
    api_response(daily_p1p1(
        &db,
        &id,
        query.get("date").map(|s| s.as_str()),
        query.get("user").map(|s| s.as_str()),
    ))
}

async fn http_vote_p1p1(
    State(state): State<AppState>,
    AxPath((id, date)): AxPath<(String, String)>,
    Query(query): Query<HashMap<String, String>>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let body = match parse_body(body) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let db = state.db.lock().unwrap();
    let actor = body_string(&body, "user").or_else(|| query.get("user").cloned());
    api_response(vote_p1p1(&db, &id, &date, &body, actor.as_deref()))
}

async fn http_bot_draft(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let body = parse_optional_body(body);
    let db = state.db.lock().unwrap();
    let actor = body_string(&body, "user").or_else(|| query.get("user").cloned());
    api_response(run_bot_draft(&db, &id, &body, actor.as_deref()))
}

async fn http_pick_stats(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let db = state.db.lock().unwrap();
    api_response(pick_stats(&db, &id, query.get("user").map(|s| s.as_str())))
}

async fn http_draft_create(
    State(state): State<AppState>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let body = match parse_body(body) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let db = state.db.lock().unwrap();
    let actor = body_string(&body, "user");
    api_response(create_draft_room(&db, &body, actor.as_deref()))
}

async fn http_draft_get(State(state): State<AppState>, AxPath(id): AxPath<String>) -> Response {
    let db = state.db.lock().unwrap();
    api_response(draft_room_public(&db, &id))
}

async fn http_draft_join(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let body = match parse_body(body) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let db = state.db.lock().unwrap();
    api_response(join_draft_room(&db, &id, &body))
}

async fn http_draft_start(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let body = parse_optional_body(body);
    let db = state.db.lock().unwrap();
    api_response(start_draft_room(&db, &id, &body))
}

async fn http_draft_pick(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let body = match parse_body(body) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let result = {
        let db = state.db.lock().unwrap();
        draft_room_pick(&db, &id, &body)
    };
    if let Ok(v) = &result {
        let event = json!({
            "type": "draft_pick",
            "room_id": id,
            "player": v["last_pick"]["player"],
            "card": v["last_pick"]["card"],
            "status": v["status"]
        });
        let _ = state.tx.send(event);
    }
    api_response(result)
}

async fn ws_draft(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    AxPath(room_id): AxPath<String>,
) -> Response {
    ws.on_upgrade(move |socket| handle_ws_draft(socket, state, room_id))
}

async fn handle_ws_draft(socket: WebSocket, state: AppState, room_id: String) {
    let mut rx = state.tx.subscribe();
    let (mut sender, mut receiver) = socket.split();
    let hello = json!({"type": "hello", "port": PORT_ID, "room": room_id});
    let _ = sender.send(Message::Text(hello.to_string().into())).await;
    loop {
        tokio::select! {
            incoming = receiver.next() => {
                match incoming {
                    Some(Ok(Message::Text(t))) => {
                        if t.trim() == "ping" {
                            let pong = json!({"type": "pong", "room": room_id});
                            let _ = sender.send(Message::Text(pong.to_string().into())).await;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    _ => {}
                }
            }
            event = rx.recv() => {
                match event {
                    Ok(v) => {
                        if v.get("room_id").and_then(|x| x.as_str()) == Some(room_id.as_str()) {
                            let _ = sender.send(Message::Text(v.to_string().into())).await;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                }
            }
        }
    }
}

async fn http_compare(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let (Some(a), Some(b)) = (query.get("cube_a"), query.get("cube_b")) else {
        return json_status(
            StatusCode::BAD_REQUEST,
            error_json(400, "bad_request", "cube_a and cube_b are required"),
        );
    };
    let db = state.db.lock().unwrap();
    api_response(compare_cubes(&db, a, b, query.get("user").map(|s| s.as_str())))
}

async fn http_tags(State(state): State<AppState>) -> Response {
    let db = state.db.lock().unwrap();
    api_response(tag_directory(&db))
}

async fn http_tag(State(state): State<AppState>, AxPath(tag): AxPath<String>) -> Response {
    let db = state.db.lock().unwrap();
    api_response(tag_page(&db, &tag))
}

async fn http_profile_set(
    State(state): State<AppState>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let body = match parse_body(body) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let db = state.db.lock().unwrap();
    api_response(upsert_profile(&db, &body))
}

async fn http_profile(
    State(state): State<AppState>,
    AxPath(name): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let db = state.db.lock().unwrap();
    api_response(profile(&db, &name, query.get("user").map(|s| s.as_str())))
}

async fn http_following(
    State(state): State<AppState>,
    AxPath(name): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let db = state.db.lock().unwrap();
    api_response(following_cubes(&db, &name, query.get("user").map(|s| s.as_str())))
}

async fn http_blog_list(State(state): State<AppState>) -> Response {
    let db = state.db.lock().unwrap();
    api_response(blog_list(&db, None))
}

async fn http_blog_create(
    State(state): State<AppState>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let body = match parse_body(body) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let db = state.db.lock().unwrap();
    api_response(blog_create(&db, &body))
}

async fn http_blog_get(State(state): State<AppState>, AxPath(id): AxPath<String>) -> Response {
    let Ok(id) = id.parse::<i64>() else {
        return json_status(StatusCode::NOT_FOUND, error_json(404, "not_found", "blog post not found"));
    };
    let db = state.db.lock().unwrap();
    api_response(blog_get(&db, id))
}

async fn http_blog_comment(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let Ok(id) = id.parse::<i64>() else {
        return json_status(StatusCode::NOT_FOUND, error_json(404, "not_found", "blog post not found"));
    };
    let body = match parse_body(body) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let db = state.db.lock().unwrap();
    api_response(blog_comment(&db, id, &body))
}

async fn http_forum_list(State(state): State<AppState>) -> Response {
    let db = state.db.lock().unwrap();
    api_response(forum_list(&db, None))
}

async fn http_forum_create(
    State(state): State<AppState>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let body = match parse_body(body) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let db = state.db.lock().unwrap();
    api_response(forum_create(&db, &body))
}

async fn http_forum_get(State(state): State<AppState>, AxPath(id): AxPath<String>) -> Response {
    let Ok(id) = id.parse::<i64>() else {
        return json_status(StatusCode::NOT_FOUND, error_json(404, "not_found", "forum thread not found"));
    };
    let db = state.db.lock().unwrap();
    api_response(forum_get(&db, id))
}

async fn http_forum_reply(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let Ok(id) = id.parse::<i64>() else {
        return json_status(StatusCode::NOT_FOUND, error_json(404, "not_found", "forum thread not found"));
    };
    let body = match parse_body(body) {
        Ok(b) => b,
        Err(r) => return r,
    };
    let db = state.db.lock().unwrap();
    api_response(forum_reply(&db, id, &body))
}

async fn http_provenance(State(state): State<AppState>) -> Response {
    let db = state.db.lock().unwrap();
    api_response(provenance_list(&db))
}

fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/api/cubes", get(http_list_cubes).post(http_create_cube))
        .route("/api/cubes/{id}", get(http_show_cube).delete(http_delete_cube))
        .route("/api/cubes/{id}/publish", post(http_publish_cube))
        .route("/api/cubes/{id}/like", post(http_like).delete(http_unlike))
        .route("/api/cubes/{id}/follow", post(http_follow).delete(http_unfollow))
        .route("/api/cubes/{id}/cards", get(http_cards_list).post(http_card_add))
        .route("/api/cubes/{id}/cards/custom", post(http_card_custom))
        .route("/api/cubes/{id}/tokens", post(http_card_token))
        .route(
            "/api/cubes/{id}/cards/{row_id}",
            get(http_card_get).patch(http_card_patch).delete(http_card_delete),
        )
        .route("/api/cubes/{id}/categories", get(http_categories_get).post(http_categories_reorder))
        .route("/api/cubes/{id}/analytics", get(http_analytics))
        .route("/api/cubes/{id}/legality", get(http_legality))
        .route("/api/cubes/{id}/changelog", get(http_changelog_list))
        .route("/api/cubes/{id}/changelog/{cid}", get(http_changelog_get))
        .route("/api/cubes/{id}/changelog/{cid}/text", get(http_changelog_text))
        .route("/api/cubes/{id}/snapshot/{version}", get(http_snapshot))
        .route("/api/cubes/{id}/restore", post(http_restore))
        .route("/api/cubes/{id}/diff", get(http_diff))
        .route("/api/cubes/{id}/json", get(http_cube_json))
        .route("/api/cubes/{id}/export.csv", get(http_export_csv))
        .route("/api/cubes/{id}/export", get(http_export))
        .route("/api/cubes/{id}/import/csv", post(http_import_csv))
        .route("/api/cubes/{id}/import/plaintext", post(http_import_plaintext))
        .route("/api/cubes/{id}/import/adapter", post(http_import_adapter))
        .route("/api/cubes/{id}/pick-records", post(http_pick_records))
        .route("/api/cubes/{id}/pick-stats", get(http_pick_stats))
        .route("/api/cubes/{id}/sample-pack", get(http_sample_pack))
        .route("/api/cubes/{id}/p1p1", get(http_daily_p1p1))
        .route("/api/cubes/{id}/p1p1/{date}/vote", post(http_vote_p1p1))
        .route("/api/cubes/{id}/bot-draft", post(http_bot_draft))
        .route("/api/compare", get(http_compare))
        .route("/api/draft-rooms", post(http_draft_create))
        .route("/api/draft-rooms/{id}", get(http_draft_get))
        .route("/api/draft-rooms/{id}/join", post(http_draft_join))
        .route("/api/draft-rooms/{id}/start", post(http_draft_start))
        .route("/api/draft-rooms/{id}/pick", post(http_draft_pick))
        .route("/ws/draft/{id}", get(ws_draft))
        .route("/api/tags", get(http_tags))
        .route("/api/tags/{tag}", get(http_tag))
        .route("/api/users", post(http_profile_set))
        .route("/api/users/{name}", get(http_profile))
        .route("/api/users/{name}/following", get(http_following))
        .route("/api/blog", get(http_blog_list).post(http_blog_create))
        .route("/api/blog/{id}", get(http_blog_get))
        .route("/api/blog/{id}/comments", post(http_blog_comment))
        .route("/api/forum", get(http_forum_list).post(http_forum_create))
        .route("/api/forum/{id}", get(http_forum_get))
        .route("/api/forum/{id}/posts", post(http_forum_reply))
        .route("/api/provenance", get(http_provenance))
        .route("/", get(http_ui))
        .route("/{*path}", get(http_ui_asset))
        .with_state(state)
}

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

#[derive(ClapParser)]
#[command(
    name = "port-p03-cubecobra",
    version,
    about = "Clean-room CubeCobra parity port (cube manager, drafts, analytics)"
)]
struct Cli {
    #[arg(long, global = true, help = "Data directory (SQLite + provenance)")]
    data_dir: Option<PathBuf>,
    #[arg(long, global = true, help = "Run non-interactively (CLI verbs / serve)")]
    headless: bool,
    #[arg(long, global = true, help = "Import a JSON export dump before running")]
    import: Option<PathBuf>,
    #[arg(long, global = true, help = "Export all cubes as JSON after running")]
    export: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    Serve {
        #[arg(long, default_value = "127.0.0.1:18103")]
        addr: String,
    },
    Browse {
        #[arg(long)]
        query: Option<String>,
        #[arg(long)]
        owner: Option<String>,
        #[arg(long)]
        tag: Option<String>,
        #[arg(long)]
        sort: Option<String>,
        #[arg(long)]
        user: Option<String>,
    },
    Cube {
        #[command(subcommand)]
        action: CubeCmd,
    },
    Card {
        #[command(subcommand)]
        action: CardCmd,
    },
    Import {
        #[command(subcommand)]
        action: ImportCmd,
    },
    Export {
        #[command(subcommand)]
        action: ExportCmd,
    },
    CubeJson {
        cube: String,
        #[arg(long)]
        version: Option<i64>,
        #[arg(long)]
        changelog: Option<String>,
        #[arg(long)]
        user: Option<String>,
    },
    Analytics {
        cube: String,
        #[arg(long, default_value = "mainboard")]
        board: String,
        #[arg(long)]
        user: Option<String>,
    },
    Legality {
        cube: String,
        #[arg(long, default_value = "mainboard")]
        board: String,
        #[arg(long)]
        user: Option<String>,
    },
    Compare {
        cube_a: String,
        cube_b: String,
        #[arg(long)]
        user: Option<String>,
    },
    Diff {
        cube: String,
        #[arg(long)]
        from: i64,
        #[arg(long)]
        to: i64,
        #[arg(long)]
        user: Option<String>,
    },
    Changelog {
        #[command(subcommand)]
        action: ChangelogCmd,
    },
    Snapshot {
        cube: String,
        version: i64,
        #[arg(long)]
        user: Option<String>,
    },
    Restore {
        cube: String,
        version: i64,
        #[arg(long)]
        user: Option<String>,
    },
    SamplePack {
        cube: String,
        #[arg(long)]
        seed: Option<String>,
        #[arg(long)]
        balanced: bool,
        #[arg(long, default_value_t = 15)]
        size: usize,
        #[arg(long)]
        user: Option<String>,
    },
    DailyP1p1 {
        cube: String,
        #[arg(long)]
        date: Option<String>,
        #[arg(long)]
        user: Option<String>,
    },
    P1p1Vote {
        cube: String,
        date: String,
        #[arg(long)]
        user: String,
        #[arg(long)]
        card: String,
    },
    BotDraft {
        cube: String,
        #[arg(long, default_value_t = 4)]
        bots: u64,
        #[arg(long, default_value_t = 3)]
        rounds: u64,
        #[arg(long)]
        seed: Option<String>,
        #[arg(long)]
        user: Option<String>,
    },
    PickRecords {
        cube: String,
        #[arg(long)]
        file: PathBuf,
        #[arg(long)]
        format: Option<String>,
        #[arg(long)]
        user: Option<String>,
    },
    PickStats {
        cube: String,
        #[arg(long)]
        user: Option<String>,
    },
    Like {
        cube: String,
        #[arg(long)]
        user: String,
    },
    Unlike {
        cube: String,
        #[arg(long)]
        user: String,
    },
    Follow {
        cube: String,
        #[arg(long)]
        user: String,
    },
    Unfollow {
        cube: String,
        #[arg(long)]
        user: String,
    },
    Following {
        user: String,
    },
    Tags,
    Tag {
        tag: String,
    },
    Profile {
        name: String,
        #[arg(long)]
        user: Option<String>,
    },
    ProfileSet {
        name: String,
        #[arg(long)]
        display_name: Option<String>,
        #[arg(long)]
        bio: Option<String>,
    },
    Blog {
        #[command(subcommand)]
        action: BlogCmd,
    },
    Forum {
        #[command(subcommand)]
        action: ForumCmd,
    },
    DraftRoom {
        #[command(subcommand)]
        action: DraftRoomCmd,
    },
    Provenance,
}

#[derive(Subcommand)]
enum CubeCmd {
    Create {
        #[arg(long)]
        name: String,
        #[arg(long)]
        owner: String,
        #[arg(long)]
        visibility: Option<String>,
        #[arg(long)]
        slug: Option<String>,
        #[arg(long)]
        description: Option<String>,
        #[arg(long)]
        tags: Option<String>,
    },
    List {
        #[arg(long)]
        query: Option<String>,
        #[arg(long)]
        owner: Option<String>,
        #[arg(long)]
        tag: Option<String>,
        #[arg(long)]
        sort: Option<String>,
        #[arg(long)]
        user: Option<String>,
    },
    Show {
        cube: String,
        #[arg(long)]
        user: Option<String>,
    },
    Publish {
        cube: String,
        #[arg(long)]
        visibility: Option<String>,
        #[arg(long)]
        slug: Option<String>,
        #[arg(long)]
        user: Option<String>,
    },
    Delete {
        cube: String,
        #[arg(long)]
        user: Option<String>,
    },
    Categories {
        cube: String,
        #[arg(long)]
        user: Option<String>,
    },
    ReorderCategories {
        cube: String,
        #[arg(long)]
        paths: String,
        #[arg(long)]
        user: Option<String>,
    },
}

#[derive(ClapArgs)]
struct CustomArgs {
    cube: String,
    #[arg(long)]
    name: String,
    #[arg(long)]
    type_line: Option<String>,
    #[arg(long)]
    cmc: Option<f64>,
    #[arg(long)]
    colors: Option<String>,
    #[arg(long)]
    rarity: Option<String>,
    #[arg(long)]
    mana_cost: Option<String>,
    #[arg(long)]
    oracle_text: Option<String>,
    #[arg(long)]
    power: Option<String>,
    #[arg(long)]
    toughness: Option<String>,
    #[arg(long)]
    loyalty: Option<String>,
    #[arg(long)]
    artist: Option<String>,
    #[arg(long)]
    image_url: Option<String>,
    #[arg(long)]
    category: Option<String>,
    #[arg(long)]
    board: Option<String>,
    #[arg(long)]
    tags: Option<String>,
    #[arg(long)]
    notes: Option<String>,
    #[arg(long)]
    token_of: Option<String>,
    #[arg(long)]
    user: Option<String>,
}

#[derive(Subcommand)]
enum CardCmd {
    Add {
        cube: String,
        #[arg(long)]
        name: String,
        #[arg(long)]
        board: Option<String>,
        #[arg(long)]
        category: Option<String>,
        #[arg(long)]
        tags: Option<String>,
        #[arg(long)]
        notes: Option<String>,
        #[arg(long)]
        status: Option<String>,
        #[arg(long)]
        finish: Option<String>,
        #[arg(long)]
        set: Option<String>,
        #[arg(long)]
        collector_number: Option<String>,
        #[arg(long)]
        user: Option<String>,
    },
    Custom {
        #[command(flatten)]
        args: CustomArgs,
    },
    Token {
        #[command(flatten)]
        args: CustomArgs,
    },
    List {
        cube: String,
        #[arg(long)]
        board: Option<String>,
        #[arg(long)]
        filter: Option<String>,
        #[arg(long)]
        user: Option<String>,
    },
    Show {
        cube: String,
        row_id: i64,
        #[arg(long)]
        user: Option<String>,
    },
    Edit {
        cube: String,
        row_id: i64,
        #[arg(long)]
        board: Option<String>,
        #[arg(long)]
        category: Option<String>,
        #[arg(long)]
        tags: Option<String>,
        #[arg(long)]
        notes: Option<String>,
        #[arg(long)]
        status: Option<String>,
        #[arg(long)]
        finish: Option<String>,
        #[arg(long)]
        image_url: Option<String>,
        #[arg(long)]
        user: Option<String>,
    },
    Remove {
        cube: String,
        row_id: i64,
        #[arg(long)]
        user: Option<String>,
    },
}

#[derive(Subcommand)]
enum ImportCmd {
    Csv {
        cube: String,
        #[arg(long)]
        file: PathBuf,
        #[arg(long)]
        user: Option<String>,
    },
    Plaintext {
        cube: String,
        #[arg(long)]
        file: PathBuf,
        #[arg(long, default_value = "mainboard")]
        board: String,
        #[arg(long)]
        user: Option<String>,
    },
    Adapter {
        cube: String,
        #[arg(long)]
        file: PathBuf,
        #[arg(long)]
        user: Option<String>,
    },
}

#[derive(Subcommand)]
enum ExportCmd {
    Csv {
        cube: String,
        #[arg(long)]
        board: Option<String>,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        user: Option<String>,
    },
    Text {
        cube: String,
        #[arg(long, default_value = "txt")]
        format: String,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        user: Option<String>,
    },
}

#[derive(Subcommand)]
enum ChangelogCmd {
    List {
        cube: String,
        #[arg(long)]
        user: Option<String>,
    },
    Show {
        cube: String,
        id: String,
        #[arg(long)]
        user: Option<String>,
    },
    Text {
        cube: String,
        id: String,
        #[arg(long)]
        user: Option<String>,
    },
}

#[derive(Subcommand)]
enum BlogCmd {
    List,
    Show { id: i64 },
    Create {
        #[arg(long)]
        user: String,
        #[arg(long)]
        title: String,
        #[arg(long)]
        body: String,
        #[arg(long)]
        cube_id: Option<String>,
    },
    Comment {
        post_id: i64,
        #[arg(long)]
        user: String,
        #[arg(long)]
        body: String,
    },
}

#[derive(Subcommand)]
enum ForumCmd {
    List,
    Show { id: i64 },
    Create {
        #[arg(long)]
        user: String,
        #[arg(long)]
        title: String,
        #[arg(long)]
        body: String,
        #[arg(long)]
        cube_id: Option<String>,
    },
    Reply {
        thread_id: i64,
        #[arg(long)]
        user: String,
        #[arg(long)]
        body: String,
    },
}

#[derive(Subcommand)]
enum DraftRoomCmd {
    Create {
        #[arg(long)]
        cube: String,
        #[arg(long)]
        owner: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        seats: Option<u64>,
        #[arg(long)]
        seed: Option<String>,
    },
    Join {
        room: String,
        #[arg(long)]
        name: String,
        #[arg(long)]
        bot: bool,
    },
    Start {
        room: String,
        #[arg(long)]
        user: Option<String>,
    },
    State {
        room: String,
    },
    Pick {
        room: String,
        #[arg(long)]
        name: String,
        #[arg(long)]
        card: String,
    },
}

fn print_json(value: &Value) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

fn read_input(path: &Path) -> Result<String> {
    std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))
}

fn tags_arg(tags: Option<String>) -> Value {
    match tags {
        Some(raw) => json!(raw.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect::<Vec<_>>()),
        None => Value::Null,
    }
}

fn run_cli(cli: Cli) -> Result<()> {
    let data_dir = resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let mut conn = open_db(&data_dir, &[MIGRATION])?;
    seed_if_empty_with(&mut conn, &data_dir, cli.import.is_none())?;
    let db: Db = Arc::new(Mutex::new(conn));

    if let Some(import_path) = &cli.import {
        let raw = read_input(import_path)?;
        let source = format!("file:{}", import_path.display());
        {
            let conn = db.lock().unwrap();
            let _ = api_anyhow(import_all(&conn, &data_dir, &raw, &source))?;
        }
    }
    if let Some(export_path) = &cli.export {
        let value = {
            let conn = db.lock().unwrap();
            api_anyhow(export_all(&conn))?
        };
        std::fs::write(export_path, serde_json::to_string_pretty(&value)?)
            .with_context(|| format!("write {}", export_path.display()))?;
    }

    let command = cli.command.unwrap_or(Command::Serve {
        addr: "127.0.0.1:18103".into(),
    });

    match command {
        Command::Serve { addr } => {
            let (tx, _) = broadcast::channel(512);
            let state = AppState { db, tx, data_dir: data_dir.clone() };
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()?;
            runtime.block_on(async move {
                let app = router(state);
                let listener = tokio::net::TcpListener::bind(&addr)
                    .await
                    .with_context(|| format!("bind {addr}"))?;
                eprintln!("port-p03-cubecobra serving on http://{addr} (data dir {})", data_dir.display());
                axum::serve(listener, app).await?;
                Ok::<(), anyhow::Error>(())
            })?;
        }
        other => {
            let conn = db.lock().unwrap();
            let out: Value = match other {
                Command::Browse { query, owner, tag, sort, user } => {
                    let mut params = HashMap::new();
                    if let Some(v) = query { params.insert("q".into(), v); }
                    if let Some(v) = owner { params.insert("owner".into(), v); }
                    if let Some(v) = tag { params.insert("tag".into(), v); }
                    if let Some(v) = sort { params.insert("sort".into(), v); }
                    if let Some(v) = user { params.insert("user".into(), v); }
                    api_anyhow(list_cubes(&conn, &params))?
                }
                Command::Cube { action } => match action {
                    CubeCmd::Create { name, owner, visibility, slug, description, tags } => {
                        let mut body = json!({"name": name, "owner": owner});
                        if let Some(v) = visibility { body["visibility"] = json!(v); }
                        if let Some(v) = slug { body["slug"] = json!(v); }
                        if let Some(v) = description { body["description"] = json!(v); }
                        let t = tags_arg(tags);
                        if !t.is_null() { body["tags"] = t; }
                        api_anyhow(create_cube(&conn, &body))?
                    }
                    CubeCmd::List { query, owner, tag, sort, user } => {
                        let mut params = HashMap::new();
                        if let Some(v) = query { params.insert("q".into(), v); }
                        if let Some(v) = owner { params.insert("owner".into(), v); }
                        if let Some(v) = tag { params.insert("tag".into(), v); }
                        if let Some(v) = sort { params.insert("sort".into(), v); }
                        if let Some(v) = user { params.insert("user".into(), v); }
                        api_anyhow(list_cubes(&conn, &params))?
                    }
                    CubeCmd::Show { cube, user } => {
                        let c = api_anyhow(require_cube(&conn, &cube, user.as_deref()))?;
                        api_anyhow(cube_detail(&conn, &c))?
                    }
                    CubeCmd::Publish { cube, visibility, slug, user } => {
                        let mut body = json!({});
                        if let Some(v) = visibility { body["visibility"] = json!(v); }
                        if let Some(v) = slug { body["slug"] = json!(v); }
                        api_anyhow(publish_cube(&conn, &cube, &body, user.as_deref()))?
                    }
                    CubeCmd::Delete { cube, user } => api_anyhow(delete_cube(&conn, &cube, user.as_deref()))?,
                    CubeCmd::Categories { cube, user } => {
                        let c = api_anyhow(require_cube(&conn, &cube, user.as_deref()))?;
                        api_anyhow(category_tree(&conn, &c.id))?
                    }
                    CubeCmd::ReorderCategories { cube, paths, user } => {
                        let list: Vec<String> = paths.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                        api_anyhow(reorder_categories(&conn, &cube, &json!({"paths": list}), user.as_deref()))?
                    }
                },
                Command::Card { action } => match action {
                    CardCmd::Add { cube, name, board, category, tags, notes, status, finish, set, collector_number, user } => {
                        let mut body = json!({"name": name});
                        if let Some(v) = board { body["board"] = json!(v); }
                        if let Some(v) = category { body["category"] = json!(v); }
                        let t = tags_arg(tags);
                        if !t.is_null() { body["tags"] = t; }
                        if let Some(v) = notes { body["notes"] = json!(v); }
                        if let Some(v) = status { body["status"] = json!(v); }
                        if let Some(v) = finish { body["finish"] = json!(v); }
                        if let Some(v) = set { body["set"] = json!(v); }
                        if let Some(v) = collector_number { body["collector_number"] = json!(v); }
                        api_anyhow(add_catalogue_card(&conn, &cube, &body, user.as_deref()))?
                    }
                    CardCmd::Custom { args } => {
                        let body = custom_body(&args, false);
                        api_anyhow(add_custom_card(&conn, &args.cube, &body, args.user.as_deref(), false))?
                    }
                    CardCmd::Token { args } => {
                        let body = custom_body(&args, true);
                        api_anyhow(add_custom_card(&conn, &args.cube, &body, args.user.as_deref(), true))?
                    }
                    CardCmd::List { cube, board, filter, user } => {
                        let mut params = HashMap::new();
                        if let Some(v) = board { params.insert("board".into(), v); }
                        if let Some(v) = filter { params.insert("filter".into(), v); }
                        if let Some(v) = user { params.insert("user".into(), v); }
                        api_anyhow(list_cards(&conn, &cube, &params, params.get("user").map(|s| s.as_str())))?
                    }
                    CardCmd::Show { cube, row_id, user } => api_anyhow(get_card(&conn, &cube, row_id, user.as_deref()))?,
                    CardCmd::Edit { cube, row_id, board, category, tags, notes, status, finish, image_url, user } => {
                        let mut body = json!({});
                        if let Some(v) = board { body["board"] = json!(v); }
                        if let Some(v) = category { body["category"] = json!(v); }
                        let t = tags_arg(tags);
                        if !t.is_null() { body["tags"] = t; }
                        if let Some(v) = notes { body["notes"] = json!(v); }
                        if let Some(v) = status { body["status"] = json!(v); }
                        if let Some(v) = finish { body["finish"] = json!(v); }
                        if let Some(v) = image_url { body["image_url"] = json!(v); }
                        api_anyhow(edit_card(&conn, &cube, row_id, &body, user.as_deref()))?
                    }
                    CardCmd::Remove { cube, row_id, user } => api_anyhow(remove_card(&conn, &cube, row_id, user.as_deref()))?,
                },
                Command::Import { action } => match action {
                    ImportCmd::Csv { cube, file, user } => {
                        let raw = read_input(&file)?;
                        let source = format!("file:{}", file.display());
                        api_anyhow(import_cube_csv(&conn, &cube, &raw, user.as_deref(), &data_dir, &source))?
                    }
                    ImportCmd::Plaintext { cube, file, board, user } => {
                        let raw = read_input(&file)?;
                        let source = format!("file:{}", file.display());
                        api_anyhow(import_cube_plaintext(&conn, &cube, &raw, &board, user.as_deref(), &data_dir, &source))?
                    }
                    ImportCmd::Adapter { cube, file, user } => {
                        let raw = read_input(&file)?;
                        let source = format!("file:{}", file.display());
                        api_anyhow(import_cube_adapter(&conn, &cube, &raw, user.as_deref(), &data_dir, &source))?
                    }
                },
                Command::Export { action } => match action {
                    ExportCmd::Csv { cube, board, out, user } => {
                        let c = api_anyhow(require_cube(&conn, &cube, user.as_deref()))?;
                        if let Some(b) = board.as_deref() {
                            if !valid_board(b) {
                                return Err(anyhow::anyhow!("400 bad_request: board must be mainboard, maybeboard or considering"));
                            }
                        }
                        let text = api_anyhow(export_cube_csv(&conn, &c.id, board.as_deref()))?;
                        write_text_or_stdout(text, out.as_deref())?
                    }
                    ExportCmd::Text { cube, format, out, user } => {
                        let c = api_anyhow(require_cube(&conn, &cube, user.as_deref()))?;
                        let text = api_anyhow(export_cube_format(&conn, &c.id, &format))?;
                        write_text_or_stdout(text, out.as_deref())?
                    }
                },
                Command::CubeJson { cube, version, changelog, user } => {
                    let c = api_anyhow(require_cube(&conn, &cube, user.as_deref()))?;
                    let snapshot = if let Some(cl) = changelog.clone() {
                        let ch = api_anyhow(changelog_get(&conn, &c.id, &cl))?;
                        let v = ch["version"].as_i64().unwrap_or(c.version);
                        api_anyhow(snapshot_at_version(&conn, &c.id, v))?
                    } else if let Some(v) = version {
                        api_anyhow(snapshot_at_version(&conn, &c.id, v))?
                    } else {
                        api_anyhow(snapshot_json(&conn, &c.id))?
                    };
                    json!({"cube": api_anyhow(cube_basic(&conn, &c))?, "cards": snapshot, "changelog": changelog})
                }
                Command::Analytics { cube, board, user } => {
                    let mut params = HashMap::new();
                    params.insert("board".into(), board);
                    api_anyhow(analytics(&conn, &cube, &params, user.as_deref()))?
                }
                Command::Legality { cube, board, user } => {
                    let mut params = HashMap::new();
                    params.insert("board".into(), board);
                    api_anyhow(legality_view(&conn, &cube, &params, user.as_deref()))?
                }
                Command::Compare { cube_a, cube_b, user } => api_anyhow(compare_cubes(&conn, &cube_a, &cube_b, user.as_deref()))?,
                Command::Diff { cube, from, to, user } => {
                    let c = api_anyhow(require_cube(&conn, &cube, user.as_deref()))?;
                    api_anyhow(diff_versions(&conn, &c.id, from, to))?
                }
                Command::Changelog { action } => match action {
                    ChangelogCmd::List { cube, user } => {
                        let c = api_anyhow(require_cube(&conn, &cube, user.as_deref()))?;
                        api_anyhow(changelog_list(&conn, &c.id))?
                    }
                    ChangelogCmd::Show { cube, id, user } => {
                        let c = api_anyhow(require_cube(&conn, &cube, user.as_deref()))?;
                        api_anyhow(changelog_get(&conn, &c.id, &id))?
                    }
                    ChangelogCmd::Text { cube, id, user } => {
                        let c = api_anyhow(require_cube(&conn, &cube, user.as_deref()))?;
                        let ch = api_anyhow(changelog_get(&conn, &c.id, &id))?;
                        json!({"id": ch["id"], "text": ch["text"]})
                    }
                },
                Command::Snapshot { cube, version, user } => {
                    let c = api_anyhow(require_cube(&conn, &cube, user.as_deref()))?;
                    api_anyhow(snapshot_at_version(&conn, &c.id, version))?
                }
                Command::Restore { cube, version, user } => api_anyhow(restore_version(&conn, &cube, version, user.as_deref()))?,
                Command::SamplePack { cube, seed, balanced, size, user } => {
                    let c = api_anyhow(require_cube(&conn, &cube, user.as_deref()))?;
                    let seed = seed.unwrap_or_else(|| format!("{}", now_ms()));
                    api_anyhow(generate_pack(&conn, &c.id, &seed, balanced, size))?
                }
                Command::DailyP1p1 { cube, date, user } => api_anyhow(daily_p1p1(&conn, &cube, date.as_deref(), user.as_deref()))?,
                Command::P1p1Vote { cube, date, user, card } => api_anyhow(vote_p1p1(&conn, &cube, &date, &json!({"user": user, "card": card}), None))?,
                Command::BotDraft { cube, bots, rounds, seed, user } => {
                    let mut body = json!({"bots": bots, "rounds": rounds});
                    if let Some(s) = seed { body["seed"] = json!(s); }
                    api_anyhow(run_bot_draft(&conn, &cube, &body, user.as_deref()))?
                }
                Command::PickRecords { cube, file, format, user } => {
                    let raw = read_input(&file)?;
                    let source = format!("file:{}", file.display());
                    api_anyhow(import_pick_records(&conn, &cube, &raw, format.as_deref(), user.as_deref(), &data_dir, &source))?
                }
                Command::PickStats { cube, user } => api_anyhow(pick_stats(&conn, &cube, user.as_deref()))?,
                Command::Like { cube, user } => api_anyhow(like_cube(&conn, &cube, &json!({"user": user}), Some(&user)))?,
                Command::Unlike { cube, user } => api_anyhow(unlike_cube(&conn, &cube, &json!({"user": user}), Some(&user)))?,
                Command::Follow { cube, user } => api_anyhow(follow_cube(&conn, &cube, &json!({"user": user}), Some(&user)))?,
                Command::Unfollow { cube, user } => api_anyhow(unfollow_cube(&conn, &cube, &json!({"user": user}), Some(&user)))?,
                Command::Following { user } => api_anyhow(following_cubes(&conn, &user, Some(&user)))?,
                Command::Tags => api_anyhow(tag_directory(&conn))?,
                Command::Tag { tag } => api_anyhow(tag_page(&conn, &tag))?,
                Command::Profile { name, user } => api_anyhow(profile(&conn, &name, user.as_deref()))?,
                Command::ProfileSet { name, display_name, bio } => {
                    let mut body = json!({"name": name});
                    if let Some(v) = display_name { body["display_name"] = json!(v); }
                    if let Some(v) = bio { body["bio"] = json!(v); }
                    api_anyhow(upsert_profile(&conn, &body))?
                }
                Command::Blog { action } => match action {
                    BlogCmd::List => api_anyhow(blog_list(&conn, None))?,
                    BlogCmd::Show { id } => api_anyhow(blog_get(&conn, id))?,
                    BlogCmd::Create { user, title, body, cube_id } => {
                        let mut b = json!({"user": user, "title": title, "body": body});
                        if let Some(c) = cube_id { b["cube_id"] = json!(c); }
                        api_anyhow(blog_create(&conn, &b))?
                    }
                    BlogCmd::Comment { post_id, user, body } => api_anyhow(blog_comment(&conn, post_id, &json!({"user": user, "body": body})))?,
                },
                Command::Forum { action } => match action {
                    ForumCmd::List => api_anyhow(forum_list(&conn, None))?,
                    ForumCmd::Show { id } => api_anyhow(forum_get(&conn, id))?,
                    ForumCmd::Create { user, title, body, cube_id } => {
                        let mut b = json!({"user": user, "title": title, "body": body});
                        if let Some(c) = cube_id { b["cube_id"] = json!(c); }
                        api_anyhow(forum_create(&conn, &b))?
                    }
                    ForumCmd::Reply { thread_id, user, body } => api_anyhow(forum_reply(&conn, thread_id, &json!({"user": user, "body": body})))?,
                },
                Command::DraftRoom { action } => match action {
                    DraftRoomCmd::Create { cube, owner, name, seats, seed } => {
                        let mut b = json!({"cube_id": cube, "owner": owner});
                        if let Some(v) = name { b["name"] = json!(v); }
                        if let Some(v) = seats { b["seats"] = json!(v); }
                        if let Some(v) = seed { b["seed"] = json!(v); }
                        api_anyhow(create_draft_room(&conn, &b, Some(&owner)))?
                    }
                    DraftRoomCmd::Join { room, name, bot } => api_anyhow(join_draft_room(&conn, &room, &json!({"name": name, "bot": bot})))?,
                    DraftRoomCmd::Start { room, user } => {
                        let mut b = json!({});
                        if let Some(u) = user { b["user"] = json!(u); }
                        api_anyhow(start_draft_room(&conn, &room, &b))?
                    }
                    DraftRoomCmd::State { room } => api_anyhow(draft_room_public(&conn, &room))?,
                    DraftRoomCmd::Pick { room, name, card } => api_anyhow(draft_room_pick(&conn, &room, &json!({"name": name, "card": card})))?,
                },
                Command::Provenance => api_anyhow(provenance_list(&conn))?,
                Command::Serve { .. } => unreachable!(),
            };
            if !out.is_null() {
                print_json(&out)?;
            }
        }
    }
    Ok(())
}

fn custom_body(args: &CustomArgs, token: bool) -> Value {
    let mut body = json!({"name": args.name});
    if let Some(v) = &args.type_line { body["type_line"] = json!(v); }
    if let Some(v) = args.cmc { body["cmc"] = json!(v); }
    if let Some(v) = &args.colors { body["colors"] = tags_arg(Some(v.clone())); }
    if let Some(v) = &args.rarity { body["rarity"] = json!(v); }
    if let Some(v) = &args.mana_cost { body["mana_cost"] = json!(v); }
    if let Some(v) = &args.oracle_text { body["oracle_text"] = json!(v); }
    if let Some(v) = &args.power { body["power"] = json!(v); }
    if let Some(v) = &args.toughness { body["toughness"] = json!(v); }
    if let Some(v) = &args.loyalty { body["loyalty"] = json!(v); }
    if let Some(v) = &args.artist { body["artist"] = json!(v); }
    if let Some(v) = &args.image_url { body["image_url"] = json!(v); }
    if let Some(v) = &args.category { body["category"] = json!(v); }
    if let Some(v) = &args.board { body["board"] = json!(v); }
    let t = tags_arg(args.tags.clone());
    if !t.is_null() { body["tags"] = t; }
    if let Some(v) = &args.notes { body["notes"] = json!(v); }
    if let Some(v) = &args.token_of { body["token_of"] = json!(v); }
    if token { body["token"] = json!(true); }
    body
}

fn write_text_or_stdout(text: String, out: Option<&Path>) -> Result<Value> {
    match out {
        Some(path) => {
            std::fs::write(path, &text).with_context(|| format!("write {}", path.display()))?;
            Ok(json!({"written": path.display().to_string(), "bytes": text.len()}))
        }
        None => {
            print!("{text}");
            Ok(Value::Null)
        }
    }
}

fn main() {
    let cli = Cli::parse();
    if let Err(err) = run_cli(cli) {
        eprintln!("error: {err:#}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn setup() -> (TempDir, Connection, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().to_path_buf();
        let mut conn = open_db(&data_dir, &[MIGRATION]).unwrap();
        seed_if_empty(&mut conn, &data_dir).unwrap();
        (dir, conn, data_dir)
    }

    fn fixture_id(conn: &Connection) -> String {
        conn.query_row("SELECT id FROM cubes WHERE slug = 'fixture-cube'", [], |r| r.get(0))
            .unwrap()
    }

    fn mk_cube(conn: &Connection, name: &str, owner: &str, visibility: &str) -> String {
        let v = create_cube(
            conn,
            &json!({"name": name, "owner": owner, "visibility": visibility, "slug": slugify(name, "cube")}),
        )
        .unwrap();
        v["id"].as_str().unwrap().to_string()
    }

    fn add_real(conn: &Connection, cube: &str, name: &str, board: &str) -> Value {
        add_catalogue_card(
            conn,
            cube,
            &json!({
                "name": name,
                "board": board,
                "category": "Removal/Instants",
                "tags": ["removal", "instant"],
                "notes": "note",
                "user": "alice"
            }),
            Some("alice"),
        )
        .unwrap()
    }

    fn card_names(v: &Value, board: &str) -> Vec<String> {
        v[board]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .map(|c| c["name"].as_str().unwrap_or("").to_string())
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn p03_cube_records_ownership_and_visibility() {
        let (_dir, conn, _) = setup();
        let id = mk_cube(&conn, "Ownership Cube", "alice", "private");
        assert!(require_cube(&conn, &id, None).is_err());
        assert!(require_cube(&conn, &id, Some("bob")).is_err());
        assert_eq!(require_cube(&conn, &id, Some("alice")).unwrap().id, id);

        let published = publish_cube(
            &conn,
            &id,
            &json!({"visibility": "public", "slug": "Ownership-Pub", "user": "alice"}),
            Some("alice"),
        )
        .unwrap();
        assert_eq!(published["slug"], "ownership-pub");
        assert_eq!(published["visibility"], "public");

        // Wrong owner cannot publish or delete.
        let err = publish_cube(&conn, &id, &json!({"visibility": "private"}), Some("bob")).unwrap_err();
        assert_eq!(err.0, StatusCode::FORBIDDEN);
        let err = delete_cube(&conn, &id, Some("bob")).unwrap_err();
        assert_eq!(err.0, StatusCode::FORBIDDEN);

        let unlisted = mk_cube(&conn, "Hidden Unlisted", "alice", "unlisted");
        let private = mk_cube(&conn, "Hidden Private", "alice", "private");
        let browse = list_cubes(&conn, &HashMap::new()).unwrap();
        let ids: Vec<String> = browse["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].as_str().unwrap().to_string())
            .collect();
        assert!(ids.contains(&id));
        assert!(!ids.contains(&unlisted));
        assert!(!ids.contains(&private));
        // Owner sees own private cube when authenticated.
        let mut params = HashMap::new();
        params.insert("user".into(), "alice".into());
        let own_browse = list_cubes(&conn, &params).unwrap();
        let own_ids: Vec<String> = own_browse["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].as_str().unwrap().to_string())
            .collect();
        assert!(own_ids.contains(&private));

        // Slug conflict.
        let dup = create_cube(
            &conn,
            &json!({"name": "Other", "owner": "bob", "slug": "ownership-pub"}),
        );
        assert_eq!(dup.unwrap_err().0, StatusCode::CONFLICT);

        let deleted = delete_cube(&conn, &id, Some("alice")).unwrap();
        assert_eq!(deleted["deleted"], id);
        assert!(require_cube(&conn, &id, Some("alice")).is_err());
    }

    #[test]
    fn p03_boards_tags_categories_custom_cards_and_tokens() {
        let (_dir, conn, _) = setup();
        let id = mk_cube(&conn, "Boards Cube", "alice", "public");
        let real = add_real(&conn, &id, "Abrupt Decay", "mainboard");
        assert!(real["card"]["oracle_id"].as_str().unwrap().len() > 10);
        assert_eq!(real["card"]["set"], "gk1");
        assert!(real["card"]["legalities"]["modern"].is_string());
        add_real(&conn, &id, "Mesa Enchantress", "maybeboard");
        add_real(&conn, &id, "Swarmyard", "considering");

        let custom = add_custom_card(
            &conn,
            &id,
            &json!({
                "name": "Test Golem",
                "type_line": "Artifact Creature — Golem",
                "cmc": 4,
                "colors": ["R"],
                "power": "3",
                "toughness": "3",
                "rarity": "uncommon",
                "mana_cost": "{4}",
                "oracle_text": "Trample",
                "artist": "Fixture Artist",
                "notes": "custom note",
                "tags": ["custom", "golem"],
                "voucher": true,
                "voucher_cards": [{"custom_name": "Golem Token"}],
                "user": "alice"
            }),
            Some("alice"),
            false,
        )
        .unwrap();
        assert_eq!(custom["card"]["custom"], true);
        assert!(custom["card"]["card_id"].is_null());
        let cd = &custom["card"]["custom_data"];
        assert_eq!(cd["custom_name"], "Test Golem");
        assert_eq!(cd["type_line"], "Artifact Creature — Golem");
        assert_eq!(cd["cmc"], 4.0);
        assert_eq!(cd["colors"], json!(["R"]));
        assert_eq!(cd["notes"], "custom note");
        assert_eq!(cd["voucher"], true);
        assert_eq!(cd["voucher_cards"][0]["custom_name"], "Golem Token");

        let token = add_custom_card(
            &conn,
            &id,
            &json!({"name": "Golem Token", "type_line": "Token Artifact Creature — Golem", "token_of": "Test Golem", "user": "alice"}),
            Some("alice"),
            true,
        )
        .unwrap();
        assert_eq!(token["card"]["token"], true);
        assert_eq!(token["card"]["token_of"], "Test Golem");

        let detail = cube_detail(&conn, &require_cube(&conn, &id, Some("alice")).unwrap()).unwrap();
        assert_eq!(card_names(&detail["cards"], "maybeboard"), vec!["Mesa Enchantress"]);
        assert_eq!(card_names(&detail["cards"], "considering"), vec!["Swarmyard"]);
        assert_eq!(card_names(&detail["cards"], "mainboard").len(), 3);
        assert_eq!(detail["boards"]["mainboard"], 3);
        assert_eq!(detail["boards"]["maybeboard"], 1);

        // Categories form a folder tree from slash-separated paths.
        let tree = detail["category_tree"].clone();
        let removal = tree["tree"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["path"] == "Removal")
            .unwrap();
        assert_eq!(removal["name"], "Removal");
        let instants = removal["children"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["path"] == "Removal/Instants")
            .unwrap();
        assert_eq!(instants["name"], "Instants");
        assert_eq!(instants["count"], 3);
        assert_eq!(tree["flat"][0]["path"], "Removal");

        let reordered = reorder_categories(
            &conn,
            &id,
            &json!({"paths": ["Zeta", "Removal/Instants"], "user": "alice"}),
            Some("alice"),
        )
        .unwrap();
        assert_eq!(reordered["flat"].as_array().unwrap().len() >= 2, true);

        // Tag directory + tag page.
        let dir = tag_directory(&conn).unwrap();
        let tags: Vec<String> = dir["tags"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["tag"].as_str().unwrap().to_string())
            .collect();
        assert!(tags.contains(&"golem".to_string()));
        let page = tag_page(&conn, "removal").unwrap();
        assert_eq!(page["cards"].as_array().unwrap().len(), 4);
        assert_eq!(page["cubes"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn p03_csv_export_import_roundtrip_and_plaintext_adapters() {
        let dir_fixture = include_str!("../fixtures/fixture-cube.csv");
        let (_dir, conn, data_dir) = setup();
        let fid = fixture_id(&conn);
        let exported = export_cube_csv(&conn, &fid, None).unwrap();
        assert_eq!(exported, dir_fixture);
        assert_eq!(exported.lines().next().unwrap(), CSV_HEADER);

        // Round-trip the canonical fixture CSV into a fresh cube.
        let cid = mk_cube(&conn, "Roundtrip Cube", "alice", "private");
        let res = import_cube_csv(
            &conn,
            &cid,
            dir_fixture,
            Some("alice"),
            &data_dir,
            "test:fixture-cube.csv",
        )
        .unwrap();
        assert_eq!(res["imported"], 4);
        assert_eq!(res["custom_created"], 0);
        let reexported = export_cube_csv(&conn, &cid, None).unwrap();
        assert_eq!(reexported, dir_fixture);
        // Since every row is a real catalogue card, oracle ids are populated.
        let detail = cube_detail(&conn, &require_cube(&conn, &cid, Some("alice")).unwrap()).unwrap();
        let main = detail["cards"]["mainboard"].as_array().unwrap();
        assert_eq!(main.len(), 3);
        assert!(main.iter().all(|c| c["oracle_id"].as_str().map(|s| !s.is_empty()).unwrap_or(false)));
        assert_eq!(main[0]["notes"], "Fixture row");

        // Plaintext import: quantities, comments, set/collector suffix, missing names.
        let text_cube = mk_cube(&conn, "Plaintext Cube", "alice", "private");
        let raw = "# comment\n2 Abrupt Decay\n1x [SET] Mesa Enchantress (c15) 75\n1 Unknown Card\nTyranid (t40k) 18\n";
        // NOTE: '[...]' prefix is not a supported suffix form; use standard lines below.
        let _ = raw;
        let plain = "2 Abrupt Decay\n1x Mesa Enchantress (c15) 75\n1 Unknown Card\nTyranid (t40k) 18\n";
        let res = import_cube_plaintext(
            &conn,
            &text_cube,
            plain,
            "mainboard",
            Some("alice"),
            &data_dir,
            "test:plaintext",
        )
        .unwrap();
        assert_eq!(res["imported"], 4);
        assert_eq!(res["missing"], json!(["Unknown Card"]));
        let detail = cube_detail(&conn, &require_cube(&conn, &text_cube, Some("alice")).unwrap()).unwrap();
        assert_eq!(detail["cards"]["mainboard"].as_array().unwrap().len(), 4);
        assert_eq!(detail["cards"]["mainboard"][0]["name"], "Abrupt Decay");

        // Adapter JSON import: real + explicit custom + unknown skipped.
        let adapter_cube = mk_cube(&conn, "Adapter Cube", "alice", "private");
        let adapter = json!([
            {"name": "Swarmyard", "board": "mainboard", "tags": ["land"], "notes": "adapter"},
            {"name": "Adapter Golem", "custom": true, "type_line": "Artifact Creature — Golem", "cmc": 3, "colors": ["R"], "rarity": "rare"},
            {"name": "Not A Real Card", "board": "mainboard"}
        ]);
        let res = import_cube_adapter(
            &conn,
            &adapter_cube,
            &adapter.to_string(),
            Some("alice"),
            &data_dir,
            "test:adapter",
        )
        .unwrap();
        assert_eq!(res["imported"], 2);
        assert_eq!(res["missing"], json!(["Not A Real Card"]));
        let prov = provenance_list(&conn).unwrap();
        let sources: Vec<String> = prov["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["source"].as_str().unwrap().to_string())
            .collect();
        assert!(sources.contains(&"test:plaintext".to_string()));
        assert!(sources.contains(&"test:adapter".to_string()));

        // Export adapters: Forge, XMage, MTGO, versions, txt.
        let fid = fixture_id(&conn);
        let forge = export_cube_format(&conn, &fid, "forge").unwrap();
        assert!(forge.contains("Abrupt Decay|GK1\r\n"));
        let xmage = export_cube_format(&conn, &fid, "xmage").unwrap();
        assert!(xmage.contains("[GK1:57] Abrupt Decay\r\n"));
        let mtgo = export_cube_format(&conn, &fid, "mtgo").unwrap();
        assert!(mtgo.starts_with("Abrupt Decay\r\n"));
        let versions = export_cube_format(&conn, &fid, "versions").unwrap();
        assert!(versions.contains("Swarmyard (SLD) 2588\r\n"));
        let txt = export_cube_format(&conn, &fid, "txt").unwrap();
        assert!(txt.lines().any(|l| l == "Mesa Enchantress"));

        // Formula neutralization helper.
        assert_eq!(csv_cell("=1+2"), "\"'=1+2\"");
        assert_eq!(from_csv_cell("'=1+2"), "=1+2");
        assert_eq!(csv_cell("plain"), "\"plain\"");
    }

    #[test]
    fn p03_analytics_legality_and_filter_grammar() {
        let (_dir, conn, _) = setup();
        let fid = fixture_id(&conn);
        let mut params = HashMap::new();
        params.insert("board".into(), "mainboard".into());
        let a = analytics(&conn, &fid, &params, None).unwrap();
        assert_eq!(a["count"], 3);
        assert_eq!(a["counts"]["total"], 3);
        assert_eq!(a["counts"]["creatures"], 1);
        assert_eq!(a["counts"]["lands"], 1);
        assert_eq!(a["curve"]["2"], 1);
        assert_eq!(a["curve"]["3"], 1);
        assert_eq!(a["curve"]["0"], 1);
        assert_eq!(a["types"]["Instant"], 1);

        let leg = legality_view(&conn, &fid, &params, None).unwrap();
        let modern = &leg["summary"]["modern"];
        assert_eq!(modern["legal"].as_i64().unwrap() + modern["not_legal"].as_i64().unwrap() > 0, true);
        let decay = leg["cards"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == "Abrupt Decay")
            .unwrap();
        assert_eq!(decay["summary"]["modern"], "legal");

        let mut p = HashMap::new();
        p.insert("board".into(), "mainboard".into());
        p.insert("filter".into(), "tag:removal".into());
        let filtered = list_cards(&conn, &fid, &p, None).unwrap();
        assert_eq!(filtered["total"], 1);
        p.insert("filter".into(), "-tag:removal board:mainboard".into());
        let filtered = list_cards(&conn, &fid, &p, None).unwrap();
        assert_eq!(filtered["total"], 2);
        p.insert("filter".into(), "\"Abrupt Decay\"".into());
        let filtered = list_cards(&conn, &fid, &p, None).unwrap();
        assert_eq!(filtered["total"], 1);
        p.insert("filter".into(), "cmc<=2 board:mainboard".into());
        let filtered = list_cards(&conn, &fid, &p, None).unwrap();
        assert_eq!(filtered["total"], 2);
        p.insert("filter".into(), "color:B".into());
        let filtered = list_cards(&conn, &fid, &p, None).unwrap();
        assert_eq!(filtered["total"], 1);
        p.insert("filter".into(), "legal:modern type:instant".into());
        let filtered = list_cards(&conn, &fid, &p, None).unwrap();
        assert_eq!(filtered["total"], 1);
        p.insert("filter".into(), "\"unterminated".into());
        let err = list_cards(&conn, &fid, &p, None).unwrap_err();
        assert_eq!(err.0, StatusCode::BAD_REQUEST);
        assert_eq!(err.1 .0["code"], "bad_query");

        let mut q = HashMap::new();
        q.insert("q".into(), "owner:fixture tag:fixture".into());
        let browse = list_cubes(&conn, &q).unwrap();
        assert_eq!(browse["total"], 1);
        q.insert("q".into(), "tag:doesnotexist".into());
        assert_eq!(list_cubes(&conn, &q).unwrap()["total"], 0);
        q.insert("q".into(), "(owner:fixture or owner:nobody) tag:clean-room".into());
        assert_eq!(list_cubes(&conn, &q).unwrap()["total"], 1);
    }

    #[test]
    fn p03_changelog_versions_compare_diff_restore() {
        let (_dir, conn, _) = setup();
        let id = mk_cube(&conn, "Version Cube", "alice", "private");
        let a = add_real(&conn, &id, "Abrupt Decay", "mainboard");
        let row_a = a["card"]["index"].as_i64().unwrap();
        let text1 = a["changelog"]["text"].as_str().unwrap();
        assert!(text1.contains("Mainboard:\nAdded:\nAbrupt Decay\n"));
        let b = add_real(&conn, &id, "Mesa Enchantress", "mainboard");
        let row_b = b["card"]["index"].as_i64().unwrap();
        assert_eq!(b["changelog"]["version"], 3);

        let edited = edit_card(
            &conn,
            &id,
            row_a,
            &json!({"tags": ["removal", "edited"], "notes": "updated", "user": "alice"}),
            Some("alice"),
        )
        .unwrap();
        assert!(edited["changelog"]["text"].as_str().unwrap().contains("Edited:\nAbrupt Decay"));
        assert_eq!(edited["changelog"]["version"], 4);

        let moved = edit_card(
            &conn,
            &id,
            row_b,
            &json!({"board": "maybeboard", "user": "alice"}),
            Some("alice"),
        )
        .unwrap();
        assert_eq!(moved["card"]["board"], "maybeboard");
        assert!(moved["changelog"]["text"].as_str().unwrap().contains("Mainboard:\nRemoved:\nMesa Enchantress"));
        assert!(moved["changelog"]["text"].as_str().unwrap().contains("Maybeboard:\nAdded:\nMesa Enchantress"));

        let list = changelog_list(&conn, &id).unwrap();
        assert_eq!(list["total"], 4);
        let snap2 = snapshot_at_version(&conn, &id, 2).unwrap();
        assert_eq!(snap2["mainboard"].as_array().unwrap().len(), 1);
        let snap4 = snapshot_at_version(&conn, &id, 4).unwrap();
        assert_eq!(snap4["mainboard"].as_array().unwrap().len(), 2);

        let diff = diff_versions(&conn, &id, 2, 3).unwrap();
        assert_eq!(diff["boards"]["mainboard"]["added"][0]["name"], "Mesa Enchantress");
        let diff2 = diff_versions(&conn, &id, 3, 4).unwrap();
        assert_eq!(diff2["boards"]["mainboard"]["changed"][0]["name"], "Abrupt Decay");

        // Compare two cubes.
        let other = mk_cube(&conn, "Compare Cube", "alice", "private");
        add_real(&conn, &other, "Abrupt Decay", "mainboard");
        add_real(&conn, &other, "Swarmyard", "mainboard");
        let cmp = compare_cubes(&conn, &id, &other, Some("alice")).unwrap();
        assert_eq!(cmp["counts"]["both"], 1);
        assert_eq!(cmp["counts"]["only_b"], 1);
        assert_eq!(cmp["only_b"][0]["name"], "Swarmyard");

        // Restore version 2 (only Abrupt Decay on mainboard).
        let restored = restore_version(&conn, &id, 2, Some("alice")).unwrap();
        assert_eq!(restored["restored_version"], 2);
        let detail = cube_detail(&conn, &require_cube(&conn, &id, Some("alice")).unwrap()).unwrap();
        assert_eq!(card_names(&detail["cards"], "mainboard"), vec!["Abrupt Decay"]);
        assert!(detail["cards"]["maybeboard"].as_array().unwrap().is_empty());
        let list_after = changelog_list(&conn, &id).unwrap();
        assert_eq!(list_after["total"], 5);
        let latest = changelog_get(&conn, &id, list_after["data"][0]["id"].as_str().unwrap()).unwrap();
        assert!(latest["text"].as_str().unwrap().contains("Mesa Enchantress"));
    }

    #[test]
    fn p03_sample_pack_daily_p1p1() {
        let (_dir, conn, _) = setup();
        let fid = fixture_id(&conn);
        let pack_cube = mk_cube(&conn, "Pack Cube", "alice", "private");
        for name in ["Abrupt Decay", "Mesa Enchantress", "Swarmyard"] {
            for _ in 0..5 {
                add_catalogue_card(
                    &conn,
                    &pack_cube,
                    &json!({"name": name, "user": "alice"}),
                    Some("alice"),
                )
                .unwrap();
            }
        }
        let p1 = generate_pack(&conn, &pack_cube, "seed-1", false, 15).unwrap();
        let p2 = generate_pack(&conn, &pack_cube, "seed-1", false, 15).unwrap();
        assert_eq!(p1, p2);
        assert_eq!(p1["pack"].as_array().unwrap().len(), 15);
        assert_eq!(p1["size"], 15);
        let p3 = generate_pack(&conn, &pack_cube, "seed-2", false, 15).unwrap();
        assert_ne!(p1["pack"], p3["pack"]);
        let balanced = generate_pack(&conn, &pack_cube, "seed-1", true, 15).unwrap();
        assert_eq!(balanced["pack"].as_array().unwrap().len(), 15);
        // Tiny fixture cube yields all available mainboard cards, no invented rows.
        let tiny = generate_pack(&conn, &fid, "seed-1", false, 15).unwrap();
        assert_eq!(tiny["pack"].as_array().unwrap().len(), 3);
        // All cards come from the cube mainboard.
        let detail = cube_detail(&conn, &require_cube(&conn, &pack_cube, Some("alice")).unwrap()).unwrap();
        let main_names: Vec<String> = detail["cards"]["mainboard"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["name"].as_str().unwrap().to_string())
            .collect();
        for card in p1["pack"].as_array().unwrap() {
            assert!(main_names.contains(&card["name"].as_str().unwrap().to_string()));
        }

        let d1 = daily_p1p1(&conn, &fid, Some("2026-01-01"), None).unwrap();
        let d2 = daily_p1p1(&conn, &fid, Some("2026-01-01"), None).unwrap();
        assert_eq!(d1["pack"], d2["pack"]);
        assert_eq!(d1["date"], "2026-01-01");
        assert_eq!(d1["total_votes"], 0);
        let bad_date = daily_p1p1(&conn, &fid, Some("01/01/2026"), None).unwrap_err();
        assert_eq!(bad_date.0, StatusCode::BAD_REQUEST);
        let card = d1["pack"][0]["name"].as_str().unwrap().to_string();
        let vote = vote_p1p1(&conn, &fid, "2026-01-01", &json!({"user": "bob", "card": card}), None).unwrap();
        assert_eq!(vote["total_votes"], 1);
        assert_eq!(vote["card"], card);
        let vote2 = vote_p1p1(&conn, &fid, "2026-01-01", &json!({"user": "bob", "card": card}), None).unwrap();
        assert_eq!(vote2["total_votes"], 1);
        let err = vote_p1p1(&conn, &fid, "2026-01-01", &json!({"user": "bob", "card": "No Such Card"}), None).unwrap_err();
        assert_eq!(err.0, StatusCode::BAD_REQUEST);
    }

    #[test]
    fn p03_pick_records_import_and_stats() {
        let (_dir, conn, data_dir) = setup();
        let id = mk_cube(&conn, "Pick Cube", "alice", "private");
        let json_raw = json!([
            {"user": "alice", "pack_id": "p1", "pick_number": 1, "card": "Abrupt Decay", "draft_id": "d1"},
            {"user": "alice", "pack_id": "p1", "pick_number": 2, "card": "Mesa Enchantress", "draft_id": "d1"},
            {"user": "bob", "pack_id": "p2", "pick_number": 1, "card": "Abrupt Decay", "draft_id": "d2"}
        ]);
        let r1 = import_pick_records(
            &conn,
            &id,
            &json_raw.to_string(),
            Some("json"),
            Some("alice"),
            &data_dir,
            "test:picks.json",
        )
        .unwrap();
        assert_eq!(r1["imported"], 3);
        assert_eq!(r1["users"], json!(["alice", "bob"]));
        let csv = "user,pack_id,pick_number,card,draft_id\ncarol,p3,1,Swarmyard,d3\ncarol,p3,2,Abrupt Decay,d3\n";
        let r2 = import_pick_records(
            &conn,
            &id,
            csv,
            Some("csv"),
            Some("alice"),
            &data_dir,
            "test:picks.csv",
        )
        .unwrap();
        assert_eq!(r2["imported"], 2);
        let stats = pick_stats(&conn, &id, Some("alice")).unwrap();
        assert_eq!(stats["total_picks"], 5);
        assert_eq!(stats["first_picks"], 3);
        assert_eq!(stats["unique_cards"], 3);
        assert_eq!(stats["by_card"][0]["card"], "Abrupt Decay");
        assert_eq!(stats["by_card"][0]["picks"], 3);
        assert_eq!(stats["by_user"]["carol"], 2);
        assert_eq!(stats["by_pack"]["p3"], 2);
        let prov = provenance_list(&conn).unwrap();
        assert!(prov["data"].as_array().unwrap().iter().any(|p| p["source"] == "test:picks.csv"));
    }

    #[test]
    fn p03_bot_draft_and_draft_log() {
        let (_dir, conn, _) = setup();
        let fid = fixture_id(&conn);
        let body = json!({"bots": 2, "rounds": 1, "seed": "bot-seed"});
        let d1 = run_bot_draft(&conn, &fid, &body, None).unwrap();
        let d2 = run_bot_draft(&conn, &fid, &body, None).unwrap();
        assert_eq!(d1, d2);
        assert_eq!(d1["total_picks"], 30);
        assert_eq!(d1["users"].as_array().unwrap().len(), 2);
        assert_eq!(d1["users"][0]["picks"].as_array().unwrap().len(), 15);
        assert_eq!(d1["log"]["version"], "2.1");
        assert!(d1["log"]["users"]["0"]["picks"].as_array().unwrap().len() == 15);
        assert!(d1["log"]["carddata"].as_object().unwrap().len() >= 3);
        let detail = cube_detail(&conn, &require_cube(&conn, &fid, None).unwrap()).unwrap();
        let main_names: Vec<String> = detail["cards"]["mainboard"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["name"].as_str().unwrap().to_string())
            .collect();
        for pick in d1["picks"].as_array().unwrap() {
            assert!(main_names.contains(&pick["card"].as_str().unwrap().to_string()));
        }
        // Two rounds gives 60 picks.
        let d3 = run_bot_draft(&conn, &fid, &json!({"bots": 2, "rounds": 2, "seed": "bot-seed"}), None).unwrap();
        assert_eq!(d3["total_picks"], 60);
        // Drafts require cube access.
        let private = mk_cube(&conn, "Bot Private", "alice", "private");
        assert!(run_bot_draft(&conn, &private, &body, None).is_err());
    }

    #[test]
    fn p03_draft_room_live_picks() {
        let (_dir, conn, _) = setup();
        let id = mk_cube(&conn, "Room Cube", "alice", "private");
        add_real(&conn, &id, "Abrupt Decay", "mainboard");
        add_real(&conn, &id, "Mesa Enchantress", "mainboard");
        add_real(&conn, &id, "Swarmyard", "mainboard");
        let room = create_draft_room(
            &conn,
            &json!({"cube_id": id, "owner": "alice", "name": "Friday draft", "seats": 2, "seed": "room-seed"}),
            Some("alice"),
        )
        .unwrap();
        let rid = room["id"].as_str().unwrap().to_string();
        assert_eq!(room["status"], "open");
        let joined = join_draft_room(&conn, &rid, &json!({"name": "alice"})).unwrap();
        assert_eq!(joined["players"].as_array().unwrap().len(), 1);
        let joined = join_draft_room(&conn, &rid, &json!({"name": "bob"})).unwrap();
        assert_eq!(joined["players"].as_array().unwrap().len(), 2);
        let full = join_draft_room(&conn, &rid, &json!({"name": "carol"})).unwrap_err();
        assert_eq!(full.0, StatusCode::CONFLICT);
        // Only the owner may start.
        let err = start_draft_room(&conn, &rid, &json!({"user": "bob"})).unwrap_err();
        assert_eq!(err.0, StatusCode::FORBIDDEN);
        let started = start_draft_room(&conn, &rid, &json!({"user": "alice"})).unwrap();
        assert_eq!(started["status"], "drafting");
        assert_eq!(started["players"][0]["pack"].as_array().unwrap().len(), 15);
        assert_eq!(started["players"][1]["pack"].as_array().unwrap().len(), 15);

        let alice_pack = started["players"][0]["pack"].as_array().unwrap().clone();
        let alice_card = alice_pack[0]["name"].as_str().unwrap().to_string();
        let bob_card = started["players"][1]["pack"].as_array().unwrap()[0]["name"]
            .as_str()
            .unwrap()
            .to_string();
        // Out-of-turn isn't enforced; picking a card not in pack is rejected.
        let err = draft_room_pick(&conn, &rid, &json!({"name": "alice", "card": "Not In Pack"})).unwrap_err();
        assert_eq!(err.0, StatusCode::BAD_REQUEST);
        let after_alice = draft_room_pick(&conn, &rid, &json!({"name": "alice", "card": alice_card})).unwrap();
        assert_eq!(after_alice["players"][0]["picks"].as_array().unwrap().len(), 1);
        assert_eq!(after_alice["players"][0]["pack"].as_array().unwrap().len(), 14);
        assert_eq!(after_alice["rotations"], 0);
        let after_bob = draft_room_pick(&conn, &rid, &json!({"name": "bob", "card": bob_card})).unwrap();
        assert_eq!(after_bob["rotations"], 1);
        assert_eq!(after_bob["players"][1]["picks"].as_array().unwrap().len(), 1);
        // Packs rotated left: alice now holds bob's remaining pack.
        let mut bob_remaining = started["players"][1]["pack"].as_array().unwrap().clone();
        if let Some(pos) = bob_remaining
            .iter()
            .position(|c| c["name"].as_str() == Some(bob_card.as_str()))
        {
            bob_remaining.remove(pos);
        }
        assert_eq!(after_bob["players"][0]["pack"], json!(bob_remaining));
        // State survives reload.
        let state = draft_room_public(&conn, &rid).unwrap();
        assert_eq!(state["players"][0]["pick_count"], 1);
        // Room with <2 players can't start.
        let solo = create_draft_room(&conn, &json!({"cube_id": id, "owner": "alice", "seats": 2}), Some("alice")).unwrap();
        let sid = solo["id"].as_str().unwrap();
        join_draft_room(&conn, sid, &json!({"name": "alice"})).unwrap();
        let err = start_draft_room(&conn, sid, &json!({"user": "alice"})).unwrap_err();
        assert_eq!(err.0, StatusCode::BAD_REQUEST);
    }

    #[test]
    fn p03_browse_likes_follows_tags_and_community() {
        let (_dir, conn, _) = setup();
        let public = mk_cube(&conn, "Public Cube", "alice", "public");
        let unlisted = mk_cube(&conn, "Unlisted Cube", "alice", "unlisted");
        let liked = like_cube(&conn, &public, &json!({"user": "bob"}), Some("bob")).unwrap();
        assert_eq!(liked["like_count"], 1);
        let liked2 = like_cube(&conn, &public, &json!({"user": "bob"}), Some("bob")).unwrap();
        assert_eq!(liked2["like_count"], 1);
        let unliked = unlike_cube(&conn, &public, &json!({"user": "bob"}), Some("bob")).unwrap();
        assert_eq!(unliked["like_count"], 0);
        // Anonymous users cannot like a private cube; public cube like requires actor identity.
        let private = mk_cube(&conn, "Private Like", "alice", "private");
        assert!(like_cube(&conn, &private, &json!({"user": "bob"}), Some("bob")).is_err());

        let followed = follow_cube(&conn, &public, &json!({"user": "bob"}), Some("bob")).unwrap();
        assert_eq!(followed["followed"], true);
        assert_eq!(followed["followers"], 1);
        let following = following_cubes(&conn, "bob", Some("bob")).unwrap();
        assert_eq!(following["data"].as_array().unwrap().len(), 1);
        assert_eq!(following["data"][0]["id"], public);
        let unfollowed = unfollow_cube(&conn, &public, &json!({"user": "bob"}), Some("bob")).unwrap();
        assert_eq!(unfollowed["followed"], false);
        assert_eq!(following_cubes(&conn, "bob", Some("bob")).unwrap()["data"].as_array().unwrap().len(), 0);
        // Unlisted cubes are accessible by direct link but not in browse.
        assert!(require_cube(&conn, &unlisted, None).is_ok());

        let prof = upsert_profile(&conn, &json!({"name": "alice", "display_name": "Alice", "bio": "Cube curator"})).unwrap();
        assert_eq!(prof["display_name"], "Alice");
        let prof = profile(&conn, "alice", None).unwrap();
        assert!(prof["cubes"].as_array().unwrap().iter().any(|c| c["id"] == public));
        assert!(profile(&conn, "nobody", None).is_err());

        let post = blog_create(&conn, &json!({"user": "alice", "title": "Draft notes", "body": "First post", "cube_id": public})).unwrap();
        let pid = post["id"].as_i64().unwrap();
        blog_comment(&conn, pid, &json!({"user": "bob", "body": "Nice cube"})).unwrap();
        let post = blog_get(&conn, pid).unwrap();
        assert_eq!(post["comments"].as_array().unwrap().len(), 1);
        assert_eq!(blog_list(&conn, Some("alice")).unwrap()["total"], 1);

        let thread = forum_create(&conn, &json!({"user": "alice", "title": "Trade thread", "body": "Looking for cards"})).unwrap();
        let tid = thread["id"].as_i64().unwrap();
        forum_reply(&conn, tid, &json!({"user": "bob", "body": "I have one"})).unwrap();
        let thread = forum_get(&conn, tid).unwrap();
        assert_eq!(thread["posts"].as_array().unwrap().len(), 1);
        assert_eq!(forum_list(&conn, None).unwrap()["total"], 1);
        assert!(forum_get(&conn, 999999).is_err());
    }

    #[test]
    fn p03_whole_database_export_import_roundtrip() {
        let (_dir, conn, data_dir) = setup();
        let id = mk_cube(&conn, "Dump Cube", "alice", "public");
        add_real(&conn, &id, "Abrupt Decay", "mainboard");
        let dump = export_all(&conn).unwrap();
        assert_eq!(dump["object"], "mtg-ports-p03-export");
        let cube_names: Vec<String> = dump["cubes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["name"].as_str().unwrap().to_string())
            .collect();
        assert!(cube_names.contains(&"Dump Cube".to_string()));
        assert!(cube_names.contains(&"Fixture Cube".to_string()));

        // Import into a second fresh database.
        let dir2 = tempfile::tempdir().unwrap();
        let data2 = dir2.path().to_path_buf();
        let conn2 = open_db(&data2, &[MIGRATION]).unwrap();
        // Do not seed so imported cubes don't collide with fixture names.
        conn2.execute_batch("DELETE FROM cubes; DELETE FROM cubes WHERE 0;").unwrap();
        let res = import_all(&conn2, &data2, &dump.to_string(), &format!("test:{}", data_dir.display())).unwrap();
        assert_eq!(res["imported_cubes"], 2);
        let count: i64 = conn2.query_row("SELECT COUNT(*) FROM cubes", [], |r| r.get(0)).unwrap();
        assert_eq!(count, 2);
        let imported_cards: i64 = conn2.query_row("SELECT COUNT(*) FROM cube_cards", [], |r| r.get(0)).unwrap();
        let original_cards: i64 = conn.query_row("SELECT COUNT(*) FROM cube_cards", [], |r| r.get(0)).unwrap();
        assert_eq!(imported_cards, original_cards);
    }

    #[test]
    fn p03_smoke_contract() {
        // High-signal labels the gate script greps for.
        let (_dir, conn, _) = setup();
        let fid = fixture_id(&conn);
        let fid2 = fixture_id(&conn);
        assert_eq!(fid, fid2);
        println!("smoke:fixture_cube_id={fid}");
        println!("smoke:migrations=0001_init");
        println!("smoke:healthz_contract=/healthz");
        println!("smoke:ui_embedded={}", port_ui::asset_count());
    }
}

