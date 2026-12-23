//! P30 — clean-room mtg-hunter parity core.
//!
//! A lightweight single-binary behavior port of PAK90/mtg-hunter's searchable
//! card database/browser: SQLite FTS5 full-text/oracle search, faceted filters
//! and aggregations, card detail with printings/legalities/rulings, batch card
//! import/export with provenance, local deal finder and saved hunter alerts.
//! No upstream code, index dump, artwork or live network data is included.

use anyhow::{anyhow, Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

pub const PORT_ID: &str = "p30-mtg-hunter";
pub const ATTRIBUTION: &str = "Clean-room behavior port inspired by PAK90/mtg-hunter (MIT upstream reference; no upstream code, data, index dump or artwork copied).";
pub const FIXTURE_CARDS: &str = include_str!("../fixtures/cards.json");
pub const FIXTURE_EXPECTED_SEARCH: &str = include_str!("../fixtures/expected-search-bolt.json");
pub const MIGRATION_SQL: &str = include_str!("../migrations/0001_init.sql");
pub const ROUTE_COUNT: usize = 19;

const SUPERTYPES: &[&str] = &[
    "Basic", "Legendary", "Snow", "World", "Ongoing", "Host", "Kindred",
];
const CARD_TYPES: &[&str] = &[
    "Artifact", "Battle", "Creature", "Enchantment", "Instant", "Land", "Planeswalker",
    "Sorcery", "Tribal", "Conspiracy", "Vanguard", "Scheme", "Plane", "Phenomenon",
    "Dungeon",
];

pub fn fixture_hashes() -> Vec<(String, String, usize)> {
    [
        ("fixtures/cards.json", FIXTURE_CARDS),
        ("fixtures/expected-search-bolt.json", FIXTURE_EXPECTED_SEARCH),
        ("migrations/0001_init.sql", MIGRATION_SQL),
    ]
    .iter()
    .map(|(name, text)| {
        (
            name.to_string(),
            port_core::sha256_hex(text.as_bytes()),
            text.len(),
        )
    })
    .collect()
}

// ---------------------------------------------------------------------------
// Models
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Printing {
    pub multiverseid: i64,
    pub set_code: String,
    pub set_name: String,
    pub rarity: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub flavor: Option<String>,
    #[serde(default)]
    pub number: String,
    #[serde(default)]
    pub low_price: Option<f64>,
    #[serde(default)]
    pub med_price: Option<f64>,
    #[serde(default)]
    pub hi_price: Option<f64>,
    #[serde(default)]
    pub foil_price: Option<f64>,
    #[serde(default)]
    pub mtgo_price: Option<f64>,
    #[serde(default)]
    pub mtgo_foil_price: Option<f64>,
    #[serde(default)]
    pub image_uri: Option<String>,
    #[serde(default)]
    pub store_link: Option<String>,
    #[serde(default)]
    pub mtgo_store_link: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Ruling {
    #[serde(default)]
    pub date: String,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Card {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub mana_cost: String,
    #[serde(default)]
    pub cmc: i64,
    #[serde(default)]
    pub type_line: String,
    #[serde(default = "default_layout")]
    pub layout: String,
    #[serde(default)]
    pub colors: Vec<String>,
    #[serde(default)]
    pub color_identity: Vec<String>,
    #[serde(default)]
    pub types: Vec<String>,
    #[serde(default)]
    pub supertypes: Vec<String>,
    #[serde(default)]
    pub subtypes: Vec<String>,
    #[serde(default)]
    pub oracle_text: String,
    #[serde(default)]
    pub flavor_text: String,
    #[serde(default)]
    pub nameless_text: String,
    #[serde(default)]
    pub reminderless_text: String,
    #[serde(default)]
    pub power: Option<String>,
    #[serde(default)]
    pub toughness: Option<String>,
    #[serde(default)]
    pub rating: Option<f64>,
    #[serde(default)]
    pub image_name: Option<String>,
    #[serde(default)]
    pub legalities: BTreeMap<String, String>,
    #[serde(default)]
    pub rulings: Vec<Ruling>,
    #[serde(default)]
    pub printings: Vec<Printing>,
}

fn default_layout() -> String {
    "normal".to_string()
}

// ---------------------------------------------------------------------------
// Normalization / import parsing
// ---------------------------------------------------------------------------

pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !out.is_empty() && !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "card".to_string()
    } else {
        out
    }
}

fn value_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn value_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn value_i64(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn opt_string(v: Option<&Value>) -> Option<String> {
    v.and_then(value_string)
}

fn opt_f64(v: Option<&Value>) -> Option<f64> {
    v.and_then(value_f64)
}

fn opt_i64(v: Option<&Value>) -> Option<i64> {
    v.and_then(value_i64)
}

fn parse_string_list(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(|x| value_string(x))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        Some(Value::String(s)) => parse_colors_string(s),
        _ => Vec::new(),
    }
}

fn parse_colors_string(s: &str) -> Vec<String> {
    let trimmed = s.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("colourless")
        || trimmed.eq_ignore_ascii_case("colorless")
    {
        return Vec::new();
    }
    let mut out = Vec::new();
    for ch in trimmed.chars() {
        let up = ch.to_ascii_uppercase();
        if matches!(up, 'W' | 'U' | 'B' | 'R' | 'G' | 'C') && !out.contains(&up.to_string()) {
            out.push(up.to_string());
        }
    }
    out
}

fn normalize_color_list(list: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for item in list {
        for c in parse_colors_string(&item) {
            if !out.contains(&c) {
                out.push(c);
            }
        }
    }
    out
}

fn split_type_line(type_line: &str) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut supertypes = BTreeSet::new();
    let mut types = BTreeSet::new();
    let mut subtypes = BTreeSet::new();
    for face in type_line.split("//") {
        let face = face.trim();
        if face.is_empty() {
            continue;
        }
        let (left, right) = match face.split_once('—') {
            Some((l, r)) => (l, Some(r)),
            None => (face, None),
        };
        for word in left.split_whitespace() {
            if SUPERTYPES.iter().any(|s| s.eq_ignore_ascii_case(word)) {
                supertypes.insert(canonical_word(word, SUPERTYPES));
            } else if CARD_TYPES.iter().any(|s| s.eq_ignore_ascii_case(word)) {
                types.insert(canonical_word(word, CARD_TYPES));
            } else if !word.is_empty() {
                subtypes.insert(canonical_word(word, &[]));
            }
        }
        if let Some(right) = right {
            for word in right.split_whitespace() {
                if !word.is_empty() && word != "-" {
                    subtypes.insert(canonical_word(word, &[]));
                }
            }
        }
    }
    (
        types.into_iter().collect(),
        supertypes.into_iter().collect(),
        subtypes.into_iter().collect(),
    )
}

fn canonical_word(word: &str, known: &[&str]) -> String {
    if let Some(found) = known.iter().find(|k| k.eq_ignore_ascii_case(word)) {
        (*found).to_string()
    } else {
        let mut chars = word.chars();
        match chars.next() {
            Some(first) => first.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase(),
            None => String::new(),
        }
    }
}

pub fn anonymize_name(name: &str, text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let mut out = text.to_string();
    let mut names = vec![name.trim().to_string()];
    if let Some((left, right)) = name.split_once("//") {
        names.push(left.trim().to_string());
        names.push(right.trim().to_string());
    }
    names.sort_by(|a, b| b.len().cmp(&a.len()));
    for n in names {
        if n.len() >= 3 {
            out = out.replace(&n, "~");
        }
    }
    out
}

