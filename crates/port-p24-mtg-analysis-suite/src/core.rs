//! Pure clean-room domain logic for port-p24-mtg-analysis-suite.
//!
//! Covers the shared room protocol and tabletop/game state used by the three
//! combined upstream surfaces (mtgas browser tabletop, mtgnode lobby/deck
//! builder/tabletop, senseis-top shared life counter), plus the clean-room
//! fixture card catalog, deck-list parser and deterministic shuffle. No
//! upstream code, scraped payloads or remote data are used.

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

pub const PORT_ID: &str = "p24-mtg-analysis-suite";
pub const APP_NAME: &str = "port-p24-mtg-analysis-suite";
pub const CARDS_SCHEMA: &str = "port-p24-mtg-analysis-suite.cards.v1";
pub const DECKS_SCHEMA: &str = "port-p24-mtg-analysis-suite.decks.v1";
pub const EXPORT_SCHEMA: &str = "port-p24-mtg-analysis-suite.export.v1";
pub const ATTRIBUTION: &str = "Clean-room local port of mtgas + mtgnode + senseis-top behavior using authored fixtures only; no copied upstream code, no scraping, no remote data.";
pub const DEFAULT_LIFE: i32 = 20;
pub const MAX_ROOM_SIZE: usize = 5;
pub const MAX_LIFE: i32 = 9999;
pub const MIN_LIFE: i32 = -9999;
pub const RUNTIME: &str = "rust-single-binary";
pub const COLOR_PALETTE: [&str; 6] = [
    "#2563eb", "#dc2626", "#16a34a", "#d97706", "#7c3aed", "#0891b2",
];
pub const SEAT_COLORS: [&str; 12] = [
    "red", "blue", "green", "white", "black", "orange", "purple", "teal", "pink", "gray", "yellow",
    "brown",
];

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RoomError {
    MissingRoomId,
    MissingUserId,
    UserExists,
    UserNotFound(String),
    RoomExists,
    RoomFull,
    RoomNotFound,
    InvalidPass,
    InvalidLife,
    SeatTaken(usize),
    BadRequest(String),
    BadQuery(String),
    EmptyLibrary(String),
    SourceRefused(String),
}

impl RoomError {
    pub fn code(&self) -> &'static str {
        match self {
            RoomError::MissingRoomId => "MISSING_ROOM_ID",
            RoomError::MissingUserId => "MISSING_USER_ID",
            RoomError::UserExists => "USER_EXISTS",
            RoomError::UserNotFound(_) => "USER_NOT_FOUND",
            RoomError::RoomExists => "ROOM_EXISTS",
            RoomError::RoomFull => "ROOM_FULL",
            RoomError::RoomNotFound => "ROOM_NOT_FOUND",
            RoomError::InvalidPass => "INVALID_PASS",
            RoomError::InvalidLife => "INVALID_LIFE",
            RoomError::SeatTaken(_) => "SEAT_TAKEN",
            RoomError::BadRequest(_) => "bad_request",
            RoomError::BadQuery(_) => "bad_query",
            RoomError::EmptyLibrary(_) => "empty_library",
            RoomError::SourceRefused(_) => "source_refused",
        }
    }

    pub fn http_status(&self) -> u16 {
        match self {
            RoomError::RoomNotFound | RoomError::UserNotFound(_) => 404,
            RoomError::RoomFull | RoomError::RoomExists | RoomError::UserExists => 409,
            RoomError::InvalidPass => 403,
            RoomError::MissingRoomId
            | RoomError::MissingUserId
            | RoomError::InvalidLife
            | RoomError::SeatTaken(_)
            | RoomError::BadRequest(_)
            | RoomError::BadQuery(_)
            | RoomError::EmptyLibrary(_)
            | RoomError::SourceRefused(_) => 400,
        }
    }
}

impl fmt::Display for RoomError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RoomError::MissingRoomId => write!(f, "MISSING_ROOM_ID: room id is required"),
            RoomError::MissingUserId => write!(f, "MISSING_USER_ID: user id is required"),
            RoomError::UserExists => write!(f, "USER_EXISTS: user already exists"),
            RoomError::UserNotFound(s) => write!(f, "USER_NOT_FOUND: {s}"),
            RoomError::RoomExists => write!(f, "ROOM_EXISTS: room already exists"),
            RoomError::RoomFull => write!(f, "ROOM_FULL: room is at maximum capacity"),
            RoomError::RoomNotFound => write!(f, "ROOM_NOT_FOUND: room does not exist"),
            RoomError::InvalidPass => write!(f, "INVALID_PASS: invalid room password"),
            RoomError::InvalidLife => write!(f, "INVALID_LIFE: life must be an integer between {MIN_LIFE} and {MAX_LIFE}"),
            RoomError::SeatTaken(s) => write!(f, "SEAT_TAKEN: seat {s} is already taken"),
            RoomError::BadRequest(s) => write!(f, "bad_request: {s}"),
            RoomError::BadQuery(s) => write!(f, "bad_query: {s}"),
            RoomError::EmptyLibrary(s) => write!(f, "empty_library: {s}"),
            RoomError::SourceRefused(s) => write!(f, "source_refused: {s}"),
        }
    }
}

impl std::error::Error for RoomError {}

pub type CResult<T> = std::result::Result<T, RoomError>;

// ---------------------------------------------------------------------------
// Secrets, salts, validation helpers
// ---------------------------------------------------------------------------

pub fn hash_secret(secret: &str, salt: &str) -> String {
    port_core::sha256_hex(format!("{salt}:{secret}").as_bytes())
}

pub fn room_password_salt(code: &str) -> String {
    let hash = port_core::sha256_hex(format!("port-p24-room|{code}").as_bytes());
    hash[..16].to_string()
}

pub fn user_salt(username: &str) -> String {
    let hash = port_core::sha256_hex(format!("port-p24-user|{username}").as_bytes());
    hash[..16].to_string()
}

pub fn session_token(username: &str, password_hash: &str) -> String {
    port_core::sha256_hex(format!("port-p24-session|{username}|{password_hash}").as_bytes())
}

pub fn validate_username(username: &str) -> CResult<String> {
    let u = username.trim();
    if u.len() < 2 || u.len() > 32 {
        return Err(RoomError::BadRequest(
            "username must be 2..=32 characters".into(),
        ));
    }
    if !u
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(RoomError::BadRequest(
            "username may contain letters, digits, _ and -".into(),
        ));
    }
    Ok(u.to_string())
}

pub fn validate_room_code(code: &str) -> CResult<String> {
    let c = code.trim().to_ascii_uppercase();
    if c.is_empty() {
        return Err(RoomError::MissingRoomId);
    }
    if c.len() < 3 || c.len() > 24 {
        return Err(RoomError::BadRequest(
            "room code must be 3..=24 characters".into(),
        ));
    }
    if !c
        .chars()
        .all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit() || ch == '_' || ch == '-')
    {
        return Err(RoomError::BadRequest(
            "room code may contain letters, digits, _ and -".into(),
        ));
    }
    Ok(c)
}

/// Deterministic room-code generator used by CLI/HTTP when no code is given.
pub fn generate_room_code(seed: &str, attempt: u64) -> String {
    let alphabet = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let digest = port_core::sha256_hex(format!("port-p24-code|{seed}|{attempt}").as_bytes());
    let mut code = String::new();
    for chunk in digest.as_bytes().chunks(2).take(6) {
        let byte = u8::from_str_radix(std::str::from_utf8(chunk).unwrap_or("00"), 16).unwrap_or(0);
        code.push(alphabet[(byte as usize) % alphabet.len()] as char);
    }
    code
}

pub fn validate_life(value: i64) -> CResult<i32> {
    if !(MIN_LIFE as i64..=MAX_LIFE as i64).contains(&value) {
        return Err(RoomError::InvalidLife);
    }
    Ok(value as i32)
}

pub fn normalize_color(color: &str) -> CResult<String> {
    let c = color.trim().to_ascii_lowercase();
    if c.is_empty() {
        return Err(RoomError::BadRequest("color must not be empty".into()));
    }
    if let Some(hex) = c.strip_prefix('#') {
        let valid = (hex.len() == 3 || hex.len() == 6) && hex.chars().all(|ch| ch.is_ascii_hexdigit());
        if valid {
            return Ok(c);
        }
        return Err(RoomError::BadRequest(format!("invalid hex color `{color}`")));
    }
    if SEAT_COLORS.contains(&c.as_str()) {
        return Ok(c);
    }
    Err(RoomError::BadRequest(format!(
        "unknown color `{color}`; use #rgb, #rrggbb or a named seat color"
    )))
}

pub fn canonical_name(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in canonical_name(name).chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "card".to_string()
    } else {
        trimmed
    }
}

// ---------------------------------------------------------------------------
// Card catalog (embedded authored fixture)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Card {
    pub id: String,
    pub name: String,
    pub set: String,
    #[serde(default)]
    pub set_name: String,
    #[serde(default)]
    pub collector_number: String,
    #[serde(default)]
    pub mana_cost: String,
    #[serde(default)]
    pub mana_value: f64,
    #[serde(default)]
    pub colors: Vec<String>,
    #[serde(default)]
    pub color_identity: Vec<String>,
    #[serde(default)]
    pub type_line: String,
    #[serde(default)]
    pub rarity: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Catalog {
    pub schema: String,
    #[serde(default)]
    pub attribution: String,
    pub cards: Vec<Card>,
}