pub fn strip_reminders(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut depth = 0usize;
    for ch in text.chars() {
        match ch {
            '(' => depth += 1,
            ')' => {
                if depth > 0 {
                    depth -= 1;
                }
            }
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn pretty_cost(mana_cost: &str) -> String {
    mana_cost
        .chars()
        .filter(|c| *c != '{' && *c != '}')
        .collect::<String>()
        .trim()
        .to_string()
}

pub fn mana_symbols(mana_cost: &str) -> Vec<String> {
    let mut out = BTreeSet::new();
    for (idx, part) in mana_cost.split('{').enumerate() {
        if idx == 0 {
            continue;
        }
        if let Some((sym, _)) = part.split_once('}') {
            let s = sym.trim();
            if !s.is_empty() && s.parse::<u32>().is_err() {
                out.insert(s.to_uppercase());
            }
        }
    }
    out.into_iter().collect()
}

fn parse_printing(v: &Value) -> Result<Printing, String> {
    if !v.is_object() {
        return Err("bad_import: printing must be an object".to_string());
    }
    let multiverseid = opt_i64(v.get("multiverseid").or_else(|| v.get("multiverseId")).or_else(|| v.get("id")))
        .ok_or_else(|| "bad_import: printing missing multiverseid".to_string())?;
    let set_code = opt_string(v.get("set_code").or_else(|| v.get("setCode")))
        .ok_or_else(|| "bad_import: printing missing set_code".to_string())?;
    let set_name = opt_string(v.get("set_name").or_else(|| v.get("setName")))
        .unwrap_or_else(|| set_code.clone());
    let rarity = opt_string(v.get("rarity")).unwrap_or_else(|| "unknown".to_string());
    Ok(Printing {
        multiverseid,
        set_code,
        set_name,
        rarity: rarity.to_lowercase(),
        artist: opt_string(v.get("artist")).unwrap_or_default(),
        flavor: v
            .get("flavor")
            .or_else(|| v.get("flavor_text"))
            .and_then(value_string),
        number: opt_string(v.get("number")).unwrap_or_default(),
        low_price: opt_f64(v.get("low_price").or_else(|| v.get("lowPrice"))),
        med_price: opt_f64(v.get("med_price").or_else(|| v.get("medPrice"))),
        hi_price: opt_f64(v.get("hi_price").or_else(|| v.get("hiPrice"))),
        foil_price: opt_f64(v.get("foil_price").or_else(|| v.get("foilPrice"))),
        mtgo_price: opt_f64(v.get("mtgo_price").or_else(|| v.get("mtgoPrice"))),
        mtgo_foil_price: opt_f64(v.get("mtgo_foil_price").or_else(|| v.get("mtgoFoilPrice"))),
        image_uri: v
            .get("image_uri")
            .or_else(|| v.get("imageUri"))
            .and_then(value_string)
            .filter(|s| !s.is_empty()),
        store_link: v.get("store_link").or_else(|| v.get("storeLink")).and_then(value_string),
        mtgo_store_link: v
            .get("mtgo_store_link")
            .or_else(|| v.get("mtgoStoreLink"))
            .and_then(value_string),
    })
}

fn parse_card(v: &Value) -> Result<Card, String> {
    let obj = v
        .as_object()
        .ok_or_else(|| "bad_import: card must be an object".to_string())?;
    let name = opt_string(obj.get("name"))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "bad_import: card missing name".to_string())?;
    let id = opt_string(obj.get("id"))
        .map(|s| slugify(&s))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| slugify(&name));
    let mana_cost = opt_string(obj.get("mana_cost").or_else(|| obj.get("manaCost"))).unwrap_or_default();
    let type_line = opt_string(obj.get("type_line").or_else(|| obj.get("type")))
        .ok_or_else(|| format!("bad_import: card `{name}` missing type/type_line"))?;
    let mut printings = Vec::new();
    if let Some(arr) = obj
        .get("printings")
        .or_else(|| obj.get("multiverseids"))
        .and_then(|x| x.as_array())
    {
        for p in arr {
            printings.push(parse_printing(p)?);
        }
    }
    if printings.is_empty() {
        return Err(format!("bad_import: card `{name}` has no printings"));
    }
    let mut seen_mv = HashSet::new();
    for p in &printings {
        if !seen_mv.insert(p.multiverseid) {
            return Err(format!(
                "bad_import: card `{name}` has duplicate multiverseid {}",
                p.multiverseid
            ));
        }
    }
    let mut legalities = BTreeMap::new();
    if let Some(map) = obj.get("legalities").and_then(|x| x.as_object()) {
        for (format, status) in map {
            if let Some(st) = value_string(status) {
                legalities.insert(format.to_lowercase(), st.to_lowercase());
            }
        }
    }
    let mut rulings = Vec::new();
    if let Some(arr) = obj.get("rulings").and_then(|x| x.as_array()) {
        for r in arr {
            if let Some(text) = value_string(r) {
                rulings.push(Ruling {
                    date: String::new(),
                    text,
                });
            } else if let Some(o) = r.as_object() {
                if let Some(text) = opt_string(o.get("text")) {
                    rulings.push(Ruling {
                        date: opt_string(o.get("date")).unwrap_or_default(),
                        text,
                    });
                }
            }
        }
    }
    let mut colors = normalize_color_list(parse_string_list(
        obj.get("colors").or_else(|| obj.get("color")),
    ));
    let mut color_identity = normalize_color_list(parse_string_list(
        obj.get("color_identity").or_else(|| obj.get("colorIdentity")),
    ));
    if colors.is_empty() {
        colors = parse_colors_string(&mana_cost);
    }
    if color_identity.is_empty() {
        color_identity = colors.clone();
    }
    let oracle_text = opt_string(obj.get("oracle_text").or_else(|| obj.get("text"))).unwrap_or_default();
    let flavor_text = opt_string(obj.get("flavor_text").or_else(|| obj.get("flavor"))).unwrap_or_default();
    let (types, supertypes, subtypes) = split_type_line(&type_line);
    let nameless_text = anonymize_name(&name, &oracle_text);
    let reminderless_text = strip_reminders(&nameless_text);
    let cmc = opt_i64(obj.get("cmc"))
        .or_else(|| opt_i64(obj.get("mana_value")))
        .unwrap_or(0);
    let power = obj.get("power").filter(|x| !x.is_null()).and_then(value_string);
    let toughness = obj.get("toughness").filter(|x| !x.is_null()).and_then(value_string);
    Ok(Card {
        id,
        name,
        mana_cost,
        cmc,
        type_line,
        layout: opt_string(obj.get("layout")).unwrap_or_else(default_layout),
        colors,
        color_identity,
        types,
        supertypes,
        subtypes,
        oracle_text,
        flavor_text,
        nameless_text,
        reminderless_text,
        power,
        toughness,
        rating: opt_f64(obj.get("rating")),
        image_name: obj.get("image_name").or_else(|| obj.get("imageName")).and_then(value_string),
        legalities,
        rulings,
        printings,
    })
}

pub fn parse_cards_payload(raw: &str) -> Result<Vec<Card>, String> {
    if raw.trim().is_empty() {
        return Err("bad_import: empty payload".to_string());
    }
    let values: Vec<Value> = match serde_json::from_str::<Value>(raw) {
        Ok(value) => {
            if let Some(arr) = value.as_array() {
                arr.clone()
            } else if let Some(obj) = value.as_object() {
                if let Some(cards) = obj.get("cards").and_then(|x| x.as_array()) {
                    cards.clone()
                } else if let Some(hits) = obj
                    .get("hits")
                    .and_then(|h| h.get("hits"))
                    .and_then(|x| x.as_array())
                {
                    hits.iter()
                        .filter_map(|h| h.get("_source").or_else(|| h.get("source")))
                        .cloned()
                        .collect()
                } else if obj.contains_key("name") {
                    vec![value]
                } else {
                    return Err("bad_import: expected card array, {cards:[...]} or ES hits".to_string());
                }
            } else {
                return Err("bad_import: expected JSON card object/array".to_string());
            }
        }
        Err(_) => {
            let mut parsed = Vec::new();
            for (idx, line) in raw.lines().enumerate() {
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                let value: Value = serde_json::from_str(line)
                    .map_err(|e| format!("bad_import: invalid JSONL at line {}: {e}", idx + 1))?;
                parsed.push(value);
            }
            if parsed.is_empty() {
                return Err("bad_import: invalid JSON payload".to_string());
            }
            parsed
        }
    };
    if values.is_empty() {
        return Err("bad_import: payload contains no cards".to_string());
    }
    let mut cards = Vec::with_capacity(values.len());
    for v in &values {
        cards.push(parse_card(v)?);
    }
    Ok(cards)
}

pub fn embedded_cards() -> Result<Vec<Card>, String> {
    parse_cards_payload(FIXTURE_CARDS)
}

// ---------------------------------------------------------------------------
// Query grammar
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryOp {
    And,
    Or,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Term { raw: String, prefix: bool, phrase: bool },
    Not(Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    LParen,
    RParen,
    And,
    Or,
    Not,
    Term { raw: String, prefix: bool, phrase: bool },
}

fn tokenize_query(input: &str) -> Result<Vec<Tok>, String> {
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0usize;
    let mut out = Vec::new();
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        match ch {
            '(' => {
                out.push(Tok::LParen);
                i += 1;
            }
            ')' => {
                out.push(Tok::RParen);
                i += 1;
            }
            '"' => {
                i += 1;
                let mut phrase = String::new();
                let mut closed = false;
                while i < chars.len() {
                    if chars[i] == '"' {
                        closed = true;
                        i += 1;
                        break;
                    }
                    phrase.push(chars[i]);
                    i += 1;
                }
                if !closed {
                    return Err("bad_query: unterminated quote".to_string());
                }
                let phrase = phrase.trim().to_lowercase();
                if phrase.is_empty() {
                    return Err("bad_query: empty quoted phrase".to_string());
                }
                out.push(Tok::Term {
                    raw: phrase,
                    prefix: false,
                    phrase: true,
                });
            }
            _ => {
                let mut word = String::new();
                while i < chars.len()
                    && !chars[i].is_whitespace()
                    && chars[i] != '('
                    && chars[i] != ')'
                    && chars[i] != '"'
                {
                    word.push(chars[i]);
                    i += 1;
                }
                if chars.get(i) == Some(&'"') {
                    return Err("bad_query: unexpected quote in term".to_string());
                }
                if word.is_empty() {
                    return Err("bad_query: unexpected character".to_string());
                }
                if word.eq_ignore_ascii_case("AND") {
                    out.push(Tok::And);
                } else if word.eq_ignore_ascii_case("OR") {
                    out.push(Tok::Or);
                } else if word.eq_ignore_ascii_case("NOT") {
                    out.push(Tok::Not);
                } else {
                    let lower = word.to_lowercase();
                    let prefix = lower.ends_with('*');
                    let raw = if prefix {
                        lower.trim_end_matches('*').to_string()
                    } else {
                        lower
                    };
                    if raw.is_empty() {
                        return Err("bad_query: prefix wildcard requires a term".to_string());
                    }
                    out.push(Tok::Term {
                        raw,
                        prefix,
                        phrase: false,
                    });
                }
            }
        }
    }
    Ok(out)
}

struct QueryParser {
    toks: Vec<Tok>,
    pos: usize,
    default: QueryOp,
}

impl QueryParser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }
    fn bump(&mut self) -> Option<Tok> {
        let tok = self.toks.get(self.pos).cloned();
        if tok.is_some() {
            self.pos += 1;
        }
        tok
    }
    fn starts_expr(&self) -> bool {
        matches!(self.peek(), Some(Tok::LParen | Tok::Not | Tok::Term { .. }))
    }
    fn parse_or(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_and()?;
        loop {
            match self.peek() {
                Some(Tok::Or) => {
                    self.bump();
                    let right = self.parse_and()?;
                    left = Expr::Or(Box::new(left), Box::new(right));
                }
                _ if self.default == QueryOp::Or && self.starts_expr() => {
                    let right = self.parse_and()?;
                    left = Expr::Or(Box::new(left), Box::new(right));
                }
                _ => break,
            }
        }
        Ok(left)
    }
    fn parse_and(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_unary()?;
        loop {
            match self.peek() {
                Some(Tok::And) => {
                    self.bump();
                    let right = self.parse_unary()?;
                    left = Expr::And(Box::new(left), Box::new(right));
                }
                _ if self.default == QueryOp::And && self.starts_expr() => {
                    let right = self.parse_unary()?;
                    left = Expr::And(Box::new(left), Box::new(right));
                }
                _ => break,
            }
        }
        Ok(left)
    }
    fn parse_unary(&mut self) -> Result<Expr, String> {
        match self.peek() {
            Some(Tok::Not) => {
                self.bump();
                let inner = self.parse_unary()?;
                Ok(Expr::Not(Box::new(inner)))
            }
            _ => self.parse_primary(),
        }
    }
    fn parse_primary(&mut self) -> Result<Expr, String> {
        match self.bump() {
            Some(Tok::LParen) => {
                if self.peek().is_none() {
                    return Err("bad_query: empty parentheses".to_string());
                }
                if matches!(self.peek(), Some(Tok::RParen)) {
                    return Err("bad_query: empty parentheses".to_string());
                }
                let inner = self.parse_or()?;
                match self.bump() {
                    Some(Tok::RParen) => Ok(inner),
                    _ => Err("bad_query: unbalanced parenthesis".to_string()),
                }
            }
            Some(Tok::Term { raw, prefix, phrase }) => Ok(Expr::Term { raw, prefix, phrase }),
            Some(Tok::RParen) => Err("bad_query: unexpected closing parenthesis".to_string()),
            Some(Tok::And) | Some(Tok::Or) => {
                Err("bad_query: unexpected boolean operator".to_string())
            }
            Some(Tok::Not) => Ok(Expr::Not(Box::new(self.parse_unary()?))),
            None => Err("bad_query: unexpected end of query".to_string()),
        }
    }
}

pub fn parse_query(input: &str, default: QueryOp) -> Result<Option<Expr>, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let toks = tokenize_query(trimmed)?;
    if toks.is_empty() {
        return Ok(None);
    }
    let mut parser = QueryParser {
        toks,
        pos: 0,
        default,
    };
    let expr = parser.parse_or()?;
    if parser.peek().is_some() {
        return Err("bad_query: unexpected trailing token".to_string());
    }
    Ok(Some(expr))
}

fn text_tokens(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            cur.extend(ch.to_lowercase());
        } else if !cur.is_empty() {
            tokens.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

fn field_text(card: &Card, field: MatchField) -> String {
    match field {
        MatchField::Name => card.name.clone(),
        MatchField::Oracle => card.reminderless_text.replace('~', &card.name),
        MatchField::Type => card.type_line.clone(),
        MatchField::Flavor => card.flavor_text.clone(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchField {
    Name,
    Oracle,
    Type,
    Flavor,
}

fn term_matches(term_raw: &str, prefix: bool, phrase: bool, text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    if phrase {
        let needle = text_tokens(term_raw);
        if needle.is_empty() {
            return false;
        }
        let hay = text_tokens(text);
        if needle.len() > hay.len() {
            return false;
        }
        return hay.windows(needle.len()).any(|w| w == needle.as_slice());
    }
    let hay = text_tokens(text);
    if prefix {
        hay.iter().any(|tok| tok.starts_with(term_raw))
    } else {
        hay.iter().any(|tok| tok == term_raw)
    }
}

pub fn expr_matches(expr: &Expr, card: &Card, field: MatchField) -> bool {
    let text = field_text(card, field);
    match expr {
        Expr::Term { raw, prefix, phrase } => {
            let has_tilde = raw.contains('~');
            let raw = if has_tilde {
                raw.replace('~', &card.name.to_lowercase())
            } else {
                raw.clone()
            };
            let phrase = *phrase || (has_tilde && field == MatchField::Oracle);
            term_matches(&raw, *prefix, phrase, &text)
        }
        Expr::Not(inner) => !expr_matches(inner, card, field),
        Expr::And(left, right) => {
            expr_matches(left, card, field) && expr_matches(right, card, field)
        }
        Expr::Or(left, right) => {
            expr_matches(left, card, field) || expr_matches(right, card, field)
        }
    }
}

// ---------------------------------------------------------------------------
// Search query model and evaluation
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SearchQuery {
    pub q: Option<String>,
    pub oracle: Option<String>,
    pub flavor: Option<String>,
    #[serde(alias = "type")]
    pub type_q: Option<String>,
    pub q_op: String,
    pub oracle_op: String,
    pub flavor_op: String,
    pub type_op_q: String,
    pub colors: Vec<String>,
    pub color_op: String,
    pub color_only: bool,
    pub color_identities: Vec<String>,
    pub identity_op: String,
    pub identity_only: bool,
    pub powers: Vec<String>,
    pub power_op: String,
    pub toughnesses: Vec<String>,
    pub toughness_op: String,
    pub rarities: Vec<String>,
    pub rarity_op: String,
    pub sets: Vec<String>,
    pub set_op: String,
    pub formats: Vec<String>,
    pub format_op: String,
    pub banned_restricted: Vec<String>,
    pub banned_op: String,
    pub types: Vec<String>,
    pub type_op: String,
    pub supertypes: Vec<String>,
    pub supertype_op: String,
    pub subtypes: Vec<String>,
    pub subtype_op: String,
    pub symbols: Vec<String>,
    pub symbol_op: String,
    pub mana_costs: Vec<String>,
    pub mana_cost_op: String,
    pub artists: Vec<String>,
    pub artist_op: String,
    pub colour_counts: Vec<i64>,
    pub colour_count_op: String,
    pub cmc_min: Option<f64>,
    pub cmc_max: Option<f64>,
    pub paper_min: Option<f64>,
    pub paper_max: Option<f64>,
    pub mtgo_min: Option<f64>,
    pub mtgo_max: Option<f64>,
    pub sort: String,
    pub order: String,
    pub page: usize,
    pub limit: usize,
}

impl Default for SearchQuery {
    fn default() -> Self {
        Self {
            q: None,
            oracle: None,
            flavor: None,
            type_q: None,
            q_op: "and".to_string(),
            oracle_op: "and".to_string(),
            flavor_op: "and".to_string(),
            type_op_q: "and".to_string(),
            colors: Vec::new(),
            color_op: "and".to_string(),
            color_only: false,
            color_identities: Vec::new(),
            identity_op: "and".to_string(),
            identity_only: false,
            powers: Vec::new(),
            power_op: "and".to_string(),
            toughnesses: Vec::new(),
            toughness_op: "and".to_string(),
            rarities: Vec::new(),
            rarity_op: "and".to_string(),
            sets: Vec::new(),
            set_op: "and".to_string(),
            formats: Vec::new(),
            format_op: "and".to_string(),
            banned_restricted: Vec::new(),
            banned_op: "and".to_string(),
            types: Vec::new(),
            type_op: "and".to_string(),
            supertypes: Vec::new(),
            supertype_op: "and".to_string(),
            subtypes: Vec::new(),
            subtype_op: "and".to_string(),
            symbols: Vec::new(),
            symbol_op: "and".to_string(),
            mana_costs: Vec::new(),
            mana_cost_op: "and".to_string(),
            artists: Vec::new(),
            artist_op: "and".to_string(),
            colour_counts: Vec::new(),
            colour_count_op: "and".to_string(),
            cmc_min: None,
            cmc_max: None,
            paper_min: None,
            paper_max: None,
            mtgo_min: None,
            mtgo_max: None,
            sort: String::new(),
            order: String::new(),
            page: 1,
            limit: 12,
        }
    }
}

fn parse_op(s: &str) -> Option<QueryOp> {
    match s.trim().to_ascii_lowercase().as_str() {
        "and" | "" => Some(QueryOp::And),
        "or" => Some(QueryOp::Or),
        _ => None,
    }
}

fn normalize_op_field(value: &str, field: &str) -> Result<(), String> {
    if parse_op(value).is_none() {
        return Err(format!("bad_query: invalid operator for {field}: {value}"));
    }
    Ok(())
}

fn normalize_list_in_place(list: &mut Vec<String>, lower: bool) {
    let mut out = Vec::new();
    for item in list.drain(..) {
        for part in item.split(',') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let val = if lower {
                part.to_lowercase()
            } else {
                part.to_string()
            };
            if !out.iter().any(|x: &String| x.eq_ignore_ascii_case(&val)) {
                out.push(val);
            }
        }
    }
    *list = out;
}

pub fn validate_search_query(query: &mut SearchQuery) -> Result<(), String> {
    normalize_list_in_place(&mut query.colors, false);
    normalize_list_in_place(&mut query.color_identities, false);
    normalize_list_in_place(&mut query.powers, true);
    normalize_list_in_place(&mut query.toughnesses, true);
    normalize_list_in_place(&mut query.rarities, true);
    normalize_list_in_place(&mut query.sets, true);
    normalize_list_in_place(&mut query.formats, true);
    normalize_list_in_place(&mut query.banned_restricted, true);
    normalize_list_in_place(&mut query.types, true);
    normalize_list_in_place(&mut query.supertypes, true);
    normalize_list_in_place(&mut query.subtypes, true);
    normalize_list_in_place(&mut query.symbols, true);
    normalize_list_in_place(&mut query.mana_costs, true);
    normalize_list_in_place(&mut query.artists, true);

    for (value, field) in [
        (&query.q_op, "q_op"),
        (&query.oracle_op, "oracle_op"),
        (&query.flavor_op, "flavor_op"),
        (&query.type_op_q, "type_op_q"),
        (&query.color_op, "color_op"),
        (&query.identity_op, "identity_op"),
        (&query.power_op, "power_op"),
        (&query.toughness_op, "toughness_op"),
        (&query.rarity_op, "rarity_op"),
        (&query.set_op, "set_op"),
        (&query.format_op, "format_op"),
        (&query.banned_op, "banned_op"),
        (&query.type_op, "type_op"),
        (&query.supertype_op, "supertype_op"),
        (&query.subtype_op, "subtype_op"),
        (&query.symbol_op, "symbol_op"),
        (&query.mana_cost_op, "mana_cost_op"),
        (&query.artist_op, "artist_op"),
        (&query.colour_count_op, "colour_count_op"),
    ] {
        normalize_op_field(value, field)?;
    }
    if query.page == 0 {
        return Err("bad_query: page must be >= 1".to_string());
    }
    if query.limit == 0 || query.limit > 200 {
        return Err("bad_query: limit must be between 1 and 200".to_string());
    }
    if let Some(sort) = normalize_sort_field(&query.sort) {
        query.sort = sort;
    } else {
        return Err(format!("bad_query: invalid sort field `{}`", query.sort));
    }
    if !query.order.is_empty() {
        let order = query.order.trim().to_lowercase();
        if order != "asc" && order != "desc" {
            return Err(format!("bad_query: invalid order `{}`", query.order));
        }
        query.order = order;
    }
    for (min, max, label) in [
        (query.cmc_min, query.cmc_max, "cmc"),
        (query.paper_min, query.paper_max, "paper price"),
        (query.mtgo_min, query.mtgo_max, "mtgo price"),
    ] {
        if let (Some(a), Some(b)) = (min, max) {
            if a > b {
                return Err(format!("bad_query: {label} min > max"));
            }
        }
    }
    if query.cmc_min.unwrap_or(0.0) < 0.0 || query.cmc_max.unwrap_or(0.0) < 0.0 {
        return Err("bad_query: cmc range cannot be negative".to_string());
    }
    if query.paper_min.unwrap_or(0.0) < 0.0
        || query.paper_max.unwrap_or(0.0) < 0.0
        || query.mtgo_min.unwrap_or(0.0) < 0.0
        || query.mtgo_max.unwrap_or(0.0) < 0.0
    {
        return Err("bad_query: price range cannot be negative".to_string());
    }
    // Validate all text grammars before database access.
    parse_query(query.q.as_deref().unwrap_or(""), parse_op(&query.q_op).unwrap_or(QueryOp::And))?;
    parse_query(query.oracle.as_deref().unwrap_or(""), parse_op(&query.oracle_op).unwrap_or(QueryOp::And))?;
    parse_query(query.flavor.as_deref().unwrap_or(""), parse_op(&query.flavor_op).unwrap_or(QueryOp::And))?;
    parse_query(query.type_q.as_deref().unwrap_or(""), parse_op(&query.type_op_q).unwrap_or(QueryOp::And))?;
    Ok(())
}

fn normalize_sort_field(sort: &str) -> Option<String> {
    let s = sort.trim().to_ascii_lowercase();
    match s.as_str() {
        "" => Some(String::new()),
        "relevance" | "_score" | "score" => Some("relevance".to_string()),
        "name" | "name.raw" => Some("name".to_string()),
        "rating" => Some("rating".to_string()),
        "color" | "colors" | "colour" => Some("color".to_string()),
        "cmc" => Some("cmc".to_string()),
        "number" | "multiverseids.number" => Some("number".to_string()),
        "paper_price" | "paper" | "multiverseids.medprice" => Some("paper_price".to_string()),
        "mtgo_price" | "mtgo" | "multiverseids.mtgoPrice" => Some("mtgo_price".to_string()),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SelectedOp {
    And,
    Or,
}

fn selected_op(s: &str) -> SelectedOp {
    match parse_op(s) {
        Some(QueryOp::Or) => SelectedOp::Or,
        _ => SelectedOp::And,
    }
}

fn multi_match(card_values: &[String], selected: &[String], op: SelectedOp, only: bool) -> bool {
    if selected.is_empty() {
        return true;
    }
    let card_set: BTreeSet<String> = card_values.iter().map(|v| v.to_lowercase()).collect();
    let sel_set: BTreeSet<String> = selected.iter().map(|v| v.to_lowercase()).collect();
    if only {
        return card_set == sel_set;
    }
    match op {
        SelectedOp::And => sel_set.iter().all(|v| card_set.contains(v)),
        SelectedOp::Or => sel_set.iter().any(|v| card_set.contains(v)),
    }
}

fn printing_values<F: Fn(&Printing) -> Option<String>>(card: &Card, f: F) -> Vec<String> {
    let mut out = BTreeSet::new();
    for p in &card.printings {
        if let Some(v) = f(p) {
            if !v.is_empty() {
                out.insert(v);
            }
        }
    }
    out.into_iter().collect()
}

fn card_formats(card: &Card) -> Vec<String> {
    card.legalities
        .iter()
        .filter(|(_, status)| status.eq_ignore_ascii_case("legal"))
        .map(|(format, _)| format.clone())
        .collect()
}

fn card_banned_restricted(card: &Card) -> Vec<String> {
    card.legalities
        .iter()
        .filter(|(_, status)| {
            status.eq_ignore_ascii_case("banned") || status.eq_ignore_ascii_case("restricted")
        })
        .map(|(format, status)| format!("{format}:{}", status.to_lowercase()))
        .collect()
}

fn card_symbols(card: &Card) -> Vec<String> {
    mana_symbols(&card.mana_cost)
}

fn card_colors_for_facet(card: &Card) -> Vec<String> {
    if card.colors.is_empty() {
        vec!["Colourless".to_string()]
    } else {
        card.colors.clone()
    }
}

fn card_identity_for_facet(card: &Card) -> Vec<String> {
    if card.color_identity.is_empty() {
        vec!["Colourless".to_string()]
    } else {
        card.color_identity.clone()
    }
}

fn card_power_values(card: &Card) -> Vec<String> {
    card.power
        .as_ref()
        .map(|p| vec![p.to_ascii_lowercase()])
        .unwrap_or_default()
}

fn card_toughness_values(card: &Card) -> Vec<String> {
    card.toughness
        .as_ref()
        .map(|t| vec![t.to_ascii_lowercase()])
        .unwrap_or_default()
}

fn price_in_range(value: Option<f64>, min: Option<f64>, max: Option<f64>) -> bool {
    if min.is_none() && max.is_none() {
        return true;
    }
    match value {
        Some(v) => min.map(|m| v >= m).unwrap_or(true) && max.map(|m| v <= m).unwrap_or(true),
        None => false,
    }
}

pub fn card_matches_query(card: &Card, query: &SearchQuery) -> bool {
    // Text queries
    let checks = [
        (
            query.q.as_deref(),
            query.q_op.as_str(),
            MatchField::Name,
        ),
        (
            query.oracle.as_deref(),
            query.oracle_op.as_str(),
            MatchField::Oracle,
        ),
        (
            query.flavor.as_deref(),
            query.flavor_op.as_str(),
            MatchField::Flavor,
        ),
        (
            query.type_q.as_deref(),
            query.type_op_q.as_str(),
            MatchField::Type,
        ),
    ];
    for (text, op_text, field) in checks {
        if let Some(text) = text {
            let op = parse_op(op_text).unwrap_or(QueryOp::And);
            if let Ok(Some(expr)) = parse_query(text, op) {
                if !expr_matches(&expr, card, field) {
                    return false;
                }
            } else if !text.trim().is_empty() {
                return false;
            }
        }
    }

    // Multi-valued facet filters
    if !multi_match(
        &card_colors_for_facet(card),
        &query.colors,
        selected_op(&query.color_op),
        query.color_only,
    ) {
        return false;
    }
    if !multi_match(
        &card_identity_for_facet(card),
        &query.color_identities,
        selected_op(&query.identity_op),
        query.identity_only,
    ) {
        return false;
    }
    let powers_card = card_power_values(card);
    if !multi_match(&powers_card, &query.powers, selected_op(&query.power_op), false) {
        return false;
    }
    let toughness_card = card_toughness_values(card);
    if !multi_match(&toughness_card, &query.toughnesses, selected_op(&query.toughness_op), false) {
        return false;
    }
    let rarities = printing_values(card, |p| Some(p.rarity.clone()));
    if !multi_match(&rarities, &query.rarities, selected_op(&query.rarity_op), false) {
        return false;
    }
    let set_names = printing_values(card, |p| Some(p.set_name.clone()));
    let set_codes = printing_values(card, |p| Some(p.set_code.clone()));
    let mut all_sets = set_names.clone();
    all_sets.extend(set_codes);
    if !multi_match(&all_sets, &query.sets, selected_op(&query.set_op), false) {
        return false;
    }
    let formats = card_formats(card);
    if !multi_match(&formats, &query.formats, selected_op(&query.format_op), false) {
        return false;
    }
    if !multi_match(
        &card_banned_restricted(card),
        &query.banned_restricted,
        selected_op(&query.banned_op),
        false,
    ) {
        return false;
    }
    let types_lower: Vec<String> = card.types.iter().map(|s| s.to_lowercase()).collect();
    if !multi_match(&types_lower, &query.types, selected_op(&query.type_op), false) {
        return false;
    }
    let super_lower: Vec<String> = card.supertypes.iter().map(|s| s.to_lowercase()).collect();
    if !multi_match(&super_lower, &query.supertypes, selected_op(&query.supertype_op), false) {
        return false;
    }
    let sub_lower: Vec<String> = card.subtypes.iter().map(|s| s.to_lowercase()).collect();
    if !multi_match(&sub_lower, &query.subtypes, selected_op(&query.subtype_op), false) {
        return false;
    }
    let symbols = card_symbols(card);
    if !multi_match(&symbols, &query.symbols, selected_op(&query.symbol_op), false) {
        return false;
    }
    let costs = vec![pretty_cost(&card.mana_cost).to_lowercase()];
    if !multi_match(&costs, &query.mana_costs, selected_op(&query.mana_cost_op), false) {
        return false;
    }
    let artists = printing_values(card, |p| Some(p.artist.clone()));
    if !multi_match(&artists, &query.artists, selected_op(&query.artist_op), false) {
        return false;
    }
    let counts: Vec<String> = vec![card.colors.len().to_string()];
    let counts_sel: Vec<String> = query.colour_counts.iter().map(|n| n.to_string()).collect();
    if !multi_match(&counts, &counts_sel, selected_op(&query.colour_count_op), false) {
        return false;
    }

    // Ranges
    let cmc = card.cmc as f64;
    if let Some(min) = query.cmc_min {
        if cmc < min {
            return false;
        }
    }
    if let Some(max) = query.cmc_max {
        if cmc > max {
            return false;
        }
    }
    if query.paper_min.is_some() || query.paper_max.is_some() {
        let ok = card
            .printings
            .iter()
            .any(|p| price_in_range(p.med_price, query.paper_min, query.paper_max));
        if !ok {
            return false;
        }
    }
    if query.mtgo_min.is_some() || query.mtgo_max.is_some() {
        let ok = card
            .printings
            .iter()
            .any(|p| price_in_range(p.mtgo_price, query.mtgo_min, query.mtgo_max));
        if !ok {
            return false;
        }
    }
    true
}

fn resolved_sort(query: &SearchQuery) -> (String, String) {
    let sort = if query.sort.is_empty() {
        let has_text = [&query.q, &query.oracle, &query.flavor, &query.type_q]
            .iter()
            .any(|x| x.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false));
        if has_text {
            "relevance".to_string()
        } else {
            "name".to_string()
        }
    } else {
        query.sort.clone()
    };
    let order = if !query.order.is_empty() {
        query.order.clone()
    } else if sort == "relevance" {
        "desc".to_string()
    } else if sort == "rating" {
        "desc".to_string()
    } else {
        "asc".to_string()
    };
    (sort, order)
}

fn compare_option_last(a: Option<f64>, b: Option<f64>, ascending: bool) -> Ordering {
    match (a, b) {
        (Some(x), Some(y)) => {
            let ord = x.partial_cmp(&y).unwrap_or(Ordering::Equal);
            if ascending { ord } else { ord.reverse() }
        }
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn sort_cards(cards: &mut [(Card, f64)], query: &SearchQuery) {
    let (sort, order) = resolved_sort(query);
    let ascending = order != "desc";
    cards.sort_by(|(a, sa), (b, sb)| {
        let ord = match sort.as_str() {
            "name" => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            "relevance" => {
                let ord = sa.partial_cmp(sb).unwrap_or(Ordering::Equal);
                if ascending { ord } else { ord.reverse() }
            }
            "rating" => compare_option_last(a.rating, b.rating, ascending),
            "color" => {
                let ka = a.colors.join(",").to_lowercase();
                let kb = b.colors.join(",").to_lowercase();
                ka.cmp(&kb)
            }
            "cmc" => a.cmc.cmp(&b.cmc),
            "number" => {
                let na = a
                    .printings
                    .first()
                    .and_then(|p| p.number.parse::<u32>().ok())
                    .unwrap_or(0);
                let nb = b
                    .printings
                    .first()
                    .and_then(|p| p.number.parse::<u32>().ok())
                    .unwrap_or(0);
                na.cmp(&nb)
            }
            "paper_price" => {
                let pa = a.printings.iter().filter_map(|p| p.med_price).fold(None, |acc: Option<f64>, v| Some(acc.map_or(v, |x| x.min(v))));
                let pb = b.printings.iter().filter_map(|p| p.med_price).fold(None, |acc: Option<f64>, v| Some(acc.map_or(v, |x| x.min(v))));
                compare_option_last(pa, pb, ascending)
            }
            "mtgo_price" => {
                let pa = a.printings.iter().filter_map(|p| p.mtgo_price).fold(None, |acc: Option<f64>, v| Some(acc.map_or(v, |x| x.min(v))));
                let pb = b.printings.iter().filter_map(|p| p.mtgo_price).fold(None, |acc: Option<f64>, v| Some(acc.map_or(v, |x| x.min(v))));
                compare_option_last(pa, pb, ascending)
            }
            _ => Ordering::Equal,
        };
        let normalized = match sort.as_str() {
            "relevance" | "rating" | "paper_price" | "mtgo_price" => ord,
            _ => if ascending { ord } else { ord.reverse() },
        };
        normalized
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.id.cmp(&b.id))
    });
}

pub struct SearchOutcome {
    pub total: usize,
    pub page: usize,
    pub limit: usize,
    pub pages: usize,
    pub sort: String,
    pub order: String,
    pub hits: Vec<(Card, f64)>,
}

fn search_outcome_with_scores(
    cards: &[Card],
    query: &SearchQuery,
    scores: Option<&HashMap<String, f64>>,
    candidate_ids: Option<&HashSet<String>>,
) -> SearchOutcome {
    let mut matched: Vec<(Card, f64)> = cards
        .iter()
        .filter(|c| candidate_ids.map(|s| s.contains(&c.id)).unwrap_or(true))
        .filter(|c| card_matches_query(c, query))
        .map(|c| {
            let score = scores
                .and_then(|m| m.get(&c.id))
                .copied()
                .unwrap_or(0.0);
            (c.clone(), score)
        })
        .collect();
    sort_cards(&mut matched, query);
    let total = matched.len();
    let limit = query.limit;
    let page = query.page;
    let pages = if total == 0 { 0 } else { (total + limit - 1) / limit };
    let start = (page.saturating_sub(1)).saturating_mul(limit);
    let hits = if start >= total {
        Vec::new()
    } else {
        let end = std::cmp::min(start + limit, total);
        matched[start..end].to_vec()
    };
    let (sort, order) = resolved_sort(query);
    SearchOutcome {
        total,
        page,
        limit,
        pages,
        sort,
        order,
        hits,
    }
}

pub fn search_cards(cards: &[Card], mut query: SearchQuery) -> Result<Value, String> {
    validate_search_query(&mut query)?;
    let outcome = search_outcome_with_scores(cards, &query, None, None);
    Ok(search_outcome_to_json(&outcome))
}

fn search_outcome_to_json(outcome: &SearchOutcome) -> Value {
    let hits: Vec<Value> = outcome
        .hits
        .iter()
        .map(|(card, score)| {
            json!({
                "_id": card.id,
                "_score": (score * 1_000_000.0).round() / 1_000_000.0,
                "_source": card_source_json(card)
            })
        })
        .collect();
    json!({
        "object": "card_search",
        "total": outcome.total,
        "page": outcome.page,
        "limit": outcome.limit,
        "pages": outcome.pages,
        "sort": outcome.sort,
        "order": outcome.order,
        "hits": hits
    })
}

pub fn printing_json(p: &Printing) -> Value {
    json!({
        "multiverseid": p.multiverseid,
        "setCode": p.set_code,
        "setName": p.set_name,
        "rarity": p.rarity,
        "artist": p.artist,
        "flavor": p.flavor,
        "number": p.number,
        "lowPrice": p.low_price,
        "medPrice": p.med_price,
        "hiPrice": p.hi_price,
        "foilPrice": p.foil_price,
        "mtgoPrice": p.mtgo_price,
        "mtgoFoilPrice": p.mtgo_foil_price,
        "imageUri": p.image_uri,
        "storeLink": p.store_link,
        "mtgoStoreLink": p.mtgo_store_link
    })
}

pub fn card_source_json(card: &Card) -> Value {
    let formats = card_formats(card);
    let banned = card_banned_restricted(card);
    let symbols = card_symbols(card);
    json!({
        "id": card.id,
        "name": card.name,
        "manaCost": card.mana_cost,
        "cmc": card.cmc,
        "type": card.type_line,
        "layout": card.layout,
        "colors": card.colors,
        "colorIdentity": card.color_identity,
        "colourCount": card.colors.len(),
        "types": card.types,
        "supertypes": card.supertypes,
        "subtypes": card.subtypes,
        "text": card.oracle_text,
        "namelessText": card.nameless_text,
        "reminderlessText": card.reminderless_text,
        "flavor": card.flavor_text,
        "power": card.power,
        "toughness": card.toughness,
        "rating": card.rating,
        "formats": formats,
        "bannedRestricted": banned,
        "prettyCost": pretty_cost(&card.mana_cost),
        "symbols": symbols,
        "legalities": card.legalities,
        "rulings": card.rulings,
        "multiverseids": card.printings.iter().map(printing_json).collect::<Vec<_>>(),
        "imageName": card.image_name
    })
}

pub fn card_detail_json(card: &Card) -> Value {
    let mut source = card_source_json(card);
    if let Some(obj) = source.as_object_mut() {
        obj.insert("object".to_string(), json!("card_detail"));
        obj.insert(
            "image".to_string(),
            json!({
                "available": false,
                "reason": "artwork_not_supplied",
                "image_uri": Value::Null
            }),
        );
        obj.insert("printings".to_string(), json!(card.printings));
    }
    source
}

pub fn find_card<'a>(cards: &'a [Card], ident: &str) -> Option<&'a Card> {
    let needle = ident.trim().to_lowercase();
    let slug = slugify(ident);
    cards.iter().find(|c| {
        c.id.eq_ignore_ascii_case(&needle)
            || c.name.to_lowercase() == needle
            || c.id == slug
            || slugify(&c.name) == slug
    })
}

// ---------------------------------------------------------------------------
// Facets
// ---------------------------------------------------------------------------

fn bump(counter: &mut BTreeMap<String, usize>, key: impl Into<String>) {
    *counter.entry(key.into()).or_insert(0) += 1;
}

fn buckets(counter: BTreeMap<String, usize>) -> Vec<Value> {
    counter
        .into_iter()
        .map(|(value, count)| json!({"value": value, "count": count}))
        .collect()
}

pub fn compute_facets(cards: &[Card]) -> Value {
    let mut colors = BTreeMap::new();
    let mut identities = BTreeMap::new();
    let mut colour_counts = BTreeMap::new();
    let mut powers = BTreeMap::new();
    let mut toughnesses = BTreeMap::new();
    let mut rarities = BTreeMap::new();
    let mut sets = BTreeMap::new();
    let mut set_codes = BTreeMap::new();
    let mut formats = BTreeMap::new();
    let mut banned = BTreeMap::new();
    let mut types = BTreeMap::new();
    let mut supertypes = BTreeMap::new();
    let mut subtypes = BTreeMap::new();
    let mut symbols = BTreeMap::new();
    let mut mana_costs = BTreeMap::new();
    let mut artists = BTreeMap::new();
    let mut cmcs = BTreeMap::new();
    for card in cards {
        for c in card_colors_for_facet(card) {
            bump(&mut colors, c);
        }
        for c in card_identity_for_facet(card) {
            bump(&mut identities, c);
        }
        bump(&mut colour_counts, card.colors.len().to_string());
        for p in card_power_values(card) {
            bump(&mut powers, p);
        }
        for t in card_toughness_values(card) {
            bump(&mut toughnesses, t);
        }
        for r in printing_values(card, |p| Some(p.rarity.clone())) {
            bump(&mut rarities, r);
        }
        for s in printing_values(card, |p| Some(p.set_name.clone())) {
            bump(&mut sets, s);
        }
        for s in printing_values(card, |p| Some(p.set_code.clone())) {
            bump(&mut set_codes, s);
        }
        for f in card_formats(card) {
            bump(&mut formats, f);
        }
        for b in card_banned_restricted(card) {
            bump(&mut banned, b);
        }
        for t in &card.types {
            bump(&mut types, t.to_ascii_lowercase());
        }
        for t in &card.supertypes {
            bump(&mut supertypes, t.to_ascii_lowercase());
        }
        for t in &card.subtypes {
            bump(&mut subtypes, t.to_ascii_lowercase());
        }
        for s in card_symbols(card) {
            bump(&mut symbols, s.to_ascii_lowercase());
        }
        let pc = pretty_cost(&card.mana_cost);
        if !pc.is_empty() {
            bump(&mut mana_costs, pc.to_lowercase());
        }
        for a in printing_values(card, |p| Some(p.artist.clone())) {
            bump(&mut artists, a.to_lowercase());
        }
        bump(&mut cmcs, card.cmc.to_string());
    }
    json!({
        "colors": buckets(colors),
        "color_identity": buckets(identities),
        "colour_count": buckets(colour_counts),
        "powers": buckets(powers),
        "toughnesses": buckets(toughnesses),
        "rarities": buckets(rarities),
        "sets": buckets(sets),
        "set_codes": buckets(set_codes),
        "formats": buckets(formats),
        "banned_restricted": buckets(banned),
        "types": buckets(types),
        "supertypes": buckets(supertypes),
        "subtypes": buckets(subtypes),
        "symbols": buckets(symbols),
        "mana_costs": buckets(mana_costs),
        "artists": buckets(artists),
        "cmc": buckets(cmcs)
    })
}

// ---------------------------------------------------------------------------
// Deals
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct DealQuery {
    pub max_price: Option<f64>,
    pub min_savings: Option<f64>,
    pub mode: String,
    pub foil: bool,
    pub set_code: Option<String>,
    pub rarity: Option<String>,
    pub limit: usize,
}

impl Default for DealQuery {
    fn default() -> Self {
        Self {
            max_price: None,
            min_savings: None,
            mode: "paper".to_string(),
            foil: false,
            set_code: None,
            rarity: None,
            limit: 20,
        }
    }
}

fn deal_price(p: &Printing, mode: &str, foil: bool) -> Option<f64> {
    match (mode, foil) {
        ("mtgo", false) => p.mtgo_price,
        ("mtgo", true) => p.mtgo_foil_price,
        ("paper", true) => p.foil_price,
        _ => p.med_price,
    }
}

pub fn savings_pct(price: f64, hi_price: Option<f64>) -> f64 {
    match hi_price {
        Some(hi) if hi > price && hi > 0.0 => (((hi - price) / hi) * 1000.0).round() / 10.0,
        _ => 0.0,
    }
}

pub fn compute_deals(cards: &[Card], query: Option<DealQuery>) -> Result<Value, String> {
    let q = query.unwrap_or_default();
    let mode = q.mode.trim().to_lowercase();
    if mode != "paper" && mode != "mtgo" {
        return Err(format!("bad_query: invalid deal mode `{}`", q.mode));
    }
    if q.limit == 0 || q.limit > 200 {
        return Err("bad_query: limit must be between 1 and 200".to_string());
    }
    if let Some(m) = q.max_price {
        if m < 0.0 {
            return Err("bad_query: max_price cannot be negative".to_string());
        }
    }
    if let Some(m) = q.min_savings {
        if !(0.0..=100.0).contains(&m) {
            return Err("bad_query: min_savings must be between 0 and 100".to_string());
        }
    }
    let mut rows: Vec<Value> = Vec::new();
    for card in cards {
        for p in &card.printings {
            let price = match deal_price(p, &mode, q.foil) {
                Some(v) if v >= 0.0 => v,
                _ => continue,
            };
            if let Some(max) = q.max_price {
                if price > max {
                    continue;
                }
            }
            if let Some(set) = &q.set_code {
                if !p.set_code.eq_ignore_ascii_case(set) {
                    continue;
                }
            }
            if let Some(rarity) = &q.rarity {
                if !p.rarity.eq_ignore_ascii_case(rarity) {
                    continue;
                }
            }
            let savings = savings_pct(price, p.hi_price);
            if let Some(min) = q.min_savings {
                if savings < min {
                    continue;
                }
            }
            rows.push(json!({
                "card_id": card.id,
                "name": card.name,
                "multiverseid": p.multiverseid,
                "set_code": p.set_code,
                "set_name": p.set_name,
                "rarity": p.rarity,
                "price": price,
                "low_price": p.low_price,
                "med_price": p.med_price,
                "hi_price": p.hi_price,
                "foil_price": p.foil_price,
                "mtgo_price": p.mtgo_price,
                "savings_pct": savings,
                "image_uri": p.image_uri
            }));
        }
    }
    rows.sort_by(|a, b| {
        let pa = a["price"].as_f64().unwrap_or(f64::MAX);
        let pb = b["price"].as_f64().unwrap_or(f64::MAX);
        pa.partial_cmp(&pb)
            .unwrap_or(Ordering::Equal)
            .then_with(|| a["name"].as_str().unwrap_or("").to_lowercase().cmp(&b["name"].as_str().unwrap_or("").to_lowercase()))
            .then_with(|| a["multiverseid"].as_i64().unwrap_or(0).cmp(&b["multiverseid"].as_i64().unwrap_or(0)))
    });
    let total_before_limit = rows.len();
    rows.truncate(q.limit);
    Ok(json!({
        "object": "deals",
        "mode": mode,
        "foil": q.foil,
        "max_price": q.max_price,
        "min_savings": q.min_savings,
        "count": rows.len(),
        "total": total_before_limit,
        "deals": rows
    }))
}

// ---------------------------------------------------------------------------
// Hunter alerts (pure evaluation)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct AlertSpec {
    pub name: String,
    #[serde(default)]
    pub query: SearchQuery,
    #[serde(default)]
    pub max_price: Option<f64>,
}

pub fn validate_alert_spec(spec: &AlertSpec) -> Result<SearchQuery, String> {
    let name = spec.name.trim();
    if name.is_empty() {
        return Err("bad_request: alert name is required".to_string());
    }
    if name.len() > 80 {
        return Err("bad_request: alert name is too long".to_string());
    }
    if let Some(max) = spec.max_price {
        if max < 0.0 {
            return Err("bad_query: alert max_price cannot be negative".to_string());
        }
    }
    let mut query = spec.query.clone();
    validate_search_query(&mut query)?;
    query.page = 1;
    query.limit = 200;
    Ok(query)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct AlertMatch {
    pub card_id: String,
    pub name: String,
    pub cheapest_price: f64,
    pub set_code: String,
    pub set_name: String,
    pub multiverseid: i64,
    pub savings_pct: f64,
}

pub fn alert_card_price<'a>(card: &'a Card, max_price: Option<f64>) -> Option<(f64, &'a Printing)> {
    let mut best: Option<(f64, &Printing)> = None;
    for p in &card.printings {
        let price = match p.med_price {
            Some(v) => v,
            None => continue,
        };
        if let Some(max) = max_price {
            if price > max {
                continue;
            }
        }
        match best {
            Some((bp, _)) if bp <= price => {}
            _ => best = Some((price, p)),
        }
    }
    best
}

pub fn alert_matches(cards: &[Card], spec: &AlertSpec) -> Result<Vec<AlertMatch>, String> {
    let query = validate_alert_spec(spec)?;
    let outcome = search_outcome_with_scores(cards, &query, None, None);
    let mut matches = Vec::new();
    for (card, _) in outcome.hits {
        if let Some((price, p)) = alert_card_price(&card, spec.max_price) {
            matches.push(AlertMatch {
                card_id: card.id.clone(),
                name: card.name.clone(),
                cheapest_price: price,
                set_code: p.set_code.clone(),
                set_name: p.set_name.clone(),
                multiverseid: p.multiverseid,
                savings_pct: savings_pct(price, p.hi_price),
            });
        }
    }
    matches.sort_by(|a, b| {
        a.cheapest_price
            .partial_cmp(&b.cheapest_price)
            .unwrap_or(Ordering::Equal)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.card_id.cmp(&b.card_id))
    });
    Ok(matches)
}

pub fn diff_new_matches(
    matches: &[AlertMatch],
    seen: &HashSet<String>,
) -> Vec<AlertMatch> {
    let mut fresh = Vec::new();
    for m in matches {
        if !seen.contains(&m.card_id) {
            fresh.push(m.clone());
        }
    }
    fresh
}

// ---------------------------------------------------------------------------
// Storage
// ---------------------------------------------------------------------------

/// SQLite creates `-wal` and `-shm` sidecars lazily with the process umask;
/// tighten them to 0600 so the data directory never contains world-readable
/// copies of card/alert rows next to the 0600 database file.
fn harden_sqlite_sidecars(data_dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    for name in ["port.sqlite3-wal", "port.sqlite3-shm"] {
        let path = data_dir.join(name);
        if path.exists() {
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
    }
}

pub fn open_store(data_dir: &Path) -> Result<Connection> {
    let conn = port_core::open_db(data_dir, &[("0001_init", MIGRATION_SQL)])
        .context("open port-p30-mtg-hunter store")?;
    seed_if_empty(&conn, data_dir)?;
    harden_sqlite_sidecars(data_dir);
    Ok(conn)
}

pub fn seed_if_empty(conn: &Connection, data_dir: &Path) -> Result<bool> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))?;
    if count > 0 {
        return Ok(false);
    }
    let cards = embedded_cards().map_err(|e| anyhow!(e))?;
    upsert_cards(conn, &cards)?;
    let sha = port_core::sha256_hex(FIXTURE_CARDS.as_bytes());
    conn.execute(
        "INSERT INTO imports(kind, source, sha256, bytes, records) VALUES ('embed', ?1, ?2, ?3, ?4)",
        params!["embedded:fixtures/cards.json", sha, FIXTURE_CARDS.len() as i64, cards.len() as i64],
    )?;
    port_core::record_provenance(
        data_dir,
        "embedded:fixtures/cards.json",
        &sha,
        FIXTURE_CARDS.len(),
    )?;
    Ok(true)
}