impl Catalog {
    pub fn parse(raw: &str) -> Result<Self> {
        let catalog: Catalog = serde_json::from_str(raw).context("parse cards fixture JSON")?;
        if catalog.schema != CARDS_SCHEMA {
            bail!(
                "unsupported cards schema `{}` (expected `{CARDS_SCHEMA}`)",
                catalog.schema
            );
        }
        if catalog.cards.is_empty() {
            bail!("cards fixture must not be empty");
        }
        let mut ids = BTreeSet::new();
        let mut names = BTreeSet::new();
        for card in &catalog.cards {
            if card.id.trim().is_empty()
                || card.name.trim().is_empty()
                || card.set.trim().is_empty()
                || card.type_line.trim().is_empty()
            {
                bail!("card fixture row has empty id/name/set/type_line");
            }
            if !card.mana_value.is_finite() || card.mana_value < 0.0 {
                bail!("card `{}` has invalid mana_value", card.name);
            }
            if !ids.insert(card.id.clone()) {
                bail!("duplicate card id `{}`", card.id);
            }
            if !names.insert(canonical_name(&card.name)) {
                bail!("duplicate card name `{}`", card.name);
            }
        }
        Ok(catalog)
    }

    pub fn card_by_id(&self, id: &str) -> Option<&Card> {
        self.cards.iter().find(|c| c.id == id.trim())
    }

    pub fn card_by_name(&self, name: &str, set: Option<&str>) -> Option<&Card> {
        let want = canonical_name(name);
        self.cards.iter().find(|c| {
            canonical_name(&c.name) == want
                && set
                    .map(|s| s.trim().is_empty() || c.set.eq_ignore_ascii_case(s.trim()))
                    .unwrap_or(true)
        })
    }

    pub fn resolve_name(&self, name: &str, set: Option<&str>) -> Option<&Card> {
        self.card_by_name(name, set)
    }

    pub fn sets(&self) -> Vec<Value> {
        let mut map: BTreeMap<String, (String, usize)> = BTreeMap::new();
        for card in &self.cards {
            let entry = map
                .entry(card.set.clone())
                .or_insert_with(|| (card.set_name.clone(), 0));
            entry.1 += 1;
        }
        map.into_iter()
            .map(|(code, (name, count))| {
                json!({"code": code, "name": name, "card_count": count})
            })
            .collect()
    }

    pub fn set_cards(&self, set: &str) -> Vec<&Card> {
        self.cards
            .iter()
            .filter(|c| c.set.eq_ignore_ascii_case(set.trim()))
            .collect()
    }

    pub fn search(&self, query: &str) -> CResult<Vec<Card>> {
        let q = query.trim();
        if q.is_empty() {
            return Err(RoomError::BadQuery("query must not be empty".into()));
        }
        let tokens = tokenize_query(q)?;
        if tokens.is_empty() {
            return Err(RoomError::BadQuery("query must not be empty".into()));
        }
        let mut filters: Vec<Filter> = Vec::new();
        for token in tokens {
            filters.push(parse_filter(&token)?);
        }
        let mut out: Vec<Card> = self
            .cards
            .iter()
            .filter(|c| filters.iter().all(|f| f.matches(c)))
            .cloned()
            .collect();
        out.sort_by(|a, b| {
            canonical_name(&a.name)
                .cmp(&canonical_name(&b.name))
                .then(a.set.cmp(&b.set))
                .then(a.id.cmp(&b.id))
        });
        Ok(out)
    }
}

fn tokenize_query(q: &str) -> CResult<Vec<String>> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut in_quote = false;
    let mut chars = q.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '"' {
            if in_quote {
                in_quote = false;
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
            } else {
                in_quote = true;
            }
            continue;
        }
        if in_quote {
            cur.push(ch);
            continue;
        }
        if ch.is_whitespace() {
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(ch);
        }
    }
    if in_quote {
        return Err(RoomError::BadQuery("unterminated quoted phrase".into()));
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    Ok(tokens)
}