fn json_string_vec(text: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(text).unwrap_or_default()
}

fn upsert_cards(conn: &Connection, cards: &[Card]) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    for card in cards {
        tx.execute(
            "INSERT OR REPLACE INTO cards(
                id, name, mana_cost, cmc, type_line, layout, colors, color_identity,
                types, supertypes, subtypes, oracle_text, flavor_text, nameless_text,
                reminderless_text, power, toughness, rating, image_name, updated_at
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,datetime('now'))",
            params![
                card.id,
                card.name,
                card.mana_cost,
                card.cmc,
                card.type_line,
                card.layout,
                serde_json::to_string(&card.colors)?,
                serde_json::to_string(&card.color_identity)?,
                serde_json::to_string(&card.types)?,
                serde_json::to_string(&card.supertypes)?,
                serde_json::to_string(&card.subtypes)?,
                card.oracle_text,
                card.flavor_text,
                card.nameless_text,
                card.reminderless_text,
                card.power,
                card.toughness,
                card.rating,
                card.image_name
            ],
        )?;
        tx.execute("DELETE FROM printings WHERE card_id = ?1", [&card.id])?;
        tx.execute("DELETE FROM legalities WHERE card_id = ?1", [&card.id])?;
        tx.execute("DELETE FROM rulings WHERE card_id = ?1", [&card.id])?;
        for p in &card.printings {
            tx.execute(
                "INSERT INTO printings(
                    card_id, multiverseid, set_code, set_name, rarity, artist, flavor,
                    number, low_price, med_price, hi_price, foil_price, mtgo_price,
                    mtgo_foil_price, image_uri, store_link, mtgo_store_link
                 ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)",
                params![
                    card.id,
                    p.multiverseid,
                    p.set_code,
                    p.set_name,
                    p.rarity,
                    p.artist,
                    p.flavor,
                    p.number,
                    p.low_price,
                    p.med_price,
                    p.hi_price,
                    p.foil_price,
                    p.mtgo_price,
                    p.mtgo_foil_price,
                    p.image_uri,
                    p.store_link,
                    p.mtgo_store_link
                ],
            )?;
        }
        for (format, status) in &card.legalities {
            tx.execute(
                "INSERT INTO legalities(card_id, format, status) VALUES (?1,?2,?3)",
                params![card.id, format, status],
            )?;
        }
        for r in &card.rulings {
            tx.execute(
                "INSERT INTO rulings(card_id, ruling_date, text) VALUES (?1,?2,?3)",
                params![card.id, r.date, r.text],
            )?;
        }
        tx.execute("DELETE FROM cards_fts WHERE id = ?1", [&card.id])?;
        tx.execute(
            "INSERT INTO cards_fts(id, name, oracle_text, type_line, flavor_text, nameless_text)
             VALUES (?1,?2,?3,?4,?5,?6)",
            params![
                card.id,
                card.name,
                format!("{} {} {}", card.oracle_text, card.reminderless_text, card.nameless_text),
                card.type_line,
                card.flavor_text,
                card.nameless_text
            ],
        )?;
    }
    tx.commit()?;
    Ok(())
}