#[derive(Debug)]
enum Filter {
    NameContains(String),
    TypeContains(String),
    SetEq(String),
    ColorContains(String, bool),
    IdentityContains(String, bool),
    RarityEq(String),
    CmcCmp { op: CmpOp, value: f64 },
    Bare(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CmpOp {
    Eq,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Filter {
    fn matches(&self, card: &Card) -> bool {
        match self {
            Filter::NameContains(s) => card
                .name
                .to_ascii_lowercase()
                .contains(&s.to_ascii_lowercase()),
            Filter::TypeContains(s) => card
                .type_line
                .to_ascii_lowercase()
                .contains(&s.to_ascii_lowercase()),
            Filter::SetEq(s) => card.set.eq_ignore_ascii_case(s),
            Filter::ColorContains(s, colorless) => {
                if *colorless {
                    card.colors.is_empty()
                } else {
                    let have: BTreeSet<String> = card
                        .colors
                        .iter()
                        .map(|c| c.to_ascii_lowercase())
                        .collect();
                    s.chars()
                        .all(|ch| have.contains(&ch.to_string()))
                }
            }
            Filter::IdentityContains(s, colorless) => {
                if *colorless {
                    card.color_identity.is_empty()
                } else {
                    let have: BTreeSet<String> = card
                        .color_identity
                        .iter()
                        .map(|c| c.to_ascii_lowercase())
                        .collect();
                    s.chars()
                        .all(|ch| have.contains(&ch.to_string()))
                }
            }
            Filter::RarityEq(s) => card.rarity.eq_ignore_ascii_case(s),
            Filter::CmcCmp { op, value } => match op {
                CmpOp::Eq => (card.mana_value - value).abs() < f64::EPSILON,
                CmpOp::Lt => card.mana_value < *value,
                CmpOp::Le => card.mana_value <= *value,
                CmpOp::Gt => card.mana_value > *value,
                CmpOp::Ge => card.mana_value >= *value,
            },
            Filter::Bare(s) => {
                let needle = s.to_ascii_lowercase();
                card.name.to_ascii_lowercase().contains(&needle)
                    || card.type_line.to_ascii_lowercase().contains(&needle)
            }
        }
    }
}

fn parse_filter(token: &str) -> CResult<Filter> {
    // Comparison filters: cmc<=1, mana_value>=2, cmc=0
    for (prefix, field) in [("cmc", true), ("mv", true), ("mana_value", true)] {
        if token.to_ascii_lowercase().starts_with(prefix) {
            let rest = &token[prefix.len()..];
            let rest = rest.strip_prefix(':').unwrap_or(rest);
            if rest.is_empty() {
                break;
            }
            if token.len() > prefix.len()
                && token.as_bytes()[prefix.len()].is_ascii_alphabetic()
            {
                continue;
            }
            if let Some(oprest) = rest.strip_prefix("<=") {
                return Ok(Filter::CmcCmp { op: CmpOp::Le, value: parse_cmc(oprest)? });
            }
            if let Some(oprest) = rest.strip_prefix(">=") {
                return Ok(Filter::CmcCmp { op: CmpOp::Ge, value: parse_cmc(oprest)? });
            }
            if let Some(oprest) = rest.strip_prefix('<') {
                return Ok(Filter::CmcCmp { op: CmpOp::Lt, value: parse_cmc(oprest)? });
            }
            if let Some(oprest) = rest.strip_prefix('>') {
                return Ok(Filter::CmcCmp { op: CmpOp::Gt, value: parse_cmc(oprest)? });
            }
            if let Some(oprest) = rest.strip_prefix('=') {
                return Ok(Filter::CmcCmp { op: CmpOp::Eq, value: parse_cmc(oprest)? });
            }
            return Ok(Filter::CmcCmp { op: CmpOp::Eq, value: parse_cmc(rest)? });
        }
        let _ = field;
    }
    if let Some((prefix, value)) = token.split_once(':') {
        let value = value.trim();
        if value.is_empty() {
            return Err(RoomError::BadQuery(format!(
                "operator `{prefix}:` needs a value"
            )));
        }
        match prefix.to_ascii_lowercase().as_str() {
            "name" | "n" => Ok(Filter::NameContains(value.to_string())),
            "type" | "t" => Ok(Filter::TypeContains(value.to_string())),
            "set" | "s" => Ok(Filter::SetEq(value.to_string())),
            "color" | "c" => color_filter(value, false),
            "identity" | "id" | "ci" => color_filter(value, true),
            "rarity" | "r" => Ok(Filter::RarityEq(value.to_string())),
            "cmc" | "mv" | "mana_value" => Ok(Filter::CmcCmp {
                op: CmpOp::Eq,
                value: parse_cmc(value)?,
            }),
            other => Err(RoomError::BadQuery(format!(
                "unknown query operator `{other}:`"
            ))),
        }
    } else if token.contains('<') || token.contains('>') || token.contains('=') {
        Err(RoomError::BadQuery(format!(
            "invalid comparison token `{token}`"
        )))
    } else {
        Ok(Filter::Bare(token.to_string()))
    }
}

fn color_filter(value: &str, identity: bool) -> CResult<Filter> {
    let v = value.trim().to_ascii_lowercase();
    if v == "colorless" || v == "c" {
        return if identity {
            Ok(Filter::IdentityContains(String::new(), true))
        } else {
            Ok(Filter::ColorContains(String::new(), true))
        };
    }
    if !v.chars().all(|ch| "wubrg".contains(ch)) {
        return Err(RoomError::BadQuery(format!(
            "invalid color value `{value}`; expected w/u/b/r/g or colorless"
        )));
    }
    if identity {
        Ok(Filter::IdentityContains(v, false))
    } else {
        Ok(Filter::ColorContains(v, false))
    }
}

fn parse_cmc(raw: &str) -> CResult<f64> {
    let v: f64 = raw
        .trim()
        .parse()
        .map_err(|_| RoomError::BadQuery(format!("invalid mana value `{raw}`")))?;
    if !v.is_finite() || v < 0.0 {
        return Err(RoomError::BadQuery(format!(
            "invalid mana value `{raw}`"
        )));
    }
    Ok(v)
}

// ---------------------------------------------------------------------------
// Deck parsing and deterministic shuffle
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeckCard {
    pub name: String,
    pub qty: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collector_number: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ParsedDeck {
    pub cards: Vec<DeckCard>,
    pub unresolved: Vec<String>,
    pub total_cards: i64,
    pub main_count: i64,
    pub sideboard_count: i64,
    pub commander_count: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeckFixture {
    pub schema: String,
    #[serde(default)]
    pub attribution: String,
    pub decks: Vec<FixtureDeck>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FixtureDeck {
    pub name: String,
    pub cards: Vec<DeckCard>,
}

pub fn parse_deck_fixture(raw: &str) -> Result<DeckFixture> {
    let fixture: DeckFixture = serde_json::from_str(raw).context("parse decks fixture")?;
    if fixture.schema != DECKS_SCHEMA {
        bail!(
            "unsupported decks schema `{}` (expected `{DECKS_SCHEMA}`)",
            fixture.schema
        );
    }
    if fixture.decks.is_empty() {
        bail!("decks fixture must contain at least one deck");
    }
    for deck in &fixture.decks {
        if deck.name.trim().is_empty() {
            bail!("fixture deck name must not be empty");
        }
        if deck.cards.is_empty() {
            bail!("fixture deck `{}` has no cards", deck.name);
        }
        for card in &deck.cards {
            if card.name.trim().is_empty() || card.qty <= 0 || card.qty > 99 {
                bail!(
                    "fixture deck `{}` has invalid card `{}` qty {}",
                    deck.name,
                    card.name,
                    card.qty
                );
            }
        }
    }
    Ok(fixture)
}

fn parse_qty_token(token: &str) -> Option<i64> {
    let t = token.trim();
    let t = t.strip_prefix('x').or_else(|| t.strip_prefix('X')).unwrap_or(t);
    let t = t.strip_suffix('x').or_else(|| t.strip_suffix('X')).unwrap_or(t);
    t.parse::<i64>().ok()
}

/// Parse a plain MTG deck list (qty name, Nx name, optional (SET) number,
/// section headers Deck/Main/Sideboard/Commander, SB: prefix, comments).
pub fn parse_decklist(raw: &str, catalog: Option<&Catalog>) -> Result<ParsedDeck> {
    let mut cards: Vec<DeckCard> = Vec::new();
    let mut unresolved: Vec<String> = Vec::new();
    let mut section = "main".to_string();
    let mut any_line = false;
    for raw_line in raw.lines() {
        let line = raw_line.trim().trim_start_matches('\u{feff}');
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        let header = lower.trim_end_matches(':').trim();
        if matches!(header, "deck" | "main" | "mainboard" | "main deck") {
            section = "main".to_string();
            continue;
        }
        if matches!(header, "sideboard" | "side" | "sb") {
            section = "sideboard".to_string();
            continue;
        }
        if matches!(header, "commander" | "command zone" | "commanders") {
            section = "commander".to_string();
            continue;
        }
        let mut line_section = section.clone();
        let mut body = line;
        if let Some(rest) = lower
            .strip_prefix("sb:")
            .or_else(|| lower.strip_prefix("sideboard:"))
        {
            line_section = "sideboard".to_string();
            let offset = line.len() - rest.len();
            body = line[offset..].trim();
        }
        // Strip trailing set/collector annotations: (C21) 76 or [C21]
        let mut set_code = None;
        let mut collector_number = None;
        let mut name_part = body.to_string();
        if let (Some(open), Some(close)) = (body.find('('), body.rfind(')')) {
            if close > open {
                let inside = body[open + 1..close].trim();
                if !inside.is_empty()
                    && inside
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == ' ')
                {
                    let after = body[close + 1..].trim();
                    if after.is_empty() || after.split_whitespace().count() == 1 {
                        set_code = Some(inside.to_ascii_uppercase());
                        if !after.is_empty() {
                            collector_number = Some(after.to_string());
                        }
                        name_part = body[..open].trim().to_string();
                    }
                }
            }
        }
        let parts: Vec<&str> = name_part.split_whitespace().collect();
        if parts.is_empty() {
            continue;
        }
        let (qty, name) = if let Some(q) = parse_qty_token(parts[0]) {
            (q, parts[1..].join(" "))
        } else if let Some(q) = parts.last().and_then(|p| parse_qty_token(p)) {
            if parts.len() >= 2 && (parts[parts.len() - 1].ends_with('x')
                || parts[parts.len() - 1].ends_with('X'))
            {
                (q, parts[..parts.len() - 1].join(" "))
            } else {
                bail!("deck line `{line}` must start with a quantity (`4 Card Name`)");
            }
        } else {
            bail!("deck line `{line}` is missing a leading quantity");
        };
        if qty <= 0 || qty > 99 {
            bail!("deck line `{line}` has invalid quantity {qty} (expected 1..=99)");
        }
        let name = name.trim().to_string();
        if name.is_empty() {
            bail!("deck line `{line}` has an empty card name");
        }
        let resolved = catalog.and_then(|c| c.resolve_name(&name, set_code.as_deref()));
        let card_id = resolved.map(|c| c.id.clone());
        let display_name = resolved
            .map(|c| c.name.clone())
            .unwrap_or_else(|| name.clone());
        if catalog.is_some() && resolved.is_none() {
            if !unresolved.iter().any(|u| canonical_name(u) == canonical_name(&display_name)) {
                unresolved.push(display_name.clone());
            }
        }
        cards.push(DeckCard {
            name: display_name,
            qty,
            section: Some(line_section.clone()),
            set_code,
            collector_number,
            card_id,
        });
        any_line = true;
    }
    if !any_line || cards.is_empty() {
        bail!("deck list contains no card lines");
    }
    let total_cards = cards.iter().map(|c| c.qty).sum();
    let main_count = cards
        .iter()
        .filter(|c| c.section.as_deref().unwrap_or("main") == "main")
        .map(|c| c.qty)
        .sum();
    let sideboard_count = cards
        .iter()
        .filter(|c| c.section.as_deref() == Some("sideboard"))
        .map(|c| c.qty)
        .sum();
    let commander_count = cards
        .iter()
        .filter(|c| c.section.as_deref() == Some("commander"))
        .map(|c| c.qty)
        .sum();
    Ok(ParsedDeck {
        cards,
        unresolved,
        total_cards,
        main_count,
        sideboard_count,
        commander_count,
    })
}

pub fn deck_expanded_names(cards: &[DeckCard]) -> Vec<String> {
    let mut out = Vec::new();
    for card in cards {
        for _ in 0..card.qty.max(0) {
            out.push(card.name.clone());
        }
    }
    out
}

fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

pub fn shuffle_indices(len: usize, seed: u64) -> Vec<usize> {
    let mut order: Vec<usize> = (0..len).collect();
    let mut state = seed;
    for i in (1..len).rev() {
        let j = (splitmix64(&mut state) % (i as u64 + 1)) as usize;
        order.swap(i, j);
    }
    order
}

pub fn shuffle_names(names: &[String], seed: u64) -> Vec<String> {
    let order = shuffle_indices(names.len(), seed);
    order.into_iter().map(|i| names[i].clone()).collect()
}

// ---------------------------------------------------------------------------
// Room state, shared protocol
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum RoomKind {
    Mtgas,
    Mtgnode,
    Senseis,
}

impl RoomKind {
    pub fn parse(raw: &str) -> CResult<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "mtgas" | "p24a" | "tabletop" => Ok(RoomKind::Mtgas),
            "mtgnode" | "p24b" | "lobby" | "game" => Ok(RoomKind::Mtgnode),
            "senseis" | "senseis-top" | "p24c" | "life" | "lifecounter" => Ok(RoomKind::Senseis),
            other => Err(RoomError::BadRequest(format!(
                "unknown room kind `{other}`; expected mtgas|mtgnode|senseis"
            ))),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            RoomKind::Mtgas => "mtgas",
            RoomKind::Mtgnode => "mtgnode",
            RoomKind::Senseis => "senseis",
        }
    }

    pub fn default_max_seats(&self) -> usize {
        match self {
            RoomKind::Mtgas => 2,
            RoomKind::Mtgnode => 2,
            RoomKind::Senseis => 4,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CardInstance {
    pub id: u64,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set_code: Option<String>,
    #[serde(default)]
    pub tapped: bool,
    #[serde(default)]
    pub attacking: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attacking_target: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SeatState {
    pub seat: usize,
    pub user_id: String,
    pub name: String,
    pub color: String,
    pub life: i32,
    #[serde(default = "default_true")]
    pub alive: bool,
    #[serde(default = "default_true")]
    pub connected: bool,
    #[serde(default)]
    pub counters: BTreeMap<String, i32>,
    #[serde(default)]
    pub library: Vec<CardInstance>,
    #[serde(default)]
    pub hand: Vec<CardInstance>,
    #[serde(default)]
    pub battlefield: Vec<CardInstance>,
    #[serde(default)]
    pub graveyard: Vec<CardInstance>,
    #[serde(default)]
    pub exile: Vec<CardInstance>,
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SpectatorState {
    pub user_id: String,
    pub name: String,
    #[serde(default = "default_true")]
    pub connected: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct RoomState {
    pub code: String,
    pub name: String,
    pub kind: RoomKind,
    #[serde(default)]
    pub password_hash: Option<String>,
    #[serde(default)]
    pub password_salt: Option<String>,
    pub max_seats: usize,
    pub starting_life: i32,
    pub self_play: bool,
    pub turn_seat: usize,
    pub round: i64,
    pub reset_count: i64,
    pub next_card_id: u64,
    pub log_seq: i64,
    pub seats: Vec<SeatState>,
    #[serde(default)]
    pub spectators: Vec<SpectatorState>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LogEntry {
    pub seq: i64,
    pub actor_seat: Option<usize>,
    pub kind: String,
    pub payload: Value,
}

#[derive(Clone, Debug, Default)]
pub struct ActionOutcome {
    pub events: Vec<LogEntry>,
    pub detail: Value,
}

#[derive(Clone, Debug)]
pub struct JoinResult {
    pub seat: Option<usize>,
    pub spectator: bool,
    pub reconnect: bool,
}

impl RoomState {
    pub fn new(
        code: &str,
        name: Option<&str>,
        kind: RoomKind,
        password: Option<&str>,
        max_seats: Option<usize>,
        starting_life: Option<i64>,
        self_play: bool,
    ) -> CResult<Self> {
        let code = validate_room_code(code)?;
        let name = name
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(|n| n.to_string())
            .unwrap_or_else(|| format!("{} Room", kind.as_str()));
        let max_seats = max_seats.unwrap_or_else(|| kind.default_max_seats());
        if max_seats == 0 || max_seats > MAX_ROOM_SIZE {
            return Err(RoomError::BadRequest(format!(
                "max_seats must be 1..={MAX_ROOM_SIZE}"
            )));
        }
        let max_seats = if self_play { max_seats.max(2) } else { max_seats };
        let starting_life = validate_life(starting_life.unwrap_or(DEFAULT_LIFE as i64))?;
        let (password_hash, password_salt) = match password.map(str::trim).filter(|p| !p.is_empty()) {
            Some(pass) => {
                let salt = room_password_salt(&code);
                (Some(hash_secret(pass, &salt)), Some(salt))
            }
            None => (None, None),
        };
        Ok(RoomState {
            code,
            name,
            kind,
            password_hash,
            password_salt,
            max_seats,
            starting_life,
            self_play,
            turn_seat: 1,
            round: 1,
            reset_count: 0,
            next_card_id: 1,
            log_seq: 0,
            seats: Vec::new(),
            spectators: Vec::new(),
        })
    }

    pub fn password_required(&self) -> bool {
        self.password_hash.is_some()
    }

    pub fn verify_password(&self, provided: Option<&str>) -> CResult<()> {
        match (&self.password_hash, &self.password_salt) {
            (None, _) => Ok(()),
            (Some(expected), Some(salt)) => {
                let given = provided.unwrap_or("");
                let got = hash_secret(given, salt);
                if &got == expected {
                    Ok(())
                } else {
                    Err(RoomError::InvalidPass)
                }
            }
            (Some(_), None) => Err(RoomError::InvalidPass),
        }
    }

    fn push_log(&mut self, actor_seat: Option<usize>, kind: &str, payload: Value) -> LogEntry {
        self.log_seq += 1;
        LogEntry {
            seq: self.log_seq,
            actor_seat,
            kind: kind.to_string(),
            payload,
        }
    }

    pub fn seat(&self, seat_no: usize) -> Option<&SeatState> {
        self.seats.iter().find(|s| s.seat == seat_no)
    }

    fn seat_idx(&self, seat_no: usize) -> CResult<usize> {
        self.seats
            .iter()
            .position(|s| s.seat == seat_no)
            .ok_or_else(|| RoomError::UserNotFound(format!("seat {seat_no} not found")))
    }

    fn resolve_seat(&self, seat: Option<usize>, user_id: Option<&str>) -> CResult<usize> {
        if let Some(s) = seat {
            return self.seat_idx(s);
        }
        if let Some(uid) = user_id.map(str::trim).filter(|u| !u.is_empty()) {
            return self
                .seats
                .iter()
                .position(|s| s.user_id == uid)
                .ok_or_else(|| RoomError::UserNotFound(format!("user `{uid}` not in room")));
        }
        Err(RoomError::MissingUserId)
    }

    pub fn users_senseis(&self, except_user_id: Option<&str>) -> Vec<Value> {
        self.seats
            .iter()
            .filter(|s| except_user_id.map(|u| s.user_id != u).unwrap_or(true))
            .map(|s| {
                json!({
                    "userId": s.user_id,
                    "life": s.life,
                    "name": s.name,
                    "seat": s.seat,
                    "spectatorMode": false
                })
            })
            .chain(
                self.spectators
                    .iter()
                    .filter(|s| except_user_id.map(|u| s.user_id != u).unwrap_or(true))
                    .map(|s| {
                        json!({
                            "userId": s.user_id,
                            "life": Value::Null,
                            "name": s.name,
                            "seat": Value::Null,
                            "spectatorMode": true
                        })
                    }),
            )
            .collect()
    }

    pub fn join(
        &mut self,
        user_id: &str,
        name: Option<&str>,
        life: Option<i64>,
        seat: Option<usize>,
        spectator: bool,
        password: Option<&str>,
    ) -> CResult<(JoinResult, Vec<LogEntry>)> {
        let user_id = user_id.trim();
        if user_id.is_empty() {
            return Err(RoomError::MissingUserId);
        }
        self.verify_password(password)?;
        let mut events = Vec::new();
        let default_name = |seat_no: usize| format!("Player {seat_no}");
        if spectator {
            if let Some(existing) = self.spectators.iter_mut().find(|s| s.user_id == user_id) {
                existing.connected = true;
                if let Some(n) = name.map(str::trim).filter(|n| !n.is_empty()) {
                    existing.name = n.to_string();
                }
                let existing_name = existing.name.clone();
                events.push(self.push_log(
                    None,
                    "spectator_reconnected",
                    json!({"user_id": user_id, "name": existing_name}),
                ));
                return Ok((
                    JoinResult {
                        seat: None,
                        spectator: true,
                        reconnect: true,
                    },
                    events,
                ));
            }
            if self.seats.iter().any(|s| s.user_id == user_id)
                || self.spectators.iter().any(|s| s.user_id == user_id)
            {
                return Err(RoomError::UserExists);
            }
            let display = name
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .unwrap_or("Spectator")
                .to_string();
            self.spectators.push(SpectatorState {
                user_id: user_id.to_string(),
                name: display.clone(),
                connected: true,
            });
            events.push(self.push_log(
                None,
                "spectator_joined",
                json!({"user_id": user_id, "name": display}),
            ));
            return Ok((
                JoinResult {
                    seat: None,
                    spectator: true,
                    reconnect: false,
                },
                events,
            ));
        }
        // Reconnect an existing seat (preserves life and zones).
        let existing = if let Some(wanted) = seat {
            self.seats
                .iter()
                .position(|s| s.seat == wanted && s.user_id == user_id)
                .or_else(|| {
                    if self.self_play {
                        self.seats.iter().position(|s| s.seat == wanted)
                    } else {
                        None
                    }
                })
        } else {
            self.seats.iter().position(|s| s.user_id == user_id)
        };
        if let Some(idx) = existing {
            let seat_no = self.seats[idx].seat;
            self.seats[idx].connected = true;
            if let Some(n) = name.map(str::trim).filter(|n| !n.is_empty()) {
                self.seats[idx].name = n.to_string();
            }
            let display = self.seats[idx].name.clone();
            events.push(self.push_log(
                Some(seat_no),
                "player_reconnected",
                json!({"seat": seat_no, "user_id": user_id, "name": display}),
            ));
            return Ok((
                JoinResult {
                    seat: Some(seat_no),
                    spectator: false,
                    reconnect: true,
                },
                events,
            ));
        }
        if self.seats.len() >= self.max_seats {
            return Err(RoomError::RoomFull);
        }
        let seat_no = match seat {
            Some(s) => {
                if s == 0 || s > self.max_seats {
                    return Err(RoomError::BadRequest(format!(
                        "seat must be 1..={}",
                        self.max_seats
                    )));
                }
                if self.seats.iter().any(|x| x.seat == s) {
                    return Err(RoomError::SeatTaken(s));
                }
                s
            }
            None => {
                let mut free = None;
                for s in 1..=self.max_seats {
                    if !self.seats.iter().any(|x| x.seat == s) {
                        free = Some(s);
                        break;
                    }
                }
                free.ok_or(RoomError::RoomFull)?
            }
        };
        let life = validate_life(life.unwrap_or(self.starting_life as i64))?;
        let display = name
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(|n| n.to_string())
            .unwrap_or_else(|| default_name(seat_no));
        let color = COLOR_PALETTE[(seat_no - 1) % COLOR_PALETTE.len()].to_string();
        self.seats.push(SeatState {
            seat: seat_no,
            user_id: user_id.to_string(),
            name: display.clone(),
            color,
            life,
            alive: true,
            connected: true,
            counters: BTreeMap::new(),
            library: Vec::new(),
            hand: Vec::new(),
            battlefield: Vec::new(),
            graveyard: Vec::new(),
            exile: Vec::new(),
        });
        self.seats.sort_by_key(|s| s.seat);
        events.push(self.push_log(
            Some(seat_no),
            "player_joined",
            json!({"seat": seat_no, "user_id": user_id, "name": display, "life": life}),
        ));
        Ok((
            JoinResult {
                seat: Some(seat_no),
                spectator: false,
                reconnect: false,
            },
            events,
        ))
    }

    /// Add the mirrored second seat for mtgnode's self-play/debug zone.
    pub fn add_self_play_mirror(&mut self) -> CResult<(usize, LogEntry)> {
        if !self.self_play {
            return Err(RoomError::BadRequest(
                "mirror seat is only available in self-play rooms".into(),
            ));
        }
        let first = self
            .seats
            .first()
            .cloned()
            .ok_or_else(|| RoomError::BadRequest("self-play room needs a creator seat".into()))?;
        if self.seats.len() >= self.max_seats {
            return Err(RoomError::RoomFull);
        }
        let seat_no = (1..=self.max_seats)
            .find(|s| !self.seats.iter().any(|x| x.seat == *s))
            .ok_or(RoomError::RoomFull)?;
        let user_id = format!("{}#2", first.user_id);
        let name = "Player 2".to_string();
        let color = COLOR_PALETTE[(seat_no - 1) % COLOR_PALETTE.len()].to_string();
        self.seats.push(SeatState {
            seat: seat_no,
            user_id: user_id.clone(),
            name: name.clone(),
            color,
            life: self.starting_life,
            alive: true,
            connected: true,
            counters: BTreeMap::new(),
            library: Vec::new(),
            hand: Vec::new(),
            battlefield: Vec::new(),
            graveyard: Vec::new(),
            exile: Vec::new(),
        });
        self.seats.sort_by_key(|s| s.seat);
        let event = self.push_log(
            Some(seat_no),
            "player_joined",
            json!({"seat": seat_no, "user_id": user_id, "name": name, "life": self.starting_life, "mirror": true}),
        );
        Ok((seat_no, event))
    }

    pub fn leave(
        &mut self,
        user_id: Option<&str>,
        seat: Option<usize>,
    ) -> CResult<(Value, Vec<LogEntry>)> {
        let mut events = Vec::new();
        if let Some(s) = seat {
            let idx = self.seat_idx(s)?;
            if let Some(uid) = user_id.map(str::trim).filter(|u| !u.is_empty()) {
                if self.seats[idx].user_id != uid && !self.self_play {
                    return Err(RoomError::UserNotFound(format!(
                        "user `{uid}` is not seated at {s}"
                    )));
                }
            }
            self.seats[idx].connected = false;
            let payload = json!({"seat": s, "user_id": self.seats[idx].user_id, "name": self.seats[idx].name});
            events.push(self.push_log(Some(s), "player_left", payload.clone()));
            return Ok((payload, events));
        }
        let uid = user_id
            .map(str::trim)
            .filter(|u| !u.is_empty())
            .ok_or(RoomError::MissingUserId)?;
        if let Some(idx) = self.seats.iter().position(|s| s.user_id == uid) {
            let seat_no = self.seats[idx].seat;
            self.seats[idx].connected = false;
            let payload = json!({"seat": seat_no, "user_id": uid, "name": self.seats[idx].name});
            events.push(self.push_log(Some(seat_no), "player_left", payload.clone()));
            return Ok((payload, events));
        }
        if let Some(idx) = self.spectators.iter().position(|s| s.user_id == uid) {
            let spec = self.spectators.remove(idx);
            let payload = json!({"seat": Value::Null, "user_id": uid, "name": spec.name, "spectator": true});
            events.push(self.push_log(None, "spectator_left", payload.clone()));
            return Ok((payload, events));
        }
        Err(RoomError::UserNotFound(format!("user `{uid}` not in room")))
    }

    pub fn to_json(&self) -> Value {
        let seats: Vec<Value> = self
            .seats
            .iter()
            .map(|s| {
                json!({
                    "seat": s.seat,
                    "user_id": s.user_id,
                    "name": s.name,
                    "color": s.color,
                    "life": s.life,
                    "alive": s.alive,
                    "connected": s.connected,
                    "counters": s.counters,
                    "hand": s.hand,
                    "battlefield": s.battlefield,
                    "graveyard": s.graveyard,
                    "exile": s.exile,
                    "library": s.library,
                    "hand_count": s.hand.len(),
                    "battlefield_count": s.battlefield.len(),
                    "graveyard_count": s.graveyard.len(),
                    "exile_count": s.exile.len(),
                    "library_count": s.library.len()
                })
            })
            .collect();
        json!({
            "object": "room",
            "code": self.code,
            "roomId": self.code,
            "name": self.name,
            "kind": self.kind.as_str(),
            "password_required": self.password_required(),
            "max_seats": self.max_seats,
            "starting_life": self.starting_life,
            "self_play": self.self_play,
            "turn_seat": self.turn_seat,
            "round": self.round,
            "reset_count": self.reset_count,
            "log_seq": self.log_seq,
            "share_path": format!("/r/{}", self.code),
            "share_url": format!("/r/{}", self.code),
            "seats": seats,
            "spectators": self.spectators
        })
    }

    pub fn lobby_json(&self) -> Value {
        json!({
            "roomId": self.code,
            "code": self.code,
            "name": self.name,
            "kind": self.kind.as_str(),
            "userCount": self.seats.iter().filter(|s| s.connected).count(),
            "seatCount": self.seats.len(),
            "spectatorCount": self.spectators.iter().filter(|s| s.connected).count(),
            "maxSeats": self.max_seats,
            "isPrivate": self.password_required(),
            "full": self.seats.len() >= self.max_seats,
            "selfPlay": self.self_play,
            "turnSeat": self.turn_seat,
            "round": self.round,
            "sharePath": format!("/r/{}", self.code)
        })
    }

    pub fn apply_action(&mut self, req: &ActionRequest) -> CResult<ActionOutcome> {
        let action = normalize_action(&req.action);
        match action.as_str() {
            "INCREMENT_LIFE" | "INC_LIFE" | "LIFE_UP" | "PLUS_LIFE" => {
                self.act_life_delta(req, 1)
            }
            "DECREMENT_LIFE" | "DEC_LIFE" | "LIFE_DOWN" | "MINUS_LIFE" => {
                self.act_life_delta(req, -1)
            }
            "SET_LIFE" | "SET_LIFE_REQUEST" => self.act_set_life(req),
            "RESET_LIFE" | "RESET_GAME" | "RESET_ROOM" | "RESTART_GAME" => self.act_reset(req),
            "NEXT_TURN" | "TURN_NEXT" | "ADVANCE_TURN" => self.act_next_turn(req),
            "SET_TURN" => self.act_set_turn(req),
            "SEAT_UPDATE" | "UPDATE_SEAT" | "UPDATE_SETTINGS" | "SETTINGS" => {
                self.act_seat_update(req)
            }
            "COUNTER" | "SET_COUNTER" | "UPDATE_COUNTER" => self.act_counter(req),
            "CHAT" | "SAY" => self.act_chat(req),
            "DRAW" | "DRAW_CARD" => self.act_draw(req),
            "SHUFFLE" | "SHUFFLE_LIBRARY" => self.act_shuffle(req),
            "LOAD_DECK" | "START_DECK" | "DEAL_DECK" => self.act_load_deck(req),
            "PLAY" | "PLAY_CARD" => self.act_play(req),
            "MOVE_CARD" | "MOVE" | "DRAG_DROP" | "DROP_CARD" => self.act_move_card(req),
            "TAP" | "TAP_CARD" => self.act_tap(req, None),
            "UNTAP" | "UNTAP_CARD" => self.act_tap(req, Some(false)),
            "ATTACK" | "DECLARE_ATTACKER" | "ATTACK_CARD" => self.act_attack(req),
            "UNATTACK" => self.act_unattack(req),
            "PRESENCE" | "PING" | "RECONNECT" => self.act_presence(req),
            other => Err(RoomError::BadRequest(format!(
                "unknown action `{other}`"
            ))),
        }
    }

    fn act_life_delta(&mut self, req: &ActionRequest, sign: i64) -> CResult<ActionOutcome> {
        let idx = self.resolve_seat(req.seat, req.user_id.as_deref())?;
        let magnitude = req.delta.or(req.value).unwrap_or(1);
        if magnitude <= 0 || magnitude > 10_000 {
            return Err(RoomError::InvalidLife);
        }
        let delta = sign * magnitude;
        let new_life = validate_life(self.seats[idx].life as i64 + delta)?;
        let old = self.seats[idx].life;
        self.seats[idx].life = new_life;
        let seat_no = self.seats[idx].seat;
        let name = self.seats[idx].name.clone();
        let payload = json!({
            "seat": seat_no,
            "name": name,
            "life": new_life,
            "previous_life": old,
            "delta": new_life - old
        });
        let event = self.push_log(Some(seat_no), "life_changed", payload.clone());
        Ok(ActionOutcome {
            events: vec![event],
            detail: payload,
        })
    }

    fn act_set_life(&mut self, req: &ActionRequest) -> CResult<ActionOutcome> {
        let idx = self.resolve_seat(req.seat, req.user_id.as_deref())?;
        let value = req.value.ok_or(RoomError::InvalidLife)?;
        let new_life = validate_life(value)?;
        let old = self.seats[idx].life;
        self.seats[idx].life = new_life;
        let seat_no = self.seats[idx].seat;
        let name = self.seats[idx].name.clone();
        let payload = json!({
            "seat": seat_no,
            "name": name,
            "life": new_life,
            "previous_life": old,
            "delta": new_life - old
        });
        let event = self.push_log(Some(seat_no), "life_changed", payload.clone());
        Ok(ActionOutcome {
            events: vec![event],
            detail: payload,
        })
    }

    fn act_reset(&mut self, _req: &ActionRequest) -> CResult<ActionOutcome> {
        for seat in &mut self.seats {
            seat.life = self.starting_life;
            seat.alive = true;
            seat.counters.clear();
            seat.library.clear();
            seat.hand.clear();
            seat.battlefield.clear();
            seat.graveyard.clear();
            seat.exile.clear();
        }
        self.reset_count += 1;
        self.round = 1;
        self.turn_seat = self
            .seats
            .iter()
            .find(|s| s.alive)
            .map(|s| s.seat)
            .unwrap_or(1);
        let payload = json!({
            "starting_life": self.starting_life,
            "reset_count": self.reset_count,
            "turn_seat": self.turn_seat,
            "round": self.round
        });
        let event = self.push_log(None, "game_reset", payload.clone());
        Ok(ActionOutcome {
            events: vec![event],
            detail: payload,
        })
    }

    fn act_next_turn(&mut self, _req: &ActionRequest) -> CResult<ActionOutcome> {
        if self.seats.is_empty() {
            return Err(RoomError::UserNotFound("room has no seats".into()));
        }
        let seat_nos: Vec<usize> = self.seats.iter().map(|s| s.seat).collect();
        let current_pos = seat_nos
            .iter()
            .position(|s| *s == self.turn_seat)
            .unwrap_or(seat_nos.len() - 1);
        let next_pos = (current_pos + 1) % seat_nos.len();
        if next_pos <= current_pos {
            self.round += 1;
        }
        self.turn_seat = seat_nos[next_pos];
        let payload = json!({
            "turn_seat": self.turn_seat,
            "round": self.round
        });
        let event = self.push_log(
            Some(self.turn_seat),
            "turn_changed",
            json!({"seat": self.turn_seat, "round": self.round}),
        );
        Ok(ActionOutcome {
            events: vec![event],
            detail: payload,
        })
    }

    fn act_set_turn(&mut self, req: &ActionRequest) -> CResult<ActionOutcome> {
        let idx = self.resolve_seat(req.seat, req.user_id.as_deref())?;
        let seat_no = self.seats[idx].seat;
        self.turn_seat = seat_no;
        let event = self.push_log(
            Some(seat_no),
            "turn_changed",
            json!({"seat": seat_no, "round": self.round}),
        );
        Ok(ActionOutcome {
            events: vec![event],
            detail: json!({"seat": seat_no, "round": self.round}),
        })
    }

    fn act_seat_update(&mut self, req: &ActionRequest) -> CResult<ActionOutcome> {
        let idx = self.resolve_seat(req.seat, req.user_id.as_deref())?;
        let mut changed = Vec::new();
        if let Some(raw_name) = req.name.as_deref() {
            let name = raw_name.trim();
            if name.is_empty() || name.chars().count() > 40 {
                return Err(RoomError::BadRequest(
                    "player name must be 1..=40 characters".into(),
                ));
            }
            self.seats[idx].name = name.to_string();
            changed.push("name");
        }
        if let Some(raw_color) = req.color.as_deref() {
            let color = normalize_color(raw_color)?;
            self.seats[idx].color = color;
            changed.push("color");
        }
        if changed.is_empty() {
            return Err(RoomError::BadRequest(
                "seat update needs `name` and/or `color`".into(),
            ));
        }
        let seat_no = self.seats[idx].seat;
        let payload = json!({
            "seat": seat_no,
            "name": self.seats[idx].name,
            "color": self.seats[idx].color,
            "changed": changed
        });
        let event = self.push_log(Some(seat_no), "seat_updated", payload.clone());
        Ok(ActionOutcome {
            events: vec![event],
            detail: payload,
        })
    }

    fn act_counter(&mut self, req: &ActionRequest) -> CResult<ActionOutcome> {
        let idx = self.resolve_seat(req.seat, req.user_id.as_deref())?;
        let raw_name = req
            .name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .ok_or_else(|| RoomError::BadRequest("counter `name` is required".into()))?;
        if raw_name.len() > 24
            || !raw_name
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' || ch == ' ')
        {
            return Err(RoomError::BadRequest(
                "counter name may contain letters, digits, spaces, _ and - (max 24)".into(),
            ));
        }
        let counter_name = raw_name.to_ascii_lowercase();
        let seat_no = self.seats[idx].seat;
        let old = *self.seats[idx].counters.get(&counter_name).unwrap_or(&0);
        let new_value = if let Some(v) = req.value {
            validate_counter(v)?
        } else {
            let delta = req.delta.unwrap_or(1);
            if delta == 0 || delta.unsigned_abs() > 10_000 {
                return Err(RoomError::BadRequest(
                    "counter delta must be non-zero and within 10000".into(),
                ));
            }
            validate_counter(old as i64 + delta)?
        };
        self.seats[idx]
            .counters
            .insert(counter_name.clone(), new_value);
        let payload = json!({
            "seat": seat_no,
            "name": counter_name,
            "value": new_value,
            "previous_value": old
        });
        let event = self.push_log(Some(seat_no), "counter_changed", payload.clone());
        Ok(ActionOutcome {
            events: vec![event],
            detail: payload,
        })
    }

    fn act_chat(&mut self, req: &ActionRequest) -> CResult<ActionOutcome> {
        let text = req
            .text
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .ok_or_else(|| RoomError::BadRequest("chat `text` is required".into()))?;
        if text.chars().count() > 500 {
            return Err(RoomError::BadRequest(
                "chat text must be at most 500 characters".into(),
            ));
        }
        let (seat_no, name, spectator) = match self.resolve_seat(req.seat, req.user_id.as_deref()) {
            Ok(idx) => (
                Some(self.seats[idx].seat),
                self.seats[idx].name.clone(),
                false,
            ),
            Err(err) => {
                if let Some(uid) = req.user_id.as_deref() {
                    if let Some(spec) = self.spectators.iter().find(|s| s.user_id == uid.trim()) {
                        (None, spec.name.clone(), true)
                    } else {
                        return Err(err);
                    }
                } else {
                    return Err(err);
                }
            }
        };
        let payload = json!({
            "seat": seat_no,
            "name": name,
            "text": text,
            "spectator": spectator
        });
        let event = self.push_log(seat_no, "chat", payload.clone());
        Ok(ActionOutcome {
            events: vec![event],
            detail: payload,
        })
    }

    fn act_draw(&mut self, req: &ActionRequest) -> CResult<ActionOutcome> {
        let idx = self.resolve_seat(req.seat, req.user_id.as_deref())?;
        let n = req.n.unwrap_or(1);
        if n == 0 || n > 20 {
            return Err(RoomError::BadRequest("draw count must be 1..=20".into()));
        }
        if self.seats[idx].library.len() < n {
            return Err(RoomError::EmptyLibrary(format!(
                "seat {} library has only {} card(s)",
                self.seats[idx].seat,
                self.seats[idx].library.len()
            )));
        }
        let seat_no = self.seats[idx].seat;
        let name = self.seats[idx].name.clone();
        let mut events = Vec::new();
        let mut drawn = Vec::new();
        for _ in 0..n {
            let card = self.seats[idx].library.remove(0);
            let card_name = card.name.clone();
            drawn.push(card_name.clone());
            self.seats[idx].hand.push(card);
            events.push(self.push_log(
                Some(seat_no),
                "card_drawn",
                json!({"seat": seat_no, "name": name, "card": card_name}),
            ));
        }
        let payload = json!({"seat": seat_no, "drawn": drawn, "count": n});
        Ok(ActionOutcome {
            events,
            detail: payload,
        })
    }

    fn act_shuffle(&mut self, req: &ActionRequest) -> CResult<ActionOutcome> {
        let idx = self.resolve_seat(req.seat, req.user_id.as_deref())?;
        let seed = req.seed.unwrap_or(1);
        let len = self.seats[idx].library.len();
        let order = shuffle_indices(len, seed);
        let old = self.seats[idx].library.clone();
        self.seats[idx].library = order
            .into_iter()
            .map(|i| old[i].clone())
            .collect();
        let names: Vec<String> = self.seats[idx]
            .library
            .iter()
            .map(|c| c.name.clone())
            .collect();
        let seat_no = self.seats[idx].seat;
        let payload = json!({
            "seat": seat_no,
            "seed": seed,
            "count": len,
            "order": names
        });
        let event = self.push_log(Some(seat_no), "library_shuffled", payload.clone());
        Ok(ActionOutcome {
            events: vec![event],
            detail: payload,
        })
    }

    fn act_load_deck(&mut self, req: &ActionRequest) -> CResult<ActionOutcome> {
        let idx = self.resolve_seat(req.seat, req.user_id.as_deref())?;
        let cards = req
            .deck_cards
            .as_ref()
            .filter(|c| !c.is_empty())
            .ok_or_else(|| RoomError::BadRequest("deck cards are required".into()))?;
        let seed = req.seed.unwrap_or(1);
        let mut instances: Vec<CardInstance> = Vec::new();
        let expanded = deck_expanded_names(cards);
        for name in &expanded {
            let set_code = cards
                .iter()
                .find(|c| &c.name == name)
                .and_then(|c| c.set_code.clone());
            let id = self.next_card_id;
            self.next_card_id += 1;
            instances.push(CardInstance {
                id,
                name: name.clone(),
                set_code,
                tapped: false,
                attacking: false,
                attacking_target: None,
                x: None,
                y: None,
            });
        }
        let order = shuffle_indices(instances.len(), seed);
        let shuffled: Vec<CardInstance> = order.into_iter().map(|i| instances[i].clone()).collect();
        let count = shuffled.len();
        let out_names: Vec<String> = shuffled.iter().map(|c| c.name.clone()).collect();
        let seat_no = self.seats[idx].seat;
        {
            let seat = &mut self.seats[idx];
            seat.library = shuffled;
            seat.hand.clear();
            seat.battlefield.clear();
            seat.graveyard.clear();
            seat.exile.clear();
        }
        let payload = json!({
            "seat": seat_no,
            "deck_id": req.deck_id,
            "seed": seed,
            "count": count,
            "order": out_names
        });
        let event = self.push_log(Some(seat_no), "deck_loaded", payload.clone());
        Ok(ActionOutcome {
            events: vec![event],
            detail: payload,
        })
    }

    fn act_play(&mut self, req: &ActionRequest) -> CResult<ActionOutcome> {
        let idx = self.resolve_seat(req.seat, req.user_id.as_deref())?;
        let pos = find_in_zone(&self.seats[idx].hand, req.card_id, req.card.as_deref())
            .ok_or_else(|| RoomError::BadRequest("card not found in hand".into()))?;
        let card = self.seats[idx].hand.remove(pos);
        let seat_no = self.seats[idx].seat;
        let card_id = card.id;
        let card_name = card.name.clone();
        let mut card = card;
        card.tapped = false;
        card.attacking = false;
        card.attacking_target = None;
        self.seats[idx].battlefield.push(card);
        let payload = json!({
            "seat": seat_no,
            "card": card_name,
            "card_id": card_id,
            "from": "hand",
            "to": "battlefield"
        });
        let event = self.push_log(Some(seat_no), "card_played", payload.clone());
        Ok(ActionOutcome {
            events: vec![event],
            detail: payload,
        })
    }

    fn act_move_card(&mut self, req: &ActionRequest) -> CResult<ActionOutcome> {
        let idx = self.resolve_seat(req.seat, req.user_id.as_deref())?;
        let zone = req
            .zone
            .as_deref()
            .map(str::trim)
            .filter(|z| !z.is_empty())
            .ok_or_else(|| RoomError::BadRequest("target `zone` is required".into()))?;
        let zone_l = zone.to_ascii_lowercase();
        if !matches!(
            zone_l.as_str(),
            "hand" | "battlefield" | "graveyard" | "exile" | "library"
        ) {
            return Err(RoomError::BadRequest(format!(
                "unknown zone `{zone}`; expected hand|battlefield|graveyard|exile|library"
            )));
        }
        let seat_no = self.seats[idx].seat;
        let (from_zone, mut card) = remove_from_zones(&mut self.seats[idx], req.card_id, req.card.as_deref())
            .ok_or_else(|| RoomError::BadRequest("card not found in seat zones".into()))?;
        if let Some(x) = req.x {
            card.x = Some(x);
        }
        if let Some(y) = req.y {
            card.y = Some(y);
        }
        if zone_l != "battlefield" {
            card.tapped = false;
            card.attacking = false;
            card.attacking_target = None;
            card.x = None;
            card.y = None;
        }
        let seat = &mut self.seats[idx];
        match zone_l.as_str() {
            "hand" => seat.hand.push(card),
            "battlefield" => seat.battlefield.push(card),
            "graveyard" => seat.graveyard.push(card),
            "exile" => seat.exile.push(card),
            "library" => seat.library.insert(0, card),
            _ => unreachable!(),
        }
        let moved = match zone_l.as_str() {
            "hand" => &seat.hand[seat.hand.len() - 1],
            "battlefield" => &seat.battlefield[seat.battlefield.len() - 1],
            "graveyard" => &seat.graveyard[seat.graveyard.len() - 1],
            "exile" => &seat.exile[seat.exile.len() - 1],
            _ => &seat.library[0],
        };
        let payload = json!({
            "seat": seat_no,
            "card": moved.name,
            "card_id": moved.id,
            "from": from_zone,
            "to": zone_l,
            "x": moved.x,
            "y": moved.y
        });
        let event = self.push_log(Some(seat_no), "card_moved", payload.clone());
        Ok(ActionOutcome {
            events: vec![event],
            detail: payload,
        })
    }

    fn act_tap(&mut self, req: &ActionRequest, force: Option<bool>) -> CResult<ActionOutcome> {
        let idx = self.resolve_seat(req.seat, req.user_id.as_deref())?;
        let pos = find_in_zone(&self.seats[idx].battlefield, req.card_id, req.card.as_deref())
            .ok_or_else(|| RoomError::BadRequest("card not found on battlefield".into()))?;
        let new_tapped = force.unwrap_or(!self.seats[idx].battlefield[pos].tapped);
        self.seats[idx].battlefield[pos].tapped = new_tapped;
        let seat_no = self.seats[idx].seat;
        let card_id = self.seats[idx].battlefield[pos].id;
        let card = self.seats[idx].battlefield[pos].name.clone();
        let payload = json!({
            "seat": seat_no,
            "card": card,
            "card_id": card_id,
            "tapped": new_tapped
        });
        let event = self.push_log(Some(seat_no), "card_tapped", payload.clone());
        Ok(ActionOutcome {
            events: vec![event],
            detail: payload,
        })
    }

    fn act_attack(&mut self, req: &ActionRequest) -> CResult<ActionOutcome> {
        let idx = self.resolve_seat(req.seat, req.user_id.as_deref())?;
        let seat_no = self.seats[idx].seat;
        let target = req
            .target
            .ok_or_else(|| RoomError::BadRequest("attack `target` seat is required".into()))?;
        if target == seat_no {
            return Err(RoomError::BadRequest(
                "a seat cannot attack itself".into(),
            ));
        }
        let target_idx = self.seat_idx(target)?;
        if !self.seats[target_idx].alive {
            return Err(RoomError::BadRequest(format!(
                "target seat {target} is not alive"
            )));
        }
        let pos = find_in_zone(&self.seats[idx].battlefield, req.card_id, req.card.as_deref())
            .ok_or_else(|| RoomError::BadRequest("card not found on battlefield".into()))?;
        {
            let card = &mut self.seats[idx].battlefield[pos];
            card.attacking = true;
            card.attacking_target = Some(target);
        }
        let card_id = self.seats[idx].battlefield[pos].id;
        let card = self.seats[idx].battlefield[pos].name.clone();
        let payload = json!({
            "seat": seat_no,
            "card": card,
            "card_id": card_id,
            "target": target
        });
        let event = self.push_log(Some(seat_no), "card_attacked", payload.clone());
        Ok(ActionOutcome {
            events: vec![event],
            detail: payload,
        })
    }

    fn act_unattack(&mut self, req: &ActionRequest) -> CResult<ActionOutcome> {
        let idx = self.resolve_seat(req.seat, req.user_id.as_deref())?;
        let pos = find_in_zone(&self.seats[idx].battlefield, req.card_id, req.card.as_deref())
            .ok_or_else(|| RoomError::BadRequest("card not found on battlefield".into()))?;
        self.seats[idx].battlefield[pos].attacking = false;
        self.seats[idx].battlefield[pos].attacking_target = None;
        let seat_no = self.seats[idx].seat;
        let card_id = self.seats[idx].battlefield[pos].id;
        let card = self.seats[idx].battlefield[pos].name.clone();
        let payload = json!({"seat": seat_no, "card": card, "card_id": card_id, "target": Value::Null});
        let event = self.push_log(Some(seat_no), "card_attacked", payload.clone());
        Ok(ActionOutcome {
            events: vec![event],
            detail: payload,
        })
    }

    fn act_presence(&mut self, req: &ActionRequest) -> CResult<ActionOutcome> {
        if let Some(seat_no) = req.seat {
            let idx = self.seat_idx(seat_no)?;
            self.seats[idx].connected = true;
            let payload = json!({"seat": seat_no, "connected": true});
            let event = self.push_log(Some(seat_no), "presence", payload.clone());
            return Ok(ActionOutcome {
                events: vec![event],
                detail: payload,
            });
        }
        if let Some(uid) = req.user_id.as_deref() {
            if let Some(idx) = self.seats.iter().position(|s| s.user_id == uid.trim()) {
                self.seats[idx].connected = true;
                let seat_no = self.seats[idx].seat;
                let payload = json!({"seat": seat_no, "connected": true});
                let event = self.push_log(Some(seat_no), "presence", payload.clone());
                return Ok(ActionOutcome {
                    events: vec![event],
                    detail: payload,
                });
            }
            if let Some(spec) = self.spectators.iter_mut().find(|s| s.user_id == uid.trim()) {
                spec.connected = true;
                let payload = json!({"seat": Value::Null, "connected": true, "spectator": true});
                let event = self.push_log(None, "presence", payload.clone());
                return Ok(ActionOutcome {
                    events: vec![event],
                    detail: payload,
                });
            }
            return Err(RoomError::UserNotFound(format!(
                "user `{uid}` not in room"
            )));
        }
        Err(RoomError::MissingUserId)
    }
}

fn validate_counter(value: i64) -> CResult<i32> {
    if !(-9999..=9999).contains(&value) {
        return Err(RoomError::BadRequest(
            "counter value must be between -9999 and 9999".into(),
        ));
    }
    Ok(value as i32)
}

fn normalize_action(action: &str) -> String {
    action
        .trim()
        .to_ascii_uppercase()
        .replace([' ', '-'], "_")
}

fn find_in_zone(zone: &[CardInstance], card_id: Option<u64>, name: Option<&str>) -> Option<usize> {
    if let Some(id) = card_id {
        if let Some(pos) = zone.iter().position(|c| c.id == id) {
            return Some(pos);
        }
    }
    if let Some(n) = name.map(str::trim).filter(|n| !n.is_empty()) {
        let want = canonical_name(n);
        if let Some(pos) = zone.iter().position(|c| canonical_name(&c.name) == want) {
            return Some(pos);
        }
    }
    None
}

fn remove_from_zones(
    seat: &mut SeatState,
    card_id: Option<u64>,
    name: Option<&str>,
) -> Option<(String, CardInstance)> {
    let zones: [(&str, &mut Vec<CardInstance>); 5] = [
        ("hand", &mut seat.hand),
        ("battlefield", &mut seat.battlefield),
        ("graveyard", &mut seat.graveyard),
        ("exile", &mut seat.exile),
        ("library", &mut seat.library),
    ];
    for (zone_name, zone) in zones {
        if let Some(pos) = find_in_zone(zone, card_id, name) {
            let card = zone.remove(pos);
            return Some((zone_name.to_string(), card));
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Action request parsing (shared HTTP/WS/CLI shape)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ActionRequest {
    pub action: String,
    pub seat: Option<usize>,
    pub user_id: Option<String>,
    pub value: Option<i64>,
    pub delta: Option<i64>,
    pub n: Option<usize>,
    pub name: Option<String>,
    pub color: Option<String>,
    pub card: Option<String>,
    pub card_id: Option<u64>,
    pub zone: Option<String>,
    pub target: Option<usize>,
    pub text: Option<String>,
    pub seed: Option<u64>,
    pub deck_id: Option<i64>,
    pub password: Option<String>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub flag: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deck_cards: Option<Vec<DeckCard>>,
    #[serde(default)]
    pub spectator: bool,
}

fn parse_opt_i64(v: Option<&Value>, key: &str, life_field: bool) -> CResult<Option<i64>> {
    let Some(val) = v else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    if let Some(i) = val.as_i64() {
        return Ok(Some(i));
    }
    if let Some(f) = val.as_f64() {
        if f.is_finite() {
            return Ok(Some(f.trunc() as i64));
        }
    }
    if let Some(s) = val.as_str() {
        if let Ok(i) = s.trim().parse::<i64>() {
            return Ok(Some(i));
        }
        if let Ok(f) = s.trim().parse::<f64>() {
            if f.is_finite() {
                return Ok(Some(f.trunc() as i64));
            }
        }
    }
    if life_field {
        Err(RoomError::InvalidLife)
    } else {
        Err(RoomError::BadRequest(format!(
            "`{key}` must be an integer"
        )))
    }
}

fn parse_opt_usize(v: Option<&Value>, key: &str) -> CResult<Option<usize>> {
    match parse_opt_i64(v, key, false)? {
        None => Ok(None),
        Some(i) if i > 0 => Ok(Some(i as usize)),
        Some(_) => Err(RoomError::BadRequest(format!("`{key}` must be positive"))),
    }
}

fn parse_opt_f64(v: Option<&Value>, key: &str) -> CResult<Option<f64>> {
    let Some(val) = v else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    if let Some(f) = val.as_f64() {
        if f.is_finite() {
            return Ok(Some(f));
        }
    }
    Err(RoomError::BadRequest(format!("`{key}` must be a number")))
}

fn parse_opt_str(v: Option<&Value>) -> Option<String> {
    v.and_then(|val| {
        if val.is_null() {
            None
        } else if let Some(s) = val.as_str() {
            Some(s.to_string())
        } else {
            Some(val.to_string())
        }
    })
}

impl ActionRequest {
    pub fn from_value(body: &Value) -> CResult<Self> {
        let action = body
            .get("type")
            .or_else(|| body.get("action"))
            .or_else(|| body.get("head"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| RoomError::BadRequest("`type` or `action` is required".into()))?
            .to_string();
        let mut req = ActionRequest {
            action: action.clone(),
            ..Default::default()
        };
        req.seat = parse_opt_usize(
            body.get("seat").or_else(|| body.get("seat_id").or_else(|| body.get("seatId"))),
            "seat",
        )?;
        req.user_id = parse_opt_str(
            body.get("user_id")
                .or_else(|| body.get("userId"))
                .or_else(|| body.get("uid")),
        );
        let life_key = action.to_ascii_uppercase().contains("LIFE");
        if let Some(v) = body.get("value").or_else(|| body.get("life")) {
            if let Some(b) = v.as_bool() {
                req.flag = Some(b);
                req.value = Some(if b { 1 } else { 0 });
            } else {
                let parsed = parse_opt_i64(Some(v), "value", life_key)?;
                if life_key && parsed.is_none() {
                    return Err(RoomError::InvalidLife);
                }
                req.value = parsed;
            }
        }
        req.delta = parse_opt_i64(body.get("delta"), "delta", life_key)?;
        req.n = parse_opt_usize(body.get("n").or_else(|| body.get("count")), "n")?;
        req.name = parse_opt_str(body.get("name"));
        req.color = parse_opt_str(body.get("color"));
        req.card = parse_opt_str(body.get("card"));
        req.card_id = parse_opt_usize(body.get("card_id").or_else(|| body.get("cardId")), "card_id")?
            .map(|v| v as u64);
        req.zone = parse_opt_str(
            body.get("zone")
                .or_else(|| body.get("toZone"))
                .or_else(|| body.get("to")),
        );
        req.target = parse_opt_usize(body.get("target"), "target")?;
        req.text = parse_opt_str(body.get("text").or_else(|| body.get("message")));
        req.seed = parse_opt_usize(body.get("seed"), "seed")?.map(|v| v as u64);
        req.deck_id = parse_opt_i64(body.get("deck_id").or_else(|| body.get("deckId")), "deck_id", false)?;
        req.password = parse_opt_str(body.get("password"));
        req.x = parse_opt_f64(body.get("x"), "x")?;
        req.y = parse_opt_f64(body.get("y"), "y")?;
        req.spectator = body
            .get("spectatorMode")
            .or_else(|| body.get("spectator"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if let Some(cards) = body.get("deck_cards") {
            if !cards.is_null() {
                let parsed: Vec<DeckCard> = serde_json::from_value(cards.clone())
                    .map_err(|e| RoomError::BadRequest(format!("invalid deck_cards: {e}")))?;
                req.deck_cards = Some(parsed);
            }
        }
        Ok(req)
    }
}

// ---------------------------------------------------------------------------
// Export/import snapshot structures
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExportSnapshot {
    pub schema: String,
    #[serde(default)]
    pub attribution: String,
    pub rooms: Vec<Value>,
    pub decks: Vec<Value>,
    pub users: Vec<Value>,
    pub images: Vec<Value>,
}

pub fn validate_export_snapshot(raw: &str) -> Result<ExportSnapshot> {
    let snapshot: ExportSnapshot =
        serde_json::from_str(raw).context("parse export snapshot JSON")?;
    if snapshot.schema != EXPORT_SCHEMA {
        bail!(
            "unsupported export schema `{}` (expected `{EXPORT_SCHEMA}`)",
            snapshot.schema
        );
    }
    Ok(snapshot)
}

/// Convert a numeric/string JSON id to i64 for imports.
pub fn value_as_i64(value: Option<&Value>, key: &str) -> Result<i64> {
    match value {
        Some(v) if v.is_i64() => Ok(v.as_i64().unwrap()),
        Some(v) if v.is_u64() => Ok(v.as_u64().unwrap() as i64),
        Some(v) if v.is_string() => v
            .as_str()
            .unwrap_or("")
            .parse::<i64>()
            .map_err(|_| anyhow!("`{key}` must be an integer")),
        _ => Err(anyhow!("`{key}` must be an integer")),
    }
}