pub fn load_cards(conn: &Connection) -> Result<Vec<Card>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, mana_cost, cmc, type_line, layout, colors, color_identity,
                types, supertypes, subtypes, oracle_text, flavor_text, nameless_text,
                reminderless_text, power, toughness, rating, image_name
         FROM cards ORDER BY name COLLATE NOCASE, id",
    )?;
    let rows: Vec<Card> = stmt
        .query_map([], |row| {
            Ok(Card {
                id: row.get(0)?,
                name: row.get(1)?,
                mana_cost: row.get(2)?,
                cmc: row.get(3)?,
                type_line: row.get(4)?,
                layout: row.get(5)?,
                colors: json_string_vec(&row.get::<_, String>(6)?),
                color_identity: json_string_vec(&row.get::<_, String>(7)?),
                types: json_string_vec(&row.get::<_, String>(8)?),
                supertypes: json_string_vec(&row.get::<_, String>(9)?),
                subtypes: json_string_vec(&row.get::<_, String>(10)?),
                oracle_text: row.get(11)?,
                flavor_text: row.get(12)?,
                nameless_text: row.get(13)?,
                reminderless_text: row.get(14)?,
                power: row.get(15)?,
                toughness: row.get(16)?,
                rating: row.get(17)?,
                image_name: row.get(18)?,
                legalities: BTreeMap::new(),
                rulings: Vec::new(),
                printings: Vec::new(),
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut out = Vec::with_capacity(rows.len());
    for mut card in rows {
        {
            let mut st = conn.prepare(
                "SELECT multiverseid, set_code, set_name, rarity, artist, flavor, number,
                        low_price, med_price, hi_price, foil_price, mtgo_price,
                        mtgo_foil_price, image_uri, store_link, mtgo_store_link
                 FROM printings WHERE card_id = ?1 ORDER BY set_code, multiverseid",
            )?;
            let printing_rows = st.query_map([&card.id], |r| {
                Ok(Printing {
                    multiverseid: r.get(0)?,
                    set_code: r.get(1)?,
                    set_name: r.get(2)?,
                    rarity: r.get(3)?,
                    artist: r.get(4)?,
                    flavor: r.get(5)?,
                    number: r.get(6)?,
                    low_price: r.get(7)?,
                    med_price: r.get(8)?,
                    hi_price: r.get(9)?,
                    foil_price: r.get(10)?,
                    mtgo_price: r.get(11)?,
                    mtgo_foil_price: r.get(12)?,
                    image_uri: r.get(13)?,
                    store_link: r.get(14)?,
                    mtgo_store_link: r.get(15)?,
                })
            })?;
            for p in printing_rows {
                card.printings.push(p?);
            }
        }
        {
            let mut st = conn.prepare("SELECT format, status FROM legalities WHERE card_id = ?1 ORDER BY format")?;
            let rows = st.query_map([&card.id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            for row in rows {
                let (format, status) = row?;
                card.legalities.insert(format, status);
            }
        }
        {
            let mut st = conn.prepare("SELECT ruling_date, text FROM rulings WHERE card_id = ?1 ORDER BY id")?;
            let rows = st.query_map([&card.id], |r| {
                Ok(Ruling {
                    date: r.get(0)?,
                    text: r.get(1)?,
                })
            })?;
            for row in rows {
                card.rulings.push(row?);
            }
        }
        out.push(card);
    }
    Ok(out)
}

pub fn import_payload(conn: &Connection, data_dir: &Path, raw: &str, source: &str) -> Result<Value> {
    let cards = parse_cards_payload(raw).map_err(|e| anyhow!(e))?;
    upsert_cards(conn, &cards)?;
    let sha = port_core::sha256_hex(raw.as_bytes());
    conn.execute(
        "INSERT INTO imports(kind, source, sha256, bytes, records) VALUES ('cards', ?1, ?2, ?3, ?4)",
        params![source, sha, raw.len() as i64, cards.len() as i64],
    )?;
    let import_id = conn.last_insert_rowid();
    port_core::record_provenance(data_dir, source, &sha, raw.len())?;
    let totals = status_counts(conn)?;
    Ok(json!({
        "object": "card_import",
        "imported": cards.len(),
        "records": cards.len(),
        "sha256": sha,
        "bytes": raw.len(),
        "source": source,
        "import_id": import_id,
        "cards_total": totals.cards,
        "printings_total": totals.printings
    }))
}

pub fn export_payload(conn: &Connection) -> Result<Value> {
    let cards = load_cards(conn)?;
    Ok(json!({
        "schema": "port-p30-mtg-hunter.export.v1",
        "cards": cards
    }))
}

#[derive(Default, Serialize)]
pub struct Counts {
    pub cards: i64,
    pub printings: i64,
    pub rulings: i64,
    pub legalities: i64,
    pub imports: i64,
    pub alerts: i64,
    pub alert_matches: i64,
}

pub fn status_counts(conn: &Connection) -> Result<Counts> {
    let one = |sql: &str| -> Result<i64> { Ok(conn.query_row(sql, [], |r| r.get(0))?) };
    Ok(Counts {
        cards: one("SELECT COUNT(*) FROM cards")?,
        printings: one("SELECT COUNT(*) FROM printings")?,
        rulings: one("SELECT COUNT(*) FROM rulings")?,
        legalities: one("SELECT COUNT(*) FROM legalities")?,
        imports: one("SELECT COUNT(*) FROM imports")?,
        alerts: one("SELECT COUNT(*) FROM alerts")?,
        alert_matches: one("SELECT COUNT(*) FROM alert_matches")?,
    })
}

pub fn provenance_entries(data_dir: &Path) -> Result<Vec<Value>> {
    let path = data_dir.join("provenance.jsonl");
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Ok(v) = serde_json::from_str::<Value>(line) {
            out.push(v);
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// FTS candidate prefilter and scoring
// ---------------------------------------------------------------------------

fn fts_terms(expr: &Expr, out: &mut Vec<String>) {
    match expr {
        Expr::Term { raw, prefix, phrase } => {
            if raw.contains('~') {
                return;
            }
            let toks = text_tokens(raw);
            if toks.is_empty() {
                return;
            }
            if *phrase {
                let joined = toks.join(" ");
                out.push(format!("\"{}\"", joined.replace('"', "\"\"")));
            } else if *prefix {
                out.push(format!("{}*", toks[0]));
            } else {
                out.push(toks[0].clone());
            }
        }
        Expr::Not(_) => {}
        Expr::And(a, b) | Expr::Or(a, b) => {
            fts_terms(a, out);
            fts_terms(b, out);
        }
    }
}

fn fts_field_clause(column: &str, expr: &Expr) -> Option<String> {
    let mut terms = Vec::new();
    fts_terms(expr, &mut terms);
    terms.sort();
    terms.dedup();
    if terms.is_empty() {
        return None;
    }
    Some(format!("{column} : ({})", terms.join(" OR ")))
}

fn query_text_expressions(query: &SearchQuery) -> Vec<(MatchField, Option<Expr>)> {
    let mut out = Vec::new();
    let defs = [
        (query.q.as_deref(), query.q_op.as_str(), MatchField::Name),
        (query.oracle.as_deref(), query.oracle_op.as_str(), MatchField::Oracle),
        (query.flavor.as_deref(), query.flavor_op.as_str(), MatchField::Flavor),
        (query.type_q.as_deref(), query.type_op_q.as_str(), MatchField::Type),
    ];
    for (text, op_text, field) in defs {
        let expr = text
            .filter(|t| !t.trim().is_empty())
            .and_then(|t| parse_query(t, parse_op(op_text).unwrap_or(QueryOp::And)).ok().flatten());
        out.push((field, expr));
    }
    out
}

pub fn fts_candidates(
    conn: &Connection,
    query: &SearchQuery,
) -> Result<Option<(HashSet<String>, HashMap<String, f64>)>> {
    let mut clauses = Vec::new();
    for (field, expr) in query_text_expressions(query) {
        if let Some(expr) = expr {
            let column = match field {
                MatchField::Name => "name",
                MatchField::Oracle => "oracle_text",
                MatchField::Flavor => "flavor_text",
                MatchField::Type => "type_line",
            };
            if let Some(clause) = fts_field_clause(column, &expr) {
                clauses.push(clause);
            }
        }
    }
    if clauses.is_empty() {
        return Ok(None);
    }
    let match_expr = clauses.join(" AND ");
    let mut stmt = conn.prepare("SELECT id, -bm25(cards_fts) AS score FROM cards_fts WHERE cards_fts MATCH ?1 ORDER BY score DESC, id")?;
    let rows = stmt.query_map([&match_expr], |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?)))?;
    let mut ids = HashSet::new();
    let mut scores = HashMap::new();
    for row in rows {
        let (id, raw_score) = row?;
        ids.insert(id.clone());
        scores.insert(id, 1.0 + raw_score);
    }
    Ok(Some((ids, scores)))
}

pub fn search_db(conn: &Connection, mut query: SearchQuery) -> Result<Value> {
    validate_search_query(&mut query).map_err(|e| anyhow!(e))?;
    let cards = load_cards(conn)?;
    let fts = fts_candidates(conn, &query)?;
    let outcome = match &fts {
        Some((ids, scores)) => search_outcome_with_scores(&cards, &query, Some(scores), Some(ids)),
        None => search_outcome_with_scores(&cards, &query, None, None),
    };
    Ok(search_outcome_to_json(&outcome))
}

pub fn matched_cards_db(conn: &Connection, mut query: SearchQuery) -> Result<Vec<Card>> {
    validate_search_query(&mut query).map_err(|e| anyhow!(e))?;
    let cards = load_cards(conn)?;
    let fts = fts_candidates(conn, &query)?;
    let outcome = match &fts {
        Some((ids, scores)) => search_outcome_with_scores(&cards, &query, Some(scores), Some(ids)),
        None => search_outcome_with_scores(&cards, &query, None, None),
    };
    Ok(outcome.hits.into_iter().map(|(c, _)| c).collect())
}

pub fn facets_db(conn: &Connection, mut query: SearchQuery) -> Result<Value> {
    validate_search_query(&mut query).map_err(|e| anyhow!(e))?;
    query.page = 1;
    query.limit = 200;
    let cards = matched_cards_db(conn, query.clone())?;
    Ok(json!({
        "object": "facets",
        "total": cards.len(),
        "facets": compute_facets(&cards)
    }))
}

pub fn deals_db(conn: &Connection, query: Option<DealQuery>) -> Result<Value> {
    let cards = load_cards(conn)?;
    compute_deals(&cards, query).map_err(|e| anyhow!(e))
}

pub fn card_detail_db(conn: &Connection, ident: &str) -> Result<Value> {
    let cards = load_cards(conn)?;
    let card = find_card(&cards, ident)
        .ok_or_else(|| anyhow!("not_found: card `{ident}` not found"))?;
    Ok(card_detail_json(card))
}

// ---------------------------------------------------------------------------
// Alert persistence
// ---------------------------------------------------------------------------

fn parse_alert_query(text: &str) -> SearchQuery {
    serde_json::from_str::<SearchQuery>(text).unwrap_or_default()
}

fn alert_row_to_json(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let id: i64 = row.get(0)?;
    let name: String = row.get(1)?;
    let query_json: String = row.get(2)?;
    let max_price: Option<f64> = row.get(3)?;
    let created_at: String = row.get(4)?;
    let last_checked_at: Option<String> = row.get(5)?;
    let match_count: i64 = row.get(6)?;
    Ok(json!({
        "id": id,
        "name": name,
        "query": parse_alert_query(&query_json),
        "max_price": max_price,
        "created_at": created_at,
        "last_checked_at": last_checked_at,
        "match_count": match_count
    }))
}

pub fn create_alert(conn: &Connection, spec: AlertSpec) -> Result<Value> {
    let normalized_query = validate_alert_spec(&spec).map_err(|e| anyhow!(e))?;
    let exists: Option<i64> = conn
        .query_row("SELECT id FROM alerts WHERE name = ?1", [spec.name.trim()], |r| r.get(0))
        .optional()?;
    if exists.is_some() {
        return Err(anyhow!("bad_request: alert name already exists"));
    }
    conn.execute(
        "INSERT INTO alerts(name, query_json, max_price) VALUES (?1, ?2, ?3)",
        params![spec.name.trim(), serde_json::to_string(&normalized_query)?, spec.max_price],
    )?;
    let id = conn.last_insert_rowid();
    get_alert(conn, id)
}

pub fn get_alert(conn: &Connection, id: i64) -> Result<Value> {
    let sql = "SELECT a.id, a.name, a.query_json, a.max_price, a.created_at, a.last_checked_at,
                      (SELECT COUNT(*) FROM alert_matches m WHERE m.alert_id = a.id)
               FROM alerts a WHERE a.id = ?1";
    conn.query_row(sql, [id], alert_row_to_json)
        .optional()?
        .ok_or_else(|| anyhow!("not_found: alert `{id}` not found"))
}

pub fn list_alerts(conn: &Connection) -> Result<Value> {
    let sql = "SELECT a.id, a.name, a.query_json, a.max_price, a.created_at, a.last_checked_at,
                      (SELECT COUNT(*) FROM alert_matches m WHERE m.alert_id = a.id)
               FROM alerts a ORDER BY a.id";
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([], alert_row_to_json)?;
    let mut alerts = Vec::new();
    for row in rows {
        alerts.push(row?);
    }
    Ok(json!({"object": "alert_list", "count": alerts.len(), "alerts": alerts}))
}

pub fn delete_alert(conn: &Connection, id: i64) -> Result<Value> {
    let changed = conn.execute("DELETE FROM alerts WHERE id = ?1", [id])?;
    if changed == 0 {
        return Err(anyhow!("not_found: alert `{id}` not found"));
    }
    Ok(json!({"object": "alert_delete", "deleted": true, "id": id}))
}

pub fn check_alert(conn: &Connection, id: i64) -> Result<Value> {
    let spec_row: Option<(String, String, Option<f64>)> = conn
        .query_row(
            "SELECT name, query_json, max_price FROM alerts WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let (name, query_json, max_price) = spec_row
        .ok_or_else(|| anyhow!("not_found: alert `{id}` not found"))?;
    let spec = AlertSpec {
        name,
        query: parse_alert_query(&query_json),
        max_price,
    };
    let cards = load_cards(conn)?;
    let matches = alert_matches(&cards, &spec).map_err(|e| anyhow!(e))?;
    let mut seen_stmt = conn.prepare("SELECT card_id FROM alert_matches WHERE alert_id = ?1")?;
    let seen: HashSet<String> = seen_stmt
        .query_map([id], |r| r.get::<_, String>(0))?
        .collect::<std::result::Result<HashSet<_>, _>>()?;
    let fresh = diff_new_matches(&matches, &seen);
    let tx = conn.unchecked_transaction()?;
    for m in &matches {
        tx.execute(
            "INSERT OR IGNORE INTO alert_matches(alert_id, card_id) VALUES (?1, ?2)",
            params![id, m.card_id],
        )?;
    }
    tx.execute(
        "UPDATE alerts SET last_checked_at = datetime('now') WHERE id = ?1",
        [id],
    )?;
    tx.commit()?;
    let checked_at: Option<String> = conn
        .query_row("SELECT last_checked_at FROM alerts WHERE id = ?1", [id], |r| r.get(0))
        .optional()?
        .flatten();
    Ok(json!({
        "object": "alert_check",
        "alert_id": id,
        "name": spec.name,
        "checked_at": checked_at,
        "total_matches": matches.len(),
        "new_count": fresh.len(),
        "matches": matches,
        "new_matches": fresh
    }))
}

pub fn check_all_alerts(conn: &Connection) -> Result<Value> {
    let ids: Vec<i64> = {
        let mut stmt = conn.prepare("SELECT id FROM alerts ORDER BY id")?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()?
    };
    let mut results = Vec::new();
    let mut total_new = 0usize;
    for id in ids {
        let res = check_alert(conn, id)?;
        total_new += res["new_count"].as_u64().unwrap_or(0) as usize;
        results.push(res);
    }
    Ok(json!({
        "object": "alert_check_all",
        "checked": results.len(),
        "total_new": total_new,
        "alerts": results
    }))
}


#[cfg(test)]
mod tests;
