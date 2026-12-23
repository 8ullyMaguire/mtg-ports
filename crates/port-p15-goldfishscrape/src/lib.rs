//! P15 — GoldfishScrape clean-room parity port library.
//!
//! Local-first deck/price/format pages computed from an embedded, clean-room
//! fixture corpus. No live-site scraping: source modes are explicit and the
//! upstream scraping source names are refused by name. SQLite lives under
//! `--data-dir`; every seed/import is SHA-256 hashed and appended to
//! `<data-dir>/provenance.jsonl`.

use anyhow::{anyhow, Context, Result};
use port_core::{open_db, record_provenance, sha256_hex};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

pub const PORT_ID: &str = "p15-goldfishscrape";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub const FIXTURE_DECKS: &str = include_str!("../fixtures/decks.json");
pub const FIXTURE_PRICES: &str = include_str!("../fixtures/prices.json");
pub const FIXTURE_FORMATS: &str = include_str!("../fixtures/formats.json");
pub const FIXTURE_ALIASES: &str = include_str!("../fixtures/aliases.json");
pub const FIXTURE_SOURCES: &str = include_str!("../fixtures/sources.json");
pub const MIGRATION_0001: &str = include_str!("../migrations/0001_init.sql");
pub const APP_CSS: &str = include_str!("../assets/app.css");

fn port_err(code: &str, detail: impl std::fmt::Display) -> anyhow::Error {
    anyhow!("{code}: {detail}")
}

/// Names, SHA-256 hashes and byte sizes of every embedded fixture/asset/migration.
pub fn fixture_hashes() -> Vec<(&'static str, String, usize)> {
    let files: [(&'static str, &'static str); 7] = [
        ("fixtures/decks.json", FIXTURE_DECKS),
        ("fixtures/prices.json", FIXTURE_PRICES),
        ("fixtures/formats.json", FIXTURE_FORMATS),
        ("fixtures/aliases.json", FIXTURE_ALIASES),
        ("fixtures/sources.json", FIXTURE_SOURCES),
        ("migrations/0001_init.sql", MIGRATION_0001),
        ("assets/app.css", APP_CSS),
    ];
    files
        .iter()
        .map(|(name, content)| (*name, sha256_hex(content.as_bytes()), content.len()))
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CardEntry {
    pub quantity: i64,
    pub name: String,
    #[serde(default)]
    pub set_code: Option<String>,
    #[serde(default)]
    pub collector_number: Option<String>,
    #[serde(default)]
    pub foil: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Counts {
    pub mainboard: i64,
    pub sideboard: i64,
    pub commander: i64,
    pub total: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ParsedDeck {
    pub mainboard: Vec<CardEntry>,
    pub sideboard: Vec<CardEntry>,
    pub commander: Vec<CardEntry>,
    pub mainboard_dict: BTreeMap<String, i64>,
    pub sideboard_dict: BTreeMap<String, i64>,
    pub commander_dict: BTreeMap<String, i64>,
    pub counts: Counts,
    pub hash: String,
}

fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Deterministic card-name normalisation: unicode punctuation folding,
/// whitespace collapse, split-card separator spacing, foil/outer punctuation trim.
pub fn normalize_name(raw: &str) -> String {
    let mut folded = String::with_capacity(raw.len());
    for ch in raw.chars() {
        let mapped = match ch {
            '\u{2018}' | '\u{2019}' => '\'',
            '\u{201C}' | '\u{201D}' => '"',
            '\u{2013}' | '\u{2014}' => '-',
            '\u{00A0}' => ' ',
            c => c,
        };
        folded.push(mapped);
    }
    let collapsed = collapse_ws(&folded);
    let split_norm = if collapsed.contains("//") {
        collapsed
            .split("//")
            .map(|part| part.trim())
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" // ")
    } else {
        collapsed
    };
    let mut trimmed = split_norm
        .trim_matches(|c: char| c == '*' || c.is_whitespace())
        .to_string();
    while trimmed.ends_with('.') || trimmed.ends_with(',') {
        trimmed.pop();
    }
    collapse_ws(&trimmed)
}

/// Apply `clean_database()` card-name cleanup rules: normalise first, then
/// fixture alias correction (case-insensitive), then canonical casing from the
/// local price catalogue. Returns the cleaned name and applied rule labels.
pub fn clean_card_name(
    raw: &str,
    aliases: &BTreeMap<String, String>,
    canonical: &BTreeMap<String, String>,
) -> (String, Vec<String>) {
    let normalized = normalize_name(raw);
    let mut result = normalized.clone();
    let mut rules = Vec::new();
    if result != raw {
        rules.push("normalize".to_string());
    }
    let alias_key = normalized.to_ascii_lowercase();
    if let Some(alias) = aliases.get(&alias_key) {
        if alias != &result {
            result = alias.clone();
            rules.push("alias".to_string());
        }
    }
    let canon_key = result.to_ascii_lowercase();
    if let Some(canon) = canonical.get(&canon_key) {
        if canon != &result {
            result = canon.clone();
            rules.push("canonical_case".to_string());
        }
    }
    (result, rules)
}

fn parse_qty_token(token: &str) -> Option<i64> {
    let t = token.trim();
    if t.is_empty() {
        return None;
    }
    let digits = t
        .strip_suffix('x')
        .or_else(|| t.strip_suffix('X'))
        .unwrap_or(t);
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse::<i64>().ok()
}

fn valid_set_code(raw: &str) -> bool {
    let t = raw.trim();
    (2..=6).contains(&t.len()) && t.chars().all(|c| c.is_ascii_alphanumeric())
}

fn dict_for(entries: &[CardEntry]) -> BTreeMap<String, i64> {
    let mut map = BTreeMap::new();
    for entry in entries {
        *map.entry(entry.name.clone()).or_insert(0) += entry.quantity;
    }
    map
}

fn sort_entries(entries: &mut [CardEntry]) {
    entries.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.set_code.cmp(&b.set_code))
            .then_with(|| a.collector_number.cmp(&b.collector_number))
            .then_with(|| a.foil.cmp(&b.foil))
    });
}

fn merge_entries(entries: Vec<CardEntry>) -> Vec<CardEntry> {
    let mut merged: Vec<CardEntry> = Vec::new();
    for entry in entries {
        if let Some(existing) = merged.iter_mut().find(|e| {
            e.name.eq_ignore_ascii_case(&entry.name)
                && e.set_code == entry.set_code
                && e.collector_number == entry.collector_number
                && e.foil == entry.foil
        }) {
            existing.quantity += entry.quantity;
        } else {
            merged.push(entry);
        }
    }
    sort_entries(&mut merged);
    merged
}

/// Canonical hash over sorted section/quantity/name/set/collector/foil lines.
pub fn canonical_hash(
    mainboard: &[CardEntry],
    sideboard: &[CardEntry],
    commander: &[CardEntry],
) -> String {
    let mut buf = String::new();
    for (section, entries) in [
        ("mainboard", mainboard),
        ("sideboard", sideboard),
        ("commander", commander),
    ] {
        let mut sorted: Vec<&CardEntry> = entries.iter().collect();
        sorted.sort_by(|a, b| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.set_code.cmp(&b.set_code))
                .then_with(|| a.collector_number.cmp(&b.collector_number))
                .then_with(|| a.foil.cmp(&b.foil))
        });
        for e in sorted {
            buf.push_str(section);
            buf.push('|');
            buf.push_str(&e.quantity.to_string());
            buf.push('|');
            buf.push_str(&e.name);
            buf.push('|');
            buf.push_str(e.set_code.as_deref().unwrap_or(""));
            buf.push('|');
            buf.push_str(e.collector_number.as_deref().unwrap_or(""));
            buf.push('|');
            buf.push_str(if e.foil { "1" } else { "0" });
            buf.push('\n');
        }
    }
    sha256_hex(buf.as_bytes())
}

/// Deterministic MTGGoldfish-style decklist parser/normaliser.
pub fn parse_decklist(raw: &str) -> Result<ParsedDeck> {
    let mut current_section = "mainboard";
    let mut mainboard: Vec<CardEntry> = Vec::new();
    let mut sideboard: Vec<CardEntry> = Vec::new();
    let mut commander: Vec<CardEntry> = Vec::new();

    for (idx, line) in raw.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut effective = trimmed;
        let mut line_section: Option<&str> = None;
        if trimmed.get(..3).map(|p| p.eq_ignore_ascii_case("sb:")).unwrap_or(false) {
            effective = trimmed[3..].trim();
            line_section = Some("sideboard");
        } else {
            let bare = trimmed.trim_end_matches(':').trim();
            match bare.to_ascii_lowercase().as_str() {
                "deck" | "mainboard" | "main" | "main deck" | "maindeck" => {
                    current_section = "mainboard";
                    continue;
                }
                "sideboard" | "side" => {
                    current_section = "sideboard";
                    continue;
                }
                "commander" => {
                    current_section = "commander";
                    continue;
                }
                "maybeboard" | "companion" | "tokens" => {
                    return Err(port_err(
                        "bad_decklist",
                        format!("line {line_no}: unsupported section '{bare}'"),
                    ));
                }
                _ => {}
            }
        }
        if effective.is_empty() {
            continue;
        }
        let tokens: Vec<&str> = effective.split_whitespace().collect();
        if tokens.is_empty() {
            continue;
        }
        let quantity;
        let mut name_tokens: Vec<&str>;
        if let Some(q) = parse_qty_token(tokens[0]) {
            quantity = q;
            name_tokens = tokens[1..].to_vec();
        } else if tokens.len() >= 2 {
            if let Some(q) = parse_qty_token(tokens[tokens.len() - 1]) {
                quantity = q;
                name_tokens = tokens[..tokens.len() - 1].to_vec();
            } else {
                return Err(port_err(
                    "bad_decklist",
                    format!("line {line_no}: missing quantity in '{effective}'"),
                ));
            }
        } else {
            return Err(port_err(
                "bad_decklist",
                format!("line {line_no}: missing quantity in '{effective}'"),
            ));
        }
        if quantity <= 0 || quantity > 999 {
            return Err(port_err(
                "bad_decklist",
                format!("line {line_no}: invalid quantity {quantity}"),
            ));
        }
        let mut foil = false;
        if let Some(last) = name_tokens.last() {
            let lower = last.to_ascii_lowercase();
            if lower == "*f*" || lower == "(foil)" || lower == "[foil]" {
                foil = true;
                name_tokens.pop();
            }
        }
        if name_tokens.is_empty() {
            return Err(port_err(
                "bad_decklist",
                format!("line {line_no}: missing card name"),
            ));
        }
        let mut name_str = collapse_ws(&name_tokens.join(" "));
        let mut set_code = None;
        let mut collector_number = None;
        if let Some(open) = name_str.rfind('(') {
            if let Some(close_rel) = name_str[open + 1..].find(')') {
                let close = open + 1 + close_rel;
                let inside = &name_str[open + 1..close];
                let after = name_str[close + 1..].trim();
                let after_tokens: Vec<&str> = after.split_whitespace().collect();
                if valid_set_code(inside) && after_tokens.len() <= 1 {
                    let before = name_str[..open].trim();
                    if !before.is_empty() {
                        set_code = Some(inside.trim().to_ascii_uppercase());
                        if let Some(collector) = after_tokens.first() {
                            collector_number = Some((*collector).to_string());
                        }
                        name_str = before.to_string();
                    }
                }
            }
        }
        name_str = normalize_name(&name_str);
        if name_str.is_empty() {
            return Err(port_err(
                "bad_decklist",
                format!("line {line_no}: missing card name"),
            ));
        }
        let entry = CardEntry {
            quantity,
            name: name_str,
            set_code,
            collector_number,
            foil,
        };
        let section = line_section.unwrap_or(current_section);
        match section {
            "mainboard" => mainboard.push(entry),
            "sideboard" => sideboard.push(entry),
            "commander" => commander.push(entry),
            _ => unreachable!(),
        }
    }

    let mainboard = merge_entries(mainboard);
    let sideboard = merge_entries(sideboard);
    let commander = merge_entries(commander);
    if mainboard.is_empty() && sideboard.is_empty() && commander.is_empty() {
        return Err(port_err("bad_decklist", "decklist contains no cards"));
    }
    let sum = |entries: &[CardEntry]| -> i64 { entries.iter().map(|e| e.quantity).sum() };
    let counts = Counts {
        mainboard: sum(&mainboard),
        sideboard: sum(&sideboard),
        commander: sum(&commander),
        total: sum(&mainboard) + sum(&sideboard) + sum(&commander),
    };
    let hash = canonical_hash(&mainboard, &sideboard, &commander);
    Ok(ParsedDeck {
        mainboard_dict: dict_for(&mainboard),
        sideboard_dict: dict_for(&sideboard),
        commander_dict: dict_for(&commander),
        mainboard,
        sideboard,
        commander,
        counts,
        hash,
    })
}

fn slugify(input: &str) -> String {
    let mut out = String::new();
    let mut last_dash = true;
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "deck".to_string()
    } else {
        out
    }
}

#[derive(Debug, Deserialize)]
struct SourceSeed {
    name: String,
    enabled: bool,
    reason: String,
}

#[derive(Debug, Deserialize)]
struct FormatSeed {
    code: String,
    name: String,
    #[serde(default)]
    legal_sets: Vec<String>,
    #[serde(default)]
    banned: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct PriceSeed {
    card_name: String,
    #[serde(default)]
    set_code: String,
    #[serde(default)]
    collector_number: String,
    #[serde(default)]
    vendor: String,
    #[serde(default)]
    usd: Option<f64>,
    #[serde(default)]
    tix: Option<f64>,
    #[serde(default)]
    eur: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct DeckSeed {
    slug: String,
    name: String,
    author: String,
    format: String,
    archetype: String,
    #[serde(default)]
    event: String,
    #[serde(default)]
    date: String,
    decklist: String,
}

#[derive(Debug, Clone)]
struct DeckMeta {
    id: i64,
    slug: String,
    name: String,
    author: String,
    format: String,
    archetype: String,
    event: String,
    date: String,
    source: String,
    source_sha256: String,
    raw_decklist: String,
}

#[derive(Debug, Clone)]
struct FormatData {
    code: String,
    name: String,
    legal_sets: Vec<String>,
    banned: Vec<String>,
}

#[derive(Debug, Clone)]
struct PricePrinting {
    set_code: String,
    collector_number: String,
    vendor: String,
    usd: Option<f64>,
    tix: Option<f64>,
    eur: Option<f64>,
}

impl PricePrinting {
    fn to_json(&self) -> Value {
        json!({
            "set_code": self.set_code,
            "collector_number": self.collector_number,
            "vendor": self.vendor,
            "usd": self.usd,
            "tix": self.tix,
            "eur": self.eur,
        })
    }
}

#[derive(Debug, Clone, Default)]
struct BestPrices {
    usd: Option<f64>,
    tix: Option<f64>,
    eur: Option<f64>,
}

fn sort_printings(printings: &mut [PricePrinting]) {
    printings.sort_by(|a, b| {
        let au = a.usd.unwrap_or(f64::INFINITY);
        let bu = b.usd.unwrap_or(f64::INFINITY);
        au.partial_cmp(&bu)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.set_code.cmp(&b.set_code))
            .then_with(|| a.collector_number.cmp(&b.collector_number))
            .then_with(|| a.vendor.cmp(&b.vendor))
    });
}

#[derive(Debug, Clone, Default)]
pub struct ImportDeckOpts {
    pub name: Option<String>,
    pub author: Option<String>,
    pub format: Option<String>,
    pub archetype: Option<String>,
    pub event: Option<String>,
    pub date: Option<String>,
}

struct DeckImport {
    slug: String,
    name: String,
    author: String,
    format: String,
    archetype: String,
    event: String,
    date: String,
    source: Option<String>,
    source_sha256: String,
    raw_decklist: String,
    parsed: ParsedDeck,
}

struct PriceImport {
    card_name: String,
    set_code: String,
    collector_number: String,
    vendor: String,
    usd: Option<f64>,
    tix: Option<f64>,
    eur: Option<f64>,
}

struct FormatImport {
    code: String,
    name: String,
    legal_sets: Vec<String>,
    banned: Vec<String>,
}

#[derive(Default)]
struct DatasetPayload {
    decks: Vec<DeckImport>,
    prices: Vec<PriceImport>,
    formats: Vec<FormatImport>,
    aliases: BTreeMap<String, String>,
}

fn opt_string(value: Option<&Value>, field: &str) -> Result<String> {
    match value {
        None | Some(Value::Null) => Ok(String::new()),
        Some(Value::String(s)) => Ok(s.trim().to_string()),
        _ => Err(port_err("bad_import", format!("{field} must be a string"))),
    }
}

fn req_string(value: Option<&Value>, field: &str) -> Result<String> {
    let s = opt_string(value, field)?;
    if s.is_empty() {
        Err(port_err("bad_import", format!("{field} is required")))
    } else {
        Ok(s)
    }
}

fn opt_f64(value: Option<&Value>, field: &str) -> Result<Option<f64>> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n
            .as_f64()
            .map(Some)
            .ok_or_else(|| port_err("bad_import", format!("{field} must be a number"))),
        _ => Err(port_err("bad_import", format!("{field} must be a number"))),
    }
}

fn string_array(value: Option<&Value>, field: &str) -> Result<Vec<String>> {
    match value {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => {
            let mut out = Vec::new();
            for (i, item) in items.iter().enumerate() {
                match item.as_str() {
                    Some(s) => out.push(s.to_string()),
                    None => {
                        return Err(port_err(
                            "bad_import",
                            format!("{field}[{i}] must be a string"),
                        ))
                    }
                }
            }
            Ok(out)
        }
        _ => Err(port_err("bad_import", format!("{field} must be an array"))),
    }
}

fn parse_dataset(raw: &str) -> Result<DatasetPayload> {
    let doc: Value = serde_json::from_str(raw)
        .map_err(|e| port_err("bad_import", format!("invalid JSON: {e}")))?;
    let obj = doc
        .as_object()
        .ok_or_else(|| port_err("bad_import", "dataset must be a JSON object"))?;
    let mut payload = DatasetPayload::default();
    let mut recognized = false;

    if let Some(v) = obj.get("decks") {
        recognized = true;
        let arr = v
            .as_array()
            .ok_or_else(|| port_err("bad_import", "decks must be an array"))?;
        for (i, item) in arr.iter().enumerate() {
            let o = item
                .as_object()
                .ok_or_else(|| port_err("bad_import", format!("decks[{i}] must be an object")))?;
            let name = req_string(o.get("name"), &format!("decks[{i}].name"))?;
            let raw_deck = o
                .get("raw_decklist")
                .or_else(|| o.get("decklist"))
                .and_then(|v| v.as_str())
                .ok_or_else(|| {
                    port_err(
                        "bad_import",
                        format!("decks[{i}].decklist must be a string"),
                    )
                })?
                .to_string();
            let parsed = parse_decklist(&raw_deck)
                .map_err(|e| port_err("bad_import", format!("decks[{i}].decklist: {e}")))?;
            let author = {
                let a = opt_string(o.get("author"), &format!("decks[{i}].author"))?;
                if a.is_empty() { "unknown".to_string() } else { a }
            };
            let format = {
                let f = opt_string(o.get("format"), &format!("decks[{i}].format"))?;
                if f.is_empty() { "unknown".to_string() } else { f.to_ascii_lowercase() }
            };
            let archetype = {
                let a = opt_string(o.get("archetype"), &format!("decks[{i}].archetype"))?;
                if a.is_empty() { "Unknown".to_string() } else { a }
            };
            let event = opt_string(o.get("event"), &format!("decks[{i}].event"))?;
            let date = opt_string(o.get("date"), &format!("decks[{i}].date"))?;
            let slug = {
                let s = opt_string(o.get("slug"), &format!("decks[{i}].slug"))?;
                if s.is_empty() { slugify(&name) } else { slugify(&s) }
            };
            let source = {
                let s = opt_string(o.get("source"), &format!("decks[{i}].source"))?;
                if s.is_empty() { None } else { Some(s) }
            };
            let source_sha256 = {
                let s = opt_string(o.get("source_sha256"), &format!("decks[{i}].source_sha256"))?;
                if s.is_empty() { sha256_hex(raw_deck.as_bytes()) } else { s }
            };
            payload.decks.push(DeckImport {
                slug,
                name,
                author,
                format,
                archetype,
                event,
                date,
                source,
                source_sha256,
                raw_decklist: raw_deck,
                parsed,
            });
        }
    }

    if let Some(v) = obj.get("prices") {
        recognized = true;
        let arr = v
            .as_array()
            .ok_or_else(|| port_err("bad_import", "prices must be an array"))?;
        for (i, item) in arr.iter().enumerate() {
            let o = item
                .as_object()
                .ok_or_else(|| port_err("bad_import", format!("prices[{i}] must be an object")))?;
            let card_name = req_string(o.get("card_name"), &format!("prices[{i}].card_name"))?;
            let set_code = opt_string(o.get("set_code"), &format!("prices[{i}].set_code"))?;
            let collector_number =
                opt_string(o.get("collector_number"), &format!("prices[{i}].collector_number"))?;
            let vendor = opt_string(o.get("vendor"), &format!("prices[{i}].vendor"))?;
            let usd = opt_f64(o.get("usd"), &format!("prices[{i}].usd"))?;
            let tix = opt_f64(o.get("tix"), &format!("prices[{i}].tix"))?;
            let eur = opt_f64(o.get("eur"), &format!("prices[{i}].eur"))?;
            payload.prices.push(PriceImport {
                card_name,
                set_code,
                collector_number,
                vendor,
                usd,
                tix,
                eur,
            });
        }
    }

    if let Some(v) = obj.get("formats") {
        recognized = true;
        let arr = v
            .as_array()
            .ok_or_else(|| port_err("bad_import", "formats must be an array"))?;
        for (i, item) in arr.iter().enumerate() {
            let o = item
                .as_object()
                .ok_or_else(|| port_err("bad_import", format!("formats[{i}] must be an object")))?;
            let code = req_string(o.get("code"), &format!("formats[{i}].code"))?;
            let name = req_string(o.get("name"), &format!("formats[{i}].name"))?;
            let legal_sets = string_array(o.get("legal_sets"), &format!("formats[{i}].legal_sets"))?;
            let banned = string_array(o.get("banned"), &format!("formats[{i}].banned"))?;
            payload.formats.push(FormatImport {
                code: code.to_ascii_lowercase(),
                name,
                legal_sets,
                banned,
            });
        }
    }

    if let Some(v) = obj.get("aliases") {
        recognized = true;
        let map = v
            .as_object()
            .ok_or_else(|| port_err("bad_import", "aliases must be an object"))?;
        for (old, new) in map {
            let target = new
                .as_str()
                .ok_or_else(|| port_err("bad_import", "aliases values must be strings"))?;
            if target.trim().is_empty() {
                return Err(port_err("bad_import", "aliases values must be non-empty"));
            }
            payload
                .aliases
                .insert(old.trim().to_ascii_lowercase(), target.trim().to_string());
        }
    }

    if !recognized {
        return Err(port_err(
            "bad_import",
            "dataset has no decks, prices, formats or aliases",
        ));
    }
    Ok(payload)
}

fn insert_deck_cards(conn: &Connection, deck_id: i64, parsed: &ParsedDeck) -> Result<()> {
    for (section, entries) in [
        ("mainboard", &parsed.mainboard),
        ("sideboard", &parsed.sideboard),
        ("commander", &parsed.commander),
    ] {
        for e in entries {
            conn.execute(
                "INSERT INTO deck_cards(deck_id, section, quantity, name, set_code, collector_number, foil) VALUES (?1,?2,?3,?4,?5,?6,?7)",
                params![
                    deck_id,
                    section,
                    e.quantity,
                    e.name,
                    e.set_code.as_deref(),
                    e.collector_number.as_deref(),
                    if e.foil { 1 } else { 0 }
                ],
            )?;
        }
    }
    Ok(())
}

fn map_deck_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<DeckMeta> {
    Ok(DeckMeta {
        id: row.get(0)?,
        slug: row.get(1)?,
        name: row.get(2)?,
        author: row.get(3)?,
        format: row.get(4)?,
        archetype: row.get(5)?,
        event: row.get(6)?,
        date: row.get(7)?,
        source: row.get(8)?,
        source_sha256: row.get(9)?,
        raw_decklist: row.get(10)?,
    })
}

fn table_count(conn: &Connection, table: &str) -> Result<i64> {
    let n: i64 = conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))?;
    Ok(n)
}

pub struct App {
    conn: Connection,
    pub data_dir: PathBuf,
}

impl App {
    pub fn open(data_dir: &Path) -> Result<Self> {
        let conn = open_db(data_dir, &[("0001_init", MIGRATION_0001)])?;
        let mut app = App {
            conn,
            data_dir: data_dir.to_path_buf(),
        };
        app.seed()?;
        Ok(app)
    }

    fn record_embedded(&self, name: &str, content: &str) -> Result<()> {
        let hash = sha256_hex(content.as_bytes());
        record_provenance(
            &self.data_dir,
            &format!("embedded:{name}"),
            &hash,
            content.len(),
        )
    }

    fn seed(&mut self) -> Result<()> {
        if table_count(&self.conn, "sources")? == 0 {
            let rows: Vec<SourceSeed> =
                serde_json::from_str(FIXTURE_SOURCES).context("parse fixture sources")?;
            for r in &rows {
                self.conn.execute(
                    "INSERT INTO sources(name, enabled, reason) VALUES (?1,?2,?3)",
                    params![r.name, if r.enabled { 1 } else { 0 }, r.reason],
                )?;
            }
            if !rows.is_empty() {
                self.record_embedded("fixtures/sources.json", FIXTURE_SOURCES)?;
            }
        }
        if table_count(&self.conn, "aliases")? == 0 {
            let aliases: BTreeMap<String, String> =
                serde_json::from_str(FIXTURE_ALIASES).context("parse fixture aliases")?;
            for (old, new) in &aliases {
                self.conn.execute(
                    "INSERT INTO aliases(misspelling, canonical) VALUES (?1,?2)",
                    params![old.to_ascii_lowercase(), new],
                )?;
            }
            if !aliases.is_empty() {
                self.record_embedded("fixtures/aliases.json", FIXTURE_ALIASES)?;
            }
        }
        if table_count(&self.conn, "formats")? == 0 {
            let rows: Vec<FormatSeed> =
                serde_json::from_str(FIXTURE_FORMATS).context("parse fixture formats")?;
            let sha = sha256_hex(FIXTURE_FORMATS.as_bytes());
            for f in &rows {
                self.conn.execute(
                    "INSERT INTO formats(code, name, legal_sets_json, banned_json, source_sha256) VALUES (?1,?2,?3,?4,?5)",
                    params![
                        f.code.to_ascii_lowercase(),
                        f.name,
                        serde_json::to_string(&f.legal_sets)?,
                        serde_json::to_string(&f.banned)?,
                        sha
                    ],
                )?;
            }
            if !rows.is_empty() {
                self.record_embedded("fixtures/formats.json", FIXTURE_FORMATS)?;
            }
        }
        if table_count(&self.conn, "prices")? == 0 {
            let rows: Vec<PriceSeed> =
                serde_json::from_str(FIXTURE_PRICES).context("parse fixture prices")?;
            let sha = sha256_hex(FIXTURE_PRICES.as_bytes());
            for p in &rows {
                self.conn.execute(
                    "INSERT INTO prices(card_name, set_code, collector_number, vendor, usd, tix, eur, source_sha256) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                    params![
                        p.card_name,
                        p.set_code,
                        p.collector_number,
                        p.vendor,
                        p.usd,
                        p.tix,
                        p.eur,
                        sha
                    ],
                )?;
            }
            if !rows.is_empty() {
                self.record_embedded("fixtures/prices.json", FIXTURE_PRICES)?;
            }
        }
        if table_count(&self.conn, "decks")? == 0 {
            let rows: Vec<DeckSeed> =
                serde_json::from_str(FIXTURE_DECKS).context("parse fixture decks")?;
            for d in &rows {
                let parsed = parse_decklist(&d.decklist)
                    .with_context(|| format!("parse fixture deck {}", d.slug))?;
                let sha = sha256_hex(d.decklist.as_bytes());
                self.conn.execute(
                    "INSERT INTO decks(slug, name, author, format, archetype, event, date, source, source_sha256, raw_decklist) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
                    params![
                        d.slug,
                        d.name,
                        d.author,
                        d.format.to_ascii_lowercase(),
                        d.archetype,
                        d.event,
                        d.date,
                        "permitted-fixture",
                        sha,
                        d.decklist
                    ],
                )?;
                let deck_id = self.conn.last_insert_rowid();
                insert_deck_cards(&self.conn, deck_id, &parsed)?;
            }
            if !rows.is_empty() {
                self.record_embedded("fixtures/decks.json", FIXTURE_DECKS)?;
            }
        }
        Ok(())
    }

    pub fn ensure_source(&self, source: Option<&str>) -> Result<String> {
        let Some(raw) = source.map(str::trim).filter(|s| !s.is_empty()) else {
            return Err(port_err(
                "source_required",
                "explicit source mode is required (permitted-fixture, user-supplied, permitted-snapshot); live scraping sources are disabled",
            ));
        };
        let row: Option<(String, i64, String)> = self
            .conn
            .query_row(
                "SELECT name, enabled, reason FROM sources WHERE lower(name)=lower(?1)",
                [raw],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        match row {
            Some((name, enabled, reason)) => {
                if enabled == 0 {
                    Err(port_err(
                        "source_disabled",
                        format!("source '{name}' is disabled: {reason}"),
                    ))
                } else {
                    Ok(name)
                }
            }
            None => Err(port_err(
                "unknown_source",
                format!(
                    "unknown source '{raw}'; allowed modes: permitted-fixture, user-supplied, permitted-snapshot"
                ),
            )),
        }
    }

    pub fn sources_summary(&self) -> Result<Value> {
        let mut stmt = self
            .conn
            .prepare("SELECT name, enabled, reason FROM sources ORDER BY rowid")?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)? != 0,
                    r.get::<_, String>(2)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let sources: Vec<Value> = rows
            .iter()
            .map(|(name, enabled, reason)| {
                json!({"name": name, "enabled": enabled, "reason": reason})
            })
            .collect();
        let enabled_count = rows.iter().filter(|(_, e, _)| *e).count();
        let disabled_count = rows.len() - enabled_count;
        Ok(json!({
            "count": rows.len(),
            "enabled_count": enabled_count,
            "disabled_count": disabled_count,
            "policy": "no default network scraping; disabled source modes are refused by name",
            "sources": sources
        }))
    }

    fn import_sha_exists(&self, sha: &str) -> Result<bool> {
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM imports WHERE sha256 = ?1",
            [sha],
            |r| r.get(0),
        )?;
        Ok(n > 0)
    }

    fn record_import(&self, kind: &str, source: &str, sha: &str, bytes: usize) -> Result<()> {
        self.conn.execute(
            "INSERT INTO imports(kind, source, sha256, bytes) VALUES (?1,?2,?3,?4)",
            params![kind, source, sha, bytes as i64],
        )?;
        record_provenance(
            &self.data_dir,
            &format!("import:{kind}:{source}"),
            sha,
            bytes,
        )
    }

    fn slug_exists(&self, slug: &str) -> Result<bool> {
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM decks WHERE slug = ?1",
            [slug],
            |r| r.get(0),
        )?;
        Ok(n > 0)
    }

    fn unique_slug(&self, base: &str, hash: &str) -> Result<String> {
        let base = if base.is_empty() { "deck" } else { base };
        if !self.slug_exists(base)? {
            return Ok(base.to_string());
        }
        let suffix: String = hash.chars().take(8).collect();
        let candidate = format!("{base}-{suffix}");
        if !self.slug_exists(&candidate)? {
            return Ok(candidate);
        }
        let mut i = 2;
        loop {
            let next = format!("{candidate}-{i}");
            if !self.slug_exists(&next)? {
                return Ok(next);
            }
            i += 1;
        }
    }

    pub fn import_decklist(
        &mut self,
        raw: &str,
        source: Option<&str>,
        opts: ImportDeckOpts,
    ) -> Result<Value> {
        let source = self.ensure_source(source)?;
        let parsed = parse_decklist(raw)?;
        let sha = sha256_hex(raw.as_bytes());
        if self.import_sha_exists(&sha)? {
            let existing_id: Option<i64> = self
                .conn
                .query_row(
                    "SELECT id FROM decks WHERE source_sha256 = ?1 ORDER BY id LIMIT 1",
                    [&sha],
                    |r| r.get(0),
                )
                .optional()?;
            return Ok(json!({
                "imported": false,
                "duplicate": true,
                "inserted": 0,
                "kind": "decklist",
                "sha256": sha,
                "source": source,
                "existing_deck_id": existing_id
            }));
        }
        let name = opts
            .name
            .unwrap_or_else(|| "Imported Deck".to_string())
            .trim()
            .to_string();
        if name.is_empty() {
            return Err(port_err("bad_request", "deck name must not be empty"));
        }
        let author = opts
            .author
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "unknown".to_string());
        let format = opts
            .format
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "unknown".to_string());
        let archetype = opts
            .archetype
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Unknown".to_string());
        let event = opts.event.unwrap_or_default();
        let date = opts.date.unwrap_or_default();
        let base_slug = slugify(&name);
        let slug = self.unique_slug(&base_slug, &sha)?;
        self.conn.execute(
            "INSERT INTO decks(slug, name, author, format, archetype, event, date, source, source_sha256, raw_decklist) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![slug, name, author, format, archetype, event, date, source, sha, raw],
        )?;
        let deck_id = self.conn.last_insert_rowid();
        insert_deck_cards(&self.conn, deck_id, &parsed)?;
        self.record_import("decklist", &source, &sha, raw.len())?;
        Ok(json!({
            "imported": true,
            "duplicate": false,
            "inserted": 1,
            "kind": "decklist",
            "sha256": sha,
            "source": source,
            "deck_id": deck_id,
            "slug": slug,
            "counts": parsed.counts
        }))
    }

    pub fn import_dataset(&mut self, raw: &str, source: Option<&str>) -> Result<Value> {
        let source = self.ensure_source(source)?;
        let sha = sha256_hex(raw.as_bytes());
        let payload = parse_dataset(raw)?;
        if self.import_sha_exists(&sha)? {
            return Ok(json!({
                "imported": false,
                "duplicate": true,
                "inserted": 0,
                "kind": "dataset",
                "sha256": sha,
                "source": source
            }));
        }
        let before_decks = table_count(&self.conn, "decks")?;
        let mut decks_skipped = 0i64;
        for d in &payload.decks {
            let existing: Option<i64> = self
                .conn
                .query_row(
                    "SELECT id FROM decks WHERE slug = ?1 OR source_sha256 = ?2 LIMIT 1",
                    params![d.slug, d.source_sha256],
                    |r| r.get(0),
                )
                .optional()?;
            if existing.is_some() {
                decks_skipped += 1;
                continue;
            }
            let slug = self.unique_slug(&d.slug, &d.source_sha256)?;
            let deck_source = d.source.clone().unwrap_or_else(|| source.clone());
            self.conn.execute(
                "INSERT INTO decks(slug, name, author, format, archetype, event, date, source, source_sha256, raw_decklist) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
                params![
                    slug,
                    d.name,
                    d.author,
                    d.format,
                    d.archetype,
                    d.event,
                    d.date,
                    deck_source,
                    d.source_sha256,
                    d.raw_decklist
                ],
            )?;
            let deck_id = self.conn.last_insert_rowid();
            insert_deck_cards(&self.conn, deck_id, &d.parsed)?;
        }
        let decks_inserted = table_count(&self.conn, "decks")? - before_decks;

        let mut prices_inserted = 0i64;
        for p in &payload.prices {
            let before = self.conn.total_changes();
            self.conn.execute(
                "INSERT OR IGNORE INTO prices(card_name, set_code, collector_number, vendor, usd, tix, eur, source_sha256) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                params![
                    p.card_name,
                    p.set_code,
                    p.collector_number,
                    p.vendor,
                    p.usd,
                    p.tix,
                    p.eur,
                    sha
                ],
            )?;
            prices_inserted += (self.conn.total_changes() - before) as i64;
        }
        let mut formats_inserted = 0i64;
        for f in &payload.formats {
            let before = self.conn.total_changes();
            self.conn.execute(
                "INSERT OR IGNORE INTO formats(code, name, legal_sets_json, banned_json, source_sha256) VALUES (?1,?2,?3,?4,?5)",
                params![
                    f.code,
                    f.name,
                    serde_json::to_string(&f.legal_sets)?,
                    serde_json::to_string(&f.banned)?,
                    sha
                ],
            )?;
            formats_inserted += (self.conn.total_changes() - before) as i64;
        }
        let mut aliases_inserted = 0i64;
        for (old, new) in &payload.aliases {
            let before = self.conn.total_changes();
            self.conn.execute(
                "INSERT OR IGNORE INTO aliases(misspelling, canonical) VALUES (?1,?2)",
                params![old, new],
            )?;
            aliases_inserted += (self.conn.total_changes() - before) as i64;
        }
        let inserted = decks_inserted + prices_inserted + formats_inserted + aliases_inserted;
        self.record_import("dataset", &source, &sha, raw.len())?;
        Ok(json!({
            "imported": true,
            "duplicate": false,
            "inserted": inserted,
            "kind": "dataset",
            "sha256": sha,
            "source": source,
            "decks_skipped": decks_skipped,
            "counts": {
                "decks": decks_inserted,
                "prices": prices_inserted,
                "formats": formats_inserted,
                "aliases": aliases_inserted
            }
        }))
    }

    pub fn export_state(&self) -> Result<Value> {
        let mut stmt = self.conn.prepare(
            "SELECT slug, name, author, format, archetype, event, date, source, source_sha256, raw_decklist FROM decks ORDER BY id",
        )?;
        let decks = stmt
            .query_map([], |r| {
                Ok(json!({
                    "slug": r.get::<_, String>(0)?,
                    "name": r.get::<_, String>(1)?,
                    "author": r.get::<_, String>(2)?,
                    "format": r.get::<_, String>(3)?,
                    "archetype": r.get::<_, String>(4)?,
                    "event": r.get::<_, String>(5)?,
                    "date": r.get::<_, String>(6)?,
                    "source": r.get::<_, String>(7)?,
                    "source_sha256": r.get::<_, String>(8)?,
                    "raw_decklist": r.get::<_, String>(9)?,
                }))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        let mut pstmt = self.conn.prepare(
            "SELECT card_name, set_code, collector_number, vendor, usd, tix, eur FROM prices ORDER BY id",
        )?;
        let prices = pstmt
            .query_map([], |r| {
                Ok(json!({
                    "card_name": r.get::<_, String>(0)?,
                    "set_code": r.get::<_, String>(1)?,
                    "collector_number": r.get::<_, String>(2)?,
                    "vendor": r.get::<_, String>(3)?,
                    "usd": r.get::<_, Option<f64>>(4)?,
                    "tix": r.get::<_, Option<f64>>(5)?,
                    "eur": r.get::<_, Option<f64>>(6)?,
                }))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        let mut fstmt = self.conn.prepare(
            "SELECT code, name, legal_sets_json, banned_json FROM formats ORDER BY rowid",
        )?;
        let formats = fstmt
            .query_map([], |r| {
                let code: String = r.get(0)?;
                let name: String = r.get(1)?;
                let legal: String = r.get(2)?;
                let banned: String = r.get(3)?;
                let legal_sets: Value = serde_json::from_str(&legal).unwrap_or(json!([]));
                let banned_cards: Value = serde_json::from_str(&banned).unwrap_or(json!([]));
                Ok(json!({"code": code, "name": name, "legal_sets": legal_sets, "banned": banned_cards}))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        let mut astmt = self
            .conn
            .prepare("SELECT misspelling, canonical FROM aliases ORDER BY misspelling")?;
        let mut aliases = serde_json::Map::new();
        let arows = astmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        for row in arows {
            let (old, new) = row?;
            aliases.insert(old, Value::String(new));
        }

        let mut sstmt = self
            .conn
            .prepare("SELECT name, enabled, reason FROM sources ORDER BY rowid")?;
        let sources = sstmt
            .query_map([], |r| {
                Ok(json!({
                    "name": r.get::<_, String>(0)?,
                    "enabled": r.get::<_, i64>(1)? != 0,
                    "reason": r.get::<_, String>(2)?
                }))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        Ok(json!({
            "port": PORT_ID,
            "version": VERSION,
            "decks": decks,
            "prices": prices,
            "formats": formats,
            "aliases": aliases,
            "sources": sources,
            "counts": {
                "decks": decks.len(),
                "prices": prices.len(),
                "formats": formats.len(),
                "aliases": aliases.len(),
                "sources": sources.len()
            }
        }))
    }

    pub fn provenance(&self) -> Result<Value> {
        let path = self.data_dir.join("provenance.jsonl");
        let mut entries = Vec::new();
        if path.exists() {
            let text = fs::read_to_string(&path)
                .with_context(|| format!("read {}", path.display()))?;
            for line in text.lines() {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
                    entries.push(value);
                }
            }
        }
        Ok(json!({
            "path": path.display().to_string(),
            "count": entries.len(),
            "entries": entries
        }))
    }

    pub fn status_summary(&self) -> Result<Value> {
        let decks = table_count(&self.conn, "decks")?;
        let deck_cards = table_count(&self.conn, "deck_cards")?;
        let prices = table_count(&self.conn, "prices")?;
        let price_cards: i64 = self
            .conn
            .query_row("SELECT COUNT(DISTINCT lower(card_name)) FROM prices", [], |r| r.get(0))?;
        let formats = table_count(&self.conn, "formats")?;
        let sources = table_count(&self.conn, "sources")?;
        let imports = table_count(&self.conn, "imports")?;
        Ok(json!({
            "port": PORT_ID,
            "version": VERSION,
            "decks": decks,
            "deck_cards": deck_cards,
            "prices": prices,
            "price_cards": price_cards,
            "formats": formats,
            "sources": sources,
            "imports": imports,
            "fixture_files": fixture_hashes().len(),
            "policy": "embedded clean-room fixtures and explicit permitted imports only; no live scraping"
        }))
    }

    fn parsed_for_deck(&self, deck_id: i64) -> Result<ParsedDeck> {
        let mut stmt = self.conn.prepare(
            "SELECT section, quantity, name, set_code, collector_number, foil FROM deck_cards WHERE deck_id = ?1 ORDER BY CASE section WHEN 'mainboard' THEN 0 WHEN 'sideboard' THEN 1 ELSE 2 END, lower(name), name, set_code, collector_number, foil, id",
        )?;
        let rows = stmt
            .query_map([deck_id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    CardEntry {
                        quantity: r.get(1)?,
                        name: r.get(2)?,
                        set_code: r.get(3)?,
                        collector_number: r.get(4)?,
                        foil: r.get::<_, i64>(5)? != 0,
                    },
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut mainboard = Vec::new();
        let mut sideboard = Vec::new();
        let mut commander = Vec::new();
        for (section, entry) in rows {
            match section.as_str() {
                "mainboard" => mainboard.push(entry),
                "sideboard" => sideboard.push(entry),
                "commander" => commander.push(entry),
                _ => {}
            }
        }
        sort_entries(&mut mainboard);
        sort_entries(&mut sideboard);
        sort_entries(&mut commander);
        let sum = |entries: &[CardEntry]| -> i64 { entries.iter().map(|e| e.quantity).sum() };
        let counts = Counts {
            mainboard: sum(&mainboard),
            sideboard: sum(&sideboard),
            commander: sum(&commander),
            total: sum(&mainboard) + sum(&sideboard) + sum(&commander),
        };
        let hash = canonical_hash(&mainboard, &sideboard, &commander);
        Ok(ParsedDeck {
            mainboard_dict: dict_for(&mainboard),
            sideboard_dict: dict_for(&sideboard),
            commander_dict: dict_for(&commander),
            mainboard,
            sideboard,
            commander,
            counts,
            hash,
        })
    }

    fn load_deck(&self, key: &str) -> Result<(DeckMeta, ParsedDeck)> {
        let meta: Option<DeckMeta> = if let Ok(id) = key.parse::<i64>() {
            self.conn
                .query_row(
                    "SELECT id, slug, name, author, format, archetype, event, date, source, source_sha256, raw_decklist FROM decks WHERE id = ?1",
                    [id],
                    map_deck_row,
                )
                .optional()?
        } else {
            self.conn
                .query_row(
                    "SELECT id, slug, name, author, format, archetype, event, date, source, source_sha256, raw_decklist FROM decks WHERE slug = ?1",
                    [key],
                    map_deck_row,
                )
                .optional()?
        };
        let meta = meta.ok_or_else(|| port_err("deck_not_found", format!("deck '{key}' not found")))?;
        let parsed = self.parsed_for_deck(meta.id)?;
        Ok((meta, parsed))
    }

    fn format_by_code(&self, code: &str) -> Result<Option<FormatData>> {
        let row: Option<(String, String, String, String)> = self
            .conn
            .query_row(
                "SELECT code, name, legal_sets_json, banned_json FROM formats WHERE lower(code)=lower(?1)",
                [code],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        match row {
            None => Ok(None),
            Some((code, name, legal_json, banned_json)) => {
                let legal_sets: Vec<String> = serde_json::from_str(&legal_json).unwrap_or_default();
                let banned: Vec<String> = serde_json::from_str(&banned_json).unwrap_or_default();
                Ok(Some(FormatData {
                    code,
                    name,
                    legal_sets,
                    banned,
                }))
            }
        }
    }

    fn legality_for(&self, format_code: &str, cards: &[&CardEntry]) -> Result<Value> {
        match self.format_by_code(format_code)? {
            Some(f) => {
                let mut violations = Vec::new();
                for card in cards {
                    if f.banned.iter().any(|b| b.eq_ignore_ascii_case(&card.name)) {
                        violations.push(json!({
                            "name": card.name,
                            "section": "",
                            "reason": "banned"
                        }));
                    }
                }
                Ok(json!({
                    "format": f.code,
                    "known": true,
                    "legal": violations.is_empty(),
                    "violations": violations,
                    "banned": f.banned
                }))
            }
            None => Ok(json!({
                "format": format_code,
                "known": false,
                "legal": null,
                "violations": [],
                "banned": []
            })),
        }
    }

    fn best_price_map(&self) -> Result<BTreeMap<String, BestPrices>> {
        let mut stmt = self
            .conn
            .prepare("SELECT card_name, usd, tix, eur FROM prices ORDER BY card_name, set_code, collector_number, vendor, id")?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<f64>>(1)?,
                    r.get::<_, Option<f64>>(2)?,
                    r.get::<_, Option<f64>>(3)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut best = BTreeMap::<String, BestPrices>::new();
        for (card_name, usd, tix, eur) in rows {
            let entry = best.entry(card_name.to_ascii_lowercase()).or_default();
            if let Some(usd) = usd {
                let replace = match entry.usd {
                    None => true,
                    Some(current) => usd < current,
                };
                if replace {
                    entry.usd = Some(usd);
                }
            }
            if let Some(tix) = tix {
                let replace = match entry.tix {
                    None => true,
                    Some(current) => tix < current,
                };
                if replace {
                    entry.tix = Some(tix);
                }
            }
            if let Some(eur) = eur {
                let replace = match entry.eur {
                    None => true,
                    Some(current) => eur < current,
                };
                if replace {
                    entry.eur = Some(eur);
                }
            }
        }
        Ok(best)
    }

    fn deck_price(&self, parsed: &ParsedDeck) -> Result<Value> {
        let best = self.best_price_map()?;
        let mut missing = BTreeSet::new();
        let mut section_cents = |entries: &[CardEntry]| -> i64 {
            let mut cents = 0i64;
            for entry in entries {
                match best.get(&entry.name.to_ascii_lowercase()).and_then(|b| b.usd) {
                    Some(usd) => {
                        cents += (usd * 100.0).round() as i64 * entry.quantity;
                    }
                    None => {
                        missing.insert(entry.name.clone());
                    }
                }
            }
            cents
        };
        let mainboard_cents = section_cents(&parsed.mainboard);
        let sideboard_cents = section_cents(&parsed.sideboard);
        let commander_cents = section_cents(&parsed.commander);
        let total_cents = mainboard_cents + sideboard_cents + commander_cents;
        Ok(json!({
            "mainboard_usd_cents": mainboard_cents,
            "sideboard_usd_cents": sideboard_cents,
            "commander_usd_cents": commander_cents,
            "total_usd_cents": total_cents,
            "total_usd": total_cents as f64 / 100.0,
            "missing_priced": missing.into_iter().collect::<Vec<_>>(),
            "source": "embedded fixture prices"
        }))
    }

    pub fn list_decks_filtered(
        &self,
        format: Option<&str>,
        archetype: Option<&str>,
    ) -> Result<Value> {
        let all = self.list_decks()?;
        let Some(obj) = all.as_object() else {
            return Ok(all);
        };
        let decks = obj.get("decks").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        let filtered: Vec<Value> = decks
            .into_iter()
            .filter(|d| {
                let format_ok = format
                    .map(|f| f.trim().is_empty() || d["format"].as_str().unwrap_or("").eq_ignore_ascii_case(f.trim()))
                    .unwrap_or(true);
                let archetype_ok = archetype
                    .map(|a| {
                        a.trim().is_empty()
                            || d["archetype"]
                                .as_str()
                                .unwrap_or("")
                                .eq_ignore_ascii_case(a.trim())
                    })
                    .unwrap_or(true);
                format_ok && archetype_ok
            })
            .collect();
        Ok(json!({
            "count": filtered.len(),
            "decks": filtered
        }))
    }

    pub fn list_decks(&self) -> Result<Value> {
        let mut stmt = self.conn.prepare(
            "SELECT id, slug, name, author, format, archetype, event, date, source, source_sha256, raw_decklist FROM decks ORDER BY id",
        )?;
        let metas = stmt
            .query_map([], map_deck_row)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut decks = Vec::new();
        for meta in &metas {
            let parsed = self.parsed_for_deck(meta.id)?;
            let price = self.deck_price(&parsed)?;
            decks.push(json!({
                "id": meta.id,
                "slug": meta.slug,
                "name": meta.name,
                "author": meta.author,
                "format": meta.format,
                "archetype": meta.archetype,
                "event": meta.event,
                "date": meta.date,
                "source": meta.source,
                "source_sha256": meta.source_sha256,
                "counts": parsed.counts,
                "total_usd_cents": price["total_usd_cents"],
                "total_usd": price["total_usd"]
            }));
        }
        Ok(json!({"count": decks.len(), "decks": decks}))
    }

    pub fn deck_detail(&self, key: &str) -> Result<Value> {
        let (meta, parsed) = self.load_deck(key)?;
        let all_cards: Vec<&CardEntry> = parsed
            .mainboard
            .iter()
            .chain(parsed.sideboard.iter())
            .chain(parsed.commander.iter())
            .collect();
        let legality = self.legality_for(&meta.format, &all_cards)?;
        let price = self.deck_price(&parsed)?;
        Ok(json!({
            "id": meta.id,
            "slug": meta.slug,
            "name": meta.name,
            "author": meta.author,
            "format": meta.format,
            "archetype": meta.archetype,
            "event": meta.event,
            "date": meta.date,
            "source": meta.source,
            "source_sha256": meta.source_sha256,
            "raw_decklist": meta.raw_decklist,
            "mainboard": &parsed.mainboard,
            "sideboard": &parsed.sideboard,
            "commander": &parsed.commander,
            "mainboard_dict": &parsed.mainboard_dict,
            "sideboard_dict": &parsed.sideboard_dict,
            "commander_dict": &parsed.commander_dict,
            "counts": &parsed.counts,
            "hash": &parsed.hash,
            "legality": legality,
            "price": price
        }))
    }

    fn resolve_card_name(&self, input: &str) -> Result<String> {
        let normalized = normalize_name(input);
        let found: Option<String> = self
            .conn
            .query_row(
                "SELECT card_name FROM prices WHERE lower(card_name)=lower(?1) ORDER BY card_name LIMIT 1",
                [&normalized],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(name) = found {
            return Ok(name);
        }
        let alias: Option<String> = self
            .conn
            .query_row(
                "SELECT canonical FROM aliases WHERE lower(misspelling)=lower(?1)",
                [&normalized],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(canonical) = alias {
            let found: Option<String> = self
                .conn
                .query_row(
                    "SELECT card_name FROM prices WHERE lower(card_name)=lower(?1) ORDER BY card_name LIMIT 1",
                    [&canonical],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(name) = found {
                return Ok(name);
            }
        }
        Err(port_err("card_not_found", format!("card '{input}' not found")))
    }

    fn load_printings(&self, canonical_name: &str) -> Result<Vec<PricePrinting>> {
        let mut stmt = self.conn.prepare(
            "SELECT set_code, collector_number, vendor, usd, tix, eur FROM prices WHERE lower(card_name)=lower(?1) ORDER BY usd ASC, set_code ASC, collector_number ASC, vendor ASC, id ASC",
        )?;
        let mut printings = stmt
            .query_map([canonical_name], |r| {
                Ok(PricePrinting {
                    set_code: r.get(0)?,
                    collector_number: r.get(1)?,
                    vendor: r.get(2)?,
                    usd: r.get(3)?,
                    tix: r.get(4)?,
                    eur: r.get(5)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        sort_printings(&mut printings);
        Ok(printings)
    }

    fn best_of_printings(printings: &[PricePrinting]) -> (Option<f64>, Option<f64>, Option<f64>, Option<Value>) {
        let mut best_usd: Option<f64> = None;
        let mut best_tix: Option<f64> = None;
        let mut best_eur: Option<f64> = None;
        let mut best_printing: Option<Value> = None;
        for p in printings {
            if let Some(usd) = p.usd {
                let replace = match best_usd {
                    None => true,
                    Some(current) => usd < current,
                };
                if replace {
                    best_usd = Some(usd);
                    best_printing = Some(p.to_json());
                }
            }
            if let Some(tix) = p.tix {
                let replace = match best_tix {
                    None => true,
                    Some(current) => tix < current,
                };
                if replace {
                    best_tix = Some(tix);
                }
            }
            if let Some(eur) = p.eur {
                let replace = match best_eur {
                    None => true,
                    Some(current) => eur < current,
                };
                if replace {
                    best_eur = Some(eur);
                }
            }
        }
        (best_usd, best_tix, best_eur, best_printing)
    }

    pub fn price_detail(&self, name: &str) -> Result<Value> {
        let canonical = self.resolve_card_name(name)?;
        let printings = self.load_printings(&canonical)?;
        let (best_usd, best_tix, best_eur, best_printing) = Self::best_of_printings(&printings);
        let min_usd = printings.iter().filter_map(|p| p.usd).fold(None, |acc: Option<f64>, v| {
            Some(match acc {
                None => v,
                Some(c) => c.min(v),
            })
        });
        let max_usd = printings.iter().filter_map(|p| p.usd).fold(None, |acc: Option<f64>, v| {
            Some(match acc {
                None => v,
                Some(c) => c.max(v),
            })
        });
        Ok(json!({
            "card_name": canonical,
            "printing_count": printings.len(),
            "printings": printings.iter().map(|p| p.to_json()).collect::<Vec<_>>(),
            "best_usd": best_usd,
            "best_tix": best_tix,
            "best_eur": best_eur,
            "best_printing": best_printing,
            "min_usd": min_usd,
            "max_usd": max_usd,
            "source": "embedded fixture prices"
        }))
    }

    pub fn prices_summary(&self, q: Option<&str>) -> Result<Value> {
        let mut stmt = self.conn.prepare(
            "SELECT card_name, set_code, collector_number, vendor, usd, tix, eur FROM prices ORDER BY card_name COLLATE NOCASE, set_code, collector_number, vendor, id",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    PricePrinting {
                        set_code: r.get(1)?,
                        collector_number: r.get(2)?,
                        vendor: r.get(3)?,
                        usd: r.get(4)?,
                        tix: r.get(5)?,
                        eur: r.get(6)?,
                    },
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut grouped: BTreeMap<String, Vec<PricePrinting>> = BTreeMap::new();
        for (name, printing) in rows {
            grouped.entry(name).or_default().push(printing);
        }
        let needle = q.map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty());
        let mut cards = Vec::new();
        let mut printing_count = 0usize;
        for (name, mut printings) in grouped {
            if let Some(ref needle) = needle {
                if !name.to_ascii_lowercase().contains(needle) {
                    continue;
                }
            }
            sort_printings(&mut printings);
            printing_count += printings.len();
            let (best_usd, best_tix, best_eur, best_printing) = Self::best_of_printings(&printings);
            cards.push(json!({
                "card_name": name,
                "printing_count": printings.len(),
                "printings": printings.iter().map(|p| p.to_json()).collect::<Vec<_>>(),
                "best_usd": best_usd,
                "best_tix": best_tix,
                "best_eur": best_eur,
                "best_printing": best_printing
            }));
        }
        Ok(json!({
            "count": cards.len(),
            "printing_count": printing_count,
            "cards": cards,
            "source": "embedded fixture prices"
        }))
    }

    fn format_summary_value(&self, f: &FormatData) -> Result<Value> {
        let total: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM decks WHERE lower(format)=lower(?1)",
            [&f.code],
            |r| r.get(0),
        )?;
        let mut stmt = self.conn.prepare(
            "SELECT COALESCE(NULLIF(archetype, ''), 'Unknown') AS arch, COUNT(*) AS n FROM decks WHERE lower(format)=lower(?1) GROUP BY arch ORDER BY n DESC, arch ASC",
        )?;
        let rows = stmt
            .query_map([&f.code], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let archetypes: Vec<Value> = rows
            .iter()
            .map(|(arch, n)| {
                let share = if total > 0 {
                    *n as f64 / total as f64
                } else {
                    0.0
                };
                json!({"name": arch, "decks": n, "share": share})
            })
            .collect();
        Ok(json!({
            "code": f.code,
            "name": f.name,
            "legal_sets": f.legal_sets,
            "banned": f.banned,
            "banned_count": f.banned.len(),
            "deck_count": total,
            "archetypes": archetypes
        }))
    }

    pub fn formats_summary(&self) -> Result<Value> {
        let mut stmt = self
            .conn
            .prepare("SELECT code, name, legal_sets_json, banned_json FROM formats ORDER BY rowid")?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut formats = Vec::new();
        for (code, name, legal_json, banned_json) in rows {
            let f = FormatData {
                code,
                name,
                legal_sets: serde_json::from_str(&legal_json).unwrap_or_default(),
                banned: serde_json::from_str(&banned_json).unwrap_or_default(),
            };
            formats.push(self.format_summary_value(&f)?);
        }
        Ok(json!({"count": formats.len(), "formats": formats}))
    }

    pub fn format_detail(&self, code: &str) -> Result<Value> {
        let f = self
            .format_by_code(code)?
            .ok_or_else(|| port_err("format_not_found", format!("format '{code}' not found")))?;
        let mut doc = self.format_summary_value(&f)?;
        let mut stmt = self.conn.prepare(
            "SELECT id, slug, name, author, archetype, date FROM decks WHERE lower(format)=lower(?1) ORDER BY id",
        )?;
        let rows = stmt
            .query_map([&f.code], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut decks = Vec::new();
        let mut legal_decks = 0i64;
        let mut illegal_decks = 0i64;
        for (id, slug, name, author, archetype, date) in rows {
            let parsed = self.parsed_for_deck(id)?;
            let cards: Vec<&CardEntry> = parsed
                .mainboard
                .iter()
                .chain(parsed.sideboard.iter())
                .chain(parsed.commander.iter())
                .collect();
            let legality = self.legality_for(&f.code, &cards)?;
            let legal = legality["legal"].as_bool().unwrap_or(false);
            if legal {
                legal_decks += 1;
            } else {
                illegal_decks += 1;
            }
            decks.push(json!({
                "id": id,
                "slug": slug,
                "name": name,
                "author": author,
                "archetype": archetype,
                "date": date,
                "legal": legal,
                "violations": legality["violations"]
            }));
        }
        if let Some(map) = doc.as_object_mut() {
            map.insert("decks".to_string(), json!(decks));
            map.insert("legal_decks".to_string(), json!(legal_decks));
            map.insert("illegal_decks".to_string(), json!(illegal_decks));
        }
        Ok(doc)
    }

    fn cleanup_maps(&self) -> Result<(BTreeMap<String, String>, BTreeMap<String, String>)> {
        let mut aliases = BTreeMap::new();
        {
            let mut stmt = self
                .conn
                .prepare("SELECT misspelling, canonical FROM aliases ORDER BY misspelling")?;
            let rows = stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (old, new) = row?;
                aliases.insert(old.to_ascii_lowercase(), new);
            }
        }
        let mut canonical = BTreeMap::new();
        {
            let mut stmt = self
                .conn
                .prepare("SELECT DISTINCT card_name FROM prices ORDER BY card_name")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            for row in rows {
                let name = row?;
                canonical.insert(name.to_ascii_lowercase(), name);
            }
        }
        Ok((aliases, canonical))
    }

    /// `clean_database()` cleanup: apply card-name rules across deck cards,
    /// merge duplicates that collapse to the same canonical card, and (when
    /// applying) rewrite each changed deck's canonical `raw_decklist`.
    pub fn clean_database(&mut self, apply: bool) -> Result<Value> {
        let (aliases, canonical) = self.cleanup_maps()?;
        #[derive(Clone)]
        struct Row {
            deck_id: i64,
            section: String,
            quantity: i64,
            raw_name: String,
            clean_name: String,
            set_code: Option<String>,
            collector_number: Option<String>,
            foil: bool,
            rules: Vec<String>,
        }
        let rows = {
            let mut stmt = self.conn.prepare(
                "SELECT deck_id, section, quantity, name, set_code, collector_number, foil FROM deck_cards ORDER BY deck_id, CASE section WHEN 'mainboard' THEN 0 WHEN 'sideboard' THEN 1 ELSE 2 END, id",
            )?;
            let mapped = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, Option<String>>(5)?,
                        r.get::<_, i64>(6)? != 0,
                    ))
                })?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            mapped
                .into_iter()
                .map(
                    |(
                        deck_id,
                        section,
                        quantity,
                        raw_name,
                        set_code,
                        collector_number,
                        foil,
                    )| {
                        let (clean_name, rules) =
                            clean_card_name(&raw_name, &aliases, &canonical);
                        Row {
                            deck_id,
                            section,
                            quantity,
                            raw_name,
                            clean_name,
                            set_code,
                            collector_number,
                            foil,
                            rules,
                        }
                    },
                )
                .collect::<Vec<_>>()
        };
        let checked = rows.len();
        let renamed = rows
            .iter()
            .filter(|r| r.clean_name != r.raw_name)
            .count();
        let mut renames: Vec<Value> = Vec::new();
        let mut seen_pairs = BTreeSet::new();
        for r in &rows {
            if r.clean_name != r.raw_name {
                let key = (r.raw_name.clone(), r.clean_name.clone());
                if seen_pairs.insert(key) {
                    renames.push(json!({
                        "old": r.raw_name,
                        "new": r.clean_name,
                        "rules": r.rules
                    }));
                }
            }
        }
        #[derive(Clone)]
        struct Group {
            deck_id: i64,
            section: String,
            clean_name: String,
            quantity: i64,
            set_code: Option<String>,
            collector_number: Option<String>,
            foil: bool,
        }
        let mut groups: Vec<Group> = Vec::new();
        for r in &rows {
            if let Some(g) = groups.iter_mut().find(|g| {
                g.deck_id == r.deck_id
                    && g.section == r.section
                    && g.clean_name == r.clean_name
                    && g.set_code == r.set_code
                    && g.collector_number == r.collector_number
                    && g.foil == r.foil
            }) {
                g.quantity += r.quantity;
            } else {
                groups.push(Group {
                    deck_id: r.deck_id,
                    section: r.section.clone(),
                    clean_name: r.clean_name.clone(),
                    quantity: r.quantity,
                    set_code: r.set_code.clone(),
                    collector_number: r.collector_number.clone(),
                    foil: r.foil,
                });
            }
        }
        let merged = checked.saturating_sub(groups.len());
        let changed = renamed > 0 || merged > 0;
        let applied = apply && changed;
        if applied {
            let touched_decks: BTreeSet<i64> = rows.iter().map(|r| r.deck_id).collect();
            self.conn.execute("DELETE FROM deck_cards", [])?;
            for g in &groups {
                self.conn.execute(
                    "INSERT INTO deck_cards(deck_id, section, quantity, name, set_code, collector_number, foil) VALUES (?1,?2,?3,?4,?5,?6,?7)",
                    params![
                        g.deck_id,
                        g.section,
                        g.quantity,
                        g.clean_name,
                        g.set_code,
                        g.collector_number,
                        if g.foil { 1 } else { 0 }
                    ],
                )?;
            }
            for deck_id in touched_decks {
                let parsed = self.parsed_for_deck(deck_id)?;
                let raw = render_canonical_decklist(&parsed);
                self.conn.execute(
                    "UPDATE decks SET raw_decklist = ?1 WHERE id = ?2",
                    params![raw, deck_id],
                )?;
            }
        }
        Ok(json!({
            "checked": checked,
            "renamed": renamed,
            "merged": merged,
            "changed": changed,
            "applied": applied,
            "dry_run": !apply,
            "renames": renames
        }))
    }

    // ------------------------------------------------------------- UI pages

    pub fn render_page(
        &self,
        path: &str,
        query: &HashMap<String, String>,
    ) -> Result<Option<String>> {
        let trimmed_raw = path.trim_end_matches('/');
        let trimmed = if trimmed_raw.is_empty() { "/" } else { trimmed_raw };
        if trimmed == "/" {
            return Ok(Some(self.ui_home()?));
        }
        if trimmed == "/decks" {
            let format = query.get("format").map(String::as_str);
            return Ok(Some(self.ui_decks(format)?));
        }
        if let Some(key) = trimmed.strip_prefix("/decks/") {
            let key = percent_decode(key);
            return match self.deck_detail(&key) {
                Ok(detail) => Ok(Some(ui_deck_page(&detail)?)),
                Err(e) if e.to_string().starts_with("deck_not_found") => Ok(None),
                Err(e) => Err(e),
            };
        }
        if trimmed == "/prices" {
            let q = query.get("q").map(String::as_str);
            return Ok(Some(self.ui_prices(q)?));
        }
        if let Some(key) = trimmed.strip_prefix("/prices/") {
            let key = percent_decode(key);
            return match self.price_detail(&key) {
                Ok(detail) => Ok(Some(ui_price_page(&detail)?)),
                Err(e) if e.to_string().starts_with("card_not_found") => Ok(None),
                Err(e) => Err(e),
            };
        }
        if trimmed == "/formats" {
            return Ok(Some(self.ui_formats()?));
        }
        if let Some(code) = trimmed.strip_prefix("/formats/") {
            let code = percent_decode(code);
            return match self.format_detail(&code) {
                Ok(detail) => Ok(Some(ui_format_page(&detail)?)),
                Err(e) if e.to_string().starts_with("format_not_found") => Ok(None),
                Err(e) => Err(e),
            };
        }
        if trimmed == "/sources" {
            return Ok(Some(self.ui_sources()?));
        }
        if trimmed == "/import" {
            return Ok(Some(self.ui_import()?));
        }
        if trimmed == "/provenance" {
            return Ok(Some(self.ui_provenance()?));
        }
        Ok(None)
    }

    fn ui_home(&self) -> Result<String> {
        let status = self.status_summary()?;
        let sources = self.sources_summary()?;
        let format_options = self.format_options("")?;
        let mut popular = String::new();
        let decks = self.list_decks_filtered(None, None)?;
        if let Some(arr) = decks["decks"].as_array() {
            for d in arr.iter().take(4) {
                popular.push_str(&deck_card(d, "h3"));
            }
        }
        let body = format!(
            "<div class=\"page-head\"><div><h1>GoldfishScrape Homepage</h1><p class=\"lead\">Local clean-room deck, price and format pages computed from the embedded permitted fixture corpus. No live-site scraping; source modes are explicit.</p></div></div>\
<div class=\"home-grid\">\
<div class=\"card\"><h2>Corpus status</h2><dl class=\"stat-grid\">\
<div class=\"stat\"><dt>Decks</dt><dd>{}</dd></div>\
<div class=\"stat\"><dt>Deck cards</dt><dd>{}</dd></div>\
<div class=\"stat\"><dt>Price printings</dt><dd>{}</dd></div>\
<div class=\"stat\"><dt>Formats</dt><dd>{}</dd></div>\
<div class=\"stat\"><dt>Sources</dt><dd>{}<span class=\"stat-note\">{} disabled</span></dd></div>\
<div class=\"stat\"><dt>Provenance entries</dt><dd>{}</dd></div>\
</dl></div>\
<div class=\"card\"><h2>Browse decks</h2><p class=\"muted\">Filter the embedded fixture corpus by format.</p><form class=\"inline-form\" method=\"get\" action=\"/decks\"><div class=\"field\"><label for=\"home-format\">Format</label><select id=\"home-format\" name=\"format\"><option value=\"\">All formats</option>{}</select></div><button type=\"submit\">Show decks</button></form><p><a href=\"/decks\">See all decks</a></p></div>\
</div>\
<div class=\"section-head\"><h2>Popular decks</h2><a href=\"/decks\">See all decks</a></div>\
<div class=\"deck-grid\">{}</div>\
<div class=\"section-head\"><h2>Tools &amp; features</h2></div>\
<div class=\"feature-grid\">\
<a class=\"feature-card\" href=\"/decks\"><strong>Deck pages</strong><span>Counts, legality, prices and card lists</span></a>\
<a class=\"feature-card\" href=\"/prices\"><strong>Price pages</strong><span>Fixture printings and best USD prices</span></a>\
<a class=\"feature-card\" href=\"/formats\"><strong>Format pages</strong><span>Meta shares, archetypes and banned lists</span></a>\
<a class=\"feature-card\" href=\"/sources\"><strong>Source modes</strong><span>Explicit sources; live scraping disabled</span></a>\
<a class=\"feature-card\" href=\"/import\"><strong>Import and parse decklists</strong><span>Parse, import, clean and dedupe</span></a>\
<a class=\"feature-card\" href=\"/provenance\"><strong>Provenance</strong><span>SHA-256 records for seeds and imports</span></a>\
</div>",
            status["decks"],
            status["deck_cards"],
            status["prices"],
            status["formats"],
            sources["enabled_count"],
            sources["disabled_count"],
            self.provenance()?["count"],
            format_options,
            popular
        );
        Ok(page("GoldfishScrape Homepage", "home", &body))
    }

    fn format_options(&self, selected: &str) -> Result<String> {
        let formats = self.formats_summary()?;
        let mut options = String::new();
        if let Some(arr) = formats["formats"].as_array() {
            for f in arr {
                let code = f["code"].as_str().unwrap_or("");
                let name = f["name"].as_str().unwrap_or(code);
                let sel = if code.eq_ignore_ascii_case(selected) { " selected" } else { "" };
                options.push_str(&format!(
                    "<option value=\"{}\"{}>{}</option>",
                    esc(code),
                    sel,
                    esc(name)
                ));
            }
        }
        Ok(options)
    }

    fn ui_decks(&self, format: Option<&str>) -> Result<String> {
        let filter = format.unwrap_or("");
        let doc = self.list_decks_filtered(if filter.is_empty() { None } else { Some(filter) }, None)?;
        let mut rows = String::new();
        if let Some(arr) = doc["decks"].as_array() {
            for d in arr {
                rows.push_str(&deck_card(d, "h2"));
            }
        }
        let count = doc["count"].as_i64().unwrap_or(0);
        let format_options = self.format_options(filter)?;
        let body = format!(
            "<div class=\"page-head\"><div><h1>Decks</h1><p class=\"lead\">Legal and priced deck pages computed from the embedded fixture corpus.</p></div></div>\
<form class=\"inline-form\" method=\"get\" action=\"/decks\"><div class=\"field\"><label for=\"deck-format\">Format</label><select id=\"deck-format\" name=\"format\"><option value=\"\">All formats</option>{}</select></div><button type=\"submit\">Filter</button></form>\
<p class=\"muted\">{}</p><div class=\"deck-grid\">{}</div>",
            format_options,
            count_label(count, "deck"),
            rows
        );
        Ok(page("Decks", "decks", &body))
    }

    fn ui_prices(&self, q: Option<&str>) -> Result<String> {
        let doc = self.prices_summary(q)?;
        let mut rows = String::new();
        if let Some(arr) = doc["cards"].as_array() {
            for c in arr {
                let name = c["card_name"].as_str().unwrap_or("");
                let best = c["best_usd"]
                    .as_f64()
                    .map(|v| format!("<strong>${:.2}</strong>", v))
                    .unwrap_or_else(|| "n/a".to_string());
                rows.push_str(&format!(
                    "<tr><td><a href=\"/prices/{}\">{}</a></td><td>{}</td><td>{}</td></tr>",
                    pct_encode(name),
                    esc(name),
                    c["printing_count"],
                    best
                ));
            }
        }
        let count = doc["count"].as_i64().unwrap_or(0);
        let printings = doc["printing_count"].as_i64().unwrap_or(0);
        let table = if rows.is_empty() {
            "<p class=\"muted\">No cards match this filter.</p>".to_string()
        } else {
            format!(
                "<div class=\"table-wrap\"><table class=\"data-table\"><thead><tr><th scope=\"col\">Card</th><th scope=\"col\">Printings</th><th scope=\"col\">Best USD</th></tr></thead><tbody>{rows}</tbody></table></div>"
            )
        };
        let body = format!(
            "<div class=\"page-head\"><div><h1>Prices</h1><p class=\"lead\">Fixture printings and best USD prices; no live price API is contacted.</p></div></div>\
<form class=\"inline-form\" method=\"get\" action=\"/prices\"><div class=\"field\"><label for=\"price-q\">Card filter</label><input id=\"price-q\" name=\"q\" value=\"{}\" type=\"search\"></div><button type=\"submit\">Search</button></form>\
<p class=\"muted\">{} and {}.</p>{}",
            esc(q.unwrap_or("")),
            count_label(count, "card"),
            count_label(printings, "printing"),
            table
        );
        Ok(page("Prices", "prices", &body))
    }

    fn ui_formats(&self) -> Result<String> {
        let doc = self.formats_summary()?;
        let mut cards = String::new();
        if let Some(arr) = doc["formats"].as_array() {
            for f in arr {
                let code = f["code"].as_str().unwrap_or("");
                let deck_count = f["deck_count"].as_i64().unwrap_or(0);
                let mut meta = String::new();
                if let Some(archs) = f["archetypes"].as_array() {
                    for a in archs {
                        let share = a["share"].as_f64().unwrap_or(0.0) * 100.0;
                        meta.push_str(&format!(
                            "<li>{} — {} <span class=\"share-bar\" aria-hidden=\"true\"><span style=\"width:{:.1}%\"></span></span>{:.1}%</li>",
                            esc(a["name"].as_str().unwrap_or("")),
                            count_label(a["decks"].as_i64().unwrap_or(0), "deck"),
                            share,
                            share
                        ));
                    }
                }
                let meta_html = if meta.is_empty() {
                    "<p class=\"muted\">No decks in the embedded fixture corpus yet.</p>".to_string()
                } else {
                    format!("<ul class=\"meta-list\">{meta}</ul>")
                };
                cards.push_str(&format!(
                    "<article class=\"card\"><h2><a href=\"/formats/{}\">{}</a> <span class=\"chip\">{}</span></h2><p>{} · Banned: {}</p>{}</article>",
                    esc(code),
                    esc(f["name"].as_str().unwrap_or("")),
                    esc(code),
                    count_label(deck_count, "deck"),
                    esc(&join_strings(&f["banned"])),
                    meta_html
                ));
            }
        }
        let body = format!(
            "<div class=\"page-head\"><div><h1>Formats</h1><p class=\"lead\">Meta shares and legality are computed from the embedded fixture decks and banned lists.</p></div></div>{}",
            cards
        );
        Ok(page("Formats", "formats", &body))
    }

    fn ui_sources(&self) -> Result<String> {
        let doc = self.sources_summary()?;
        let mut rows = String::new();
        if let Some(arr) = doc["sources"].as_array() {
            for s in arr {
                let enabled = s["enabled"].as_bool().unwrap_or(false);
                rows.push_str(&format!(
                    "<tr><td>{}</td><td><span class=\"badge {}\">{}</span></td><td>{}</td></tr>",
                    esc(s["name"].as_str().unwrap_or("")),
                    if enabled { "enabled" } else { "disabled" },
                    if enabled { "enabled" } else { "disabled" },
                    esc(s["reason"].as_str().unwrap_or(""))
                ));
            }
        }
        let enabled = doc["enabled_count"].as_i64().unwrap_or(0);
        let disabled = doc["disabled_count"].as_i64().unwrap_or(0);
        let body = format!(
            "<div class=\"page-head\"><div><h1>Source modes</h1><p class=\"lead\">Explicit source modes for local imports; disabled live-scraping sources are refused by name.</p></div></div>\
<div class=\"notice\"><strong>No default network scraping.</strong> {}</div>\
<p class=\"muted\">{} and {}.</p>\
<div class=\"table-wrap\"><table class=\"data-table\"><thead><tr><th scope=\"col\">Source</th><th scope=\"col\">State</th><th scope=\"col\">Reason</th></tr></thead><tbody>{}</tbody></table></div>",
            esc(doc["policy"].as_str().unwrap_or("")),
            count_label(enabled, "enabled source"),
            count_label(disabled, "disabled source"),
            rows
        );
        Ok(page("Sources", "sources", &body))
    }

    fn ui_import(&self) -> Result<String> {
        let sources = self.sources_summary()?;
        let mut options = String::new();
        if let Some(arr) = sources["sources"].as_array() {
            for s in arr {
                let name = s["name"].as_str().unwrap_or("");
                let enabled = s["enabled"].as_bool().unwrap_or(false);
                options.push_str(&format!(
                    "<option value=\"{}\"{}>{}{}</option>",
                    esc(name),
                    if enabled { "" } else { " disabled" },
                    esc(name),
                    if enabled { "" } else { " (disabled)" }
                ));
            }
        }
        let body = r#"<div class="page-head"><div><h1>Import, parse and clean</h1><p class="lead">Explicit source mode required. Disabled live-scraping sources (mtggoldfish, aetherhub, mtgazone) are refused by name; no network call is ever made.</p></div></div>
<section class="card"><h2>Parse decklist</h2><form id="parseForm"><div class="field"><label for="parseText">Decklist text</label><textarea id="parseText" name="decklist" placeholder="4 Lightning Bolt (M10) 146"></textarea></div><button type="submit">Parse decklist</button></form><pre id="parseOut" role="status" aria-live="polite"></pre></section>
<section class="card"><h2>Import decklist</h2><form id="importForm"><div class="field-row"><div class="field"><label for="importSource">Source</label><select id="importSource">__OPTIONS__</select></div><div class="field"><label for="importName">Name</label><input id="importName" value="Imported Deck"></div><div class="field"><label for="importAuthor">Author</label><input id="importAuthor" value="unknown"></div><div class="field"><label for="importFormat">Format</label><input id="importFormat" value="standard"></div><div class="field"><label for="importArchetype">Archetype</label><input id="importArchetype" value="Unknown"></div></div><div class="field"><label for="importText">Decklist text</label><textarea id="importText" name="decklist"></textarea></div><button type="submit">Import decklist</button></form><pre id="importOut" role="status" aria-live="polite"></pre></section>
<section class="card"><h2>Import dataset JSON</h2><form id="datasetForm"><div class="field"><label for="datasetSource">Source</label><select id="datasetSource">__OPTIONS__</select></div><div class="field"><label for="datasetText">Dataset JSON</label><textarea id="datasetText" name="dataset" placeholder='{"prices":[]}'></textarea></div><button type="submit">Import dataset</button></form><pre id="datasetOut" role="status" aria-live="polite"></pre></section>
<section class="card"><h2>Clean database</h2><p class="muted">Applies clean_database() card-name cleanup rules and merges duplicates.</p><button type="button" id="cleanDry" class="secondary">Dry run</button> <button type="button" id="cleanApply">Apply</button><pre id="cleanOut" role="status" aria-live="polite"></pre></section>
<script>
const out=id=>document.getElementById(id);
const call=async(method,url,body,contentType)=>{const r=await fetch(url,{method,headers:body?{'Content-Type':contentType||'application/json'}:{},body:body?body:undefined});return await r.text();};
out('parseForm').onsubmit=async e=>{e.preventDefault();out('parseOut').textContent=await call('POST','/api/parse-decklist',out('parseText').value,'text/plain');};
out('importForm').onsubmit=async e=>{e.preventDefault();out('importOut').textContent=await call('POST','/api/import/decklist?source='+encodeURIComponent(out('importSource').value),JSON.stringify({decklist:out('importText').value,name:out('importName').value,author:out('importAuthor').value,format:out('importFormat').value,archetype:out('importArchetype').value}));};
out('datasetForm').onsubmit=async e=>{e.preventDefault();out('datasetOut').textContent=await call('POST','/api/import?source='+encodeURIComponent(out('datasetSource').value),out('datasetText').value);};
out('cleanDry').onclick=async()=>{out('cleanOut').textContent=await call('POST','/api/clean-database',JSON.stringify({apply:false}));};
out('cleanApply').onclick=async()=>{out('cleanOut').textContent=await call('POST','/api/clean-database',JSON.stringify({apply:true}));};
</script>"#
            .replace("__OPTIONS__", &options);
        Ok(page("Import", "import", &body))
    }

    fn ui_provenance(&self) -> Result<String> {
        let doc = self.provenance()?;
        let mut rows = String::new();
        if let Some(arr) = doc["entries"].as_array() {
            for e in arr {
                rows.push_str(&format!(
                    "<tr><td>{}</td><td><code class=\"hash\">{}</code></td><td>{}</td></tr>",
                    esc(e["source"].as_str().unwrap_or("")),
                    esc(e["sha256"].as_str().unwrap_or("")),
                    e["bytes"]
                ));
            }
        }
        let body = format!(
            "<div class=\"page-head\"><div><h1>Provenance</h1><p class=\"lead\">SHA-256 records for every embedded fixture seed and import.</p></div></div>\
<p class=\"muted\">Record file: <code class=\"path\">{}</code></p>\
<div class=\"table-wrap\"><table class=\"data-table hash-table\"><thead><tr><th scope=\"col\">Source</th><th scope=\"col\">SHA-256</th><th scope=\"col\">Bytes</th></tr></thead><tbody>{}</tbody></table></div>",
            esc(doc["path"].as_str().unwrap_or("")),
            rows
        );
        Ok(page("Provenance", "provenance", &body))
    }
}

fn count_label(n: i64, noun: &str) -> String {
    if n == 1 {
        format!("1 {noun}")
    } else {
        format!("{n} {noun}s")
    }
}

fn deck_card(d: &Value, heading_tag: &str) -> String {
    let slug = esc(d["slug"].as_str().unwrap_or(""));
    let name = esc(d["name"].as_str().unwrap_or(""));
    let format = esc(d["format"].as_str().unwrap_or(""));
    let archetype = esc(d["archetype"].as_str().unwrap_or(""));
    let author = esc(d["author"].as_str().unwrap_or(""));
    let date = esc(d["date"].as_str().unwrap_or(""));
    let cards = d["counts"]["total"].as_i64().unwrap_or(0);
    let price = d["total_usd_cents"].as_i64().unwrap_or(0) as f64 / 100.0;
    format!(
        "<article class=\"deck-card\"><{heading_tag}><a href=\"/decks/{slug}\">{name}</a></{heading_tag}><p class=\"meta\">{format} · {archetype}</p><p class=\"meta\">{author} · {date}</p><dl class=\"deck-stats\"><div><dt>Cards</dt><dd class=\"plain\">{}</dd></div><div><dt>Tabletop</dt><dd>${:.2}</dd></div></dl></article>",
        count_label(cards, "card"),
        price
    )
}

fn render_canonical_decklist(parsed: &ParsedDeck) -> String {
    let mut out = String::new();
    let sections = [
        ("Deck", &parsed.mainboard),
        ("Sideboard", &parsed.sideboard),
        ("Commander", &parsed.commander),
    ];
    for (header, entries) in sections {
        if entries.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(header);
        out.push('\n');
        for e in entries {
            out.push_str(&format!("{} {}", e.quantity, e.name));
            if let Some(set) = &e.set_code {
                out.push_str(&format!(" ({set})"));
                if let Some(collector) = &e.collector_number {
                    out.push_str(&format!(" {collector}"));
                }
            }
            if e.foil {
                out.push_str(" *F*");
            }
            out.push('\n');
        }
    }
    out
}

fn esc(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn pct_encode(input: &str) -> String {
    let mut out = String::new();
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = &input[i + 1..i + 3];
            if let Ok(v) = u8::from_str_radix(hex, 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn join_strings(value: &Value) -> String {
    value
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
}

fn page(title: &str, active: &str, body: &str) -> String {
    let mut nav = String::new();
    for (key, href, label) in [
        ("decks", "/decks", "Decks"),
        ("prices", "/prices", "Prices"),
        ("formats", "/formats", "Formats"),
        ("sources", "/sources", "Sources"),
        ("import", "/import", "Import"),
        ("provenance", "/provenance", "Provenance"),
    ] {
        nav.push_str(&format!(
            "<a href=\"{}\"{}>{}</a>",
            href,
            if key == active { " aria-current=\"page\"" } else { "" },
            label
        ));
    }
    if active == "home" {
        // Home is represented by the brand link; keep the nav landmarks stable.
    }
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>{title} — GoldfishScrape P15</title><link rel=\"stylesheet\" href=\"/static/app.css\"></head><body><a class=\"skip-link\" href=\"#content\">Skip to content</a><header class=\"site-header\"><div class=\"header-inner\"><a class=\"brand\" href=\"/\"{home_current}><span class=\"brand-mark\" aria-hidden=\"true\">GS</span><span>GoldfishScrape<span class=\"brand-tag\">Decks · Prices · Formats</span></span></a><nav class=\"site-nav\" aria-label=\"Main\">{nav}</nav><form class=\"nav-search\" method=\"get\" action=\"/prices\" role=\"search\"><label class=\"sr-only\" for=\"nav-q\">Search card prices</label><input id=\"nav-q\" name=\"q\" type=\"search\" placeholder=\"Search cards or prices...\"><button type=\"submit\">Search</button></form></div></header><main id=\"content\">{body}</main><footer class=\"site-footer\"><div class=\"inner\">Local clean-room GoldfishScrape port · fixture corpus and explicit imports only · no live scraping or network client.</div></footer></body></html>",
        title = esc(title),
        home_current = if active == "home" { " aria-current=\"page\"" } else { "" },
        nav = nav,
        body = body
    )
}

fn ui_deck_page(detail: &Value) -> Result<String> {
    let mut cards = String::new();
    for (label, key) in [
        ("Mainboard", "mainboard"),
        ("Sideboard", "sideboard"),
        ("Commander", "commander"),
    ] {
        let arr = detail[key].as_array().cloned().unwrap_or_default();
        if arr.is_empty() {
            continue;
        }
        cards.push_str(&format!("<h2>{label}</h2><div class=\"table-wrap\"><table class=\"data-table\"><thead><tr><th scope=\"col\">Qty</th><th scope=\"col\">Card</th><th scope=\"col\">Set</th><th scope=\"col\">Collector</th><th scope=\"col\">Foil</th></tr></thead><tbody>"));
        for c in arr {
            cards.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                c["quantity"],
                esc(c["name"].as_str().unwrap_or("")),
                esc(c["set_code"].as_str().unwrap_or("")),
                esc(c["collector_number"].as_str().unwrap_or("")),
                if c["foil"].as_bool().unwrap_or(false) { "yes" } else { "no" }
            ));
        }
        cards.push_str("</tbody></table></div>");
    }
    let legal = detail["legality"]["legal"].as_bool().unwrap_or(false);
    let mut violations = String::new();
    if let Some(arr) = detail["legality"]["violations"].as_array() {
        for v in arr {
            violations.push_str(&format!(
                "<li>{} ({})</li>",
                esc(v["name"].as_str().unwrap_or("")),
                esc(v["reason"].as_str().unwrap_or(""))
            ));
        }
    }
    let body = format!(
        "<p><a href=\"/decks\">← Back to decks</a></p><div class=\"card\"><h1>{}</h1><p>Author: {} · Format: <a href=\"/formats/{}\">{}</a> · Archetype: {} · Date: {} · Event: {}</p><p>Cards: {}/{} · Deck hash: <code class=\"hash\">{}</code></p><p>Legality: <span class=\"badge {}\">{}</span></p>{}<p>Fixture price total: <strong>${:.2}</strong> ({} missing priced)</p><p class=\"muted\">Source: {} · Source sha256: <code class=\"hash\">{}</code></p></div>{}",
        esc(detail["name"].as_str().unwrap_or("")),
        esc(detail["author"].as_str().unwrap_or("")),
        esc(detail["format"].as_str().unwrap_or("")),
        esc(detail["legality"]["format"].as_str().unwrap_or("")),
        esc(detail["archetype"].as_str().unwrap_or("")),
        esc(detail["date"].as_str().unwrap_or("")),
        esc(detail["event"].as_str().unwrap_or("")),
        detail["counts"]["mainboard"],
        detail["counts"]["total"],
        esc(detail["hash"].as_str().unwrap_or("")),
        if legal { "legal" } else { "illegal" },
        if legal { "legal" } else { "illegal" },
        if violations.is_empty() {
            String::new()
        } else {
            format!("<ul>{violations}</ul>")
        },
        detail["price"]["total_usd_cents"].as_i64().unwrap_or(0) as f64 / 100.0,
        detail["price"]["missing_priced"].as_array().map(|a| a.len()).unwrap_or(0),
        esc(detail["source"].as_str().unwrap_or("")),
        esc(detail["source_sha256"].as_str().unwrap_or("")),
        cards
    );
    Ok(page(detail["name"].as_str().unwrap_or("Deck"), "decks", &body))
}

fn ui_price_page(detail: &Value) -> Result<String> {
    let mut rows = String::new();
    if let Some(arr) = detail["printings"].as_array() {
        for p in arr {
            rows.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                esc(p["set_code"].as_str().unwrap_or("")),
                esc(p["collector_number"].as_str().unwrap_or("")),
                esc(p["vendor"].as_str().unwrap_or("")),
                p["usd"].as_f64().map(|v| format!("${:.2}", v)).unwrap_or_else(|| "n/a".into()),
                p["tix"].as_f64().map(|v| format!("{:.2}", v)).unwrap_or_else(|| "n/a".into()),
                p["eur"].as_f64().map(|v| format!("€{:.2}", v)).unwrap_or_else(|| "n/a".into())
            ));
        }
    }
    let best = detail["best_usd"]
        .as_f64()
        .map(|v| format!("${:.2}", v))
        .unwrap_or_else(|| "n/a".to_string());
    let body = format!(
        "<p><a href=\"/prices\">← Back to prices</a></p><div class=\"page-head\"><div><h1>{}</h1><p class=\"lead\">Best USD: <strong>{}</strong> · {}</p></div></div><div class=\"table-wrap\"><table class=\"data-table\"><thead><tr><th scope=\"col\">Set</th><th scope=\"col\">Collector</th><th scope=\"col\">Vendor</th><th scope=\"col\">USD</th><th scope=\"col\">Tix</th><th scope=\"col\">EUR</th></tr></thead><tbody>{}</tbody></table></div><p class=\"muted\">Prices are fixture data; no live price API is contacted.</p>",
        esc(detail["card_name"].as_str().unwrap_or("")),
        best,
        count_label(detail["printing_count"].as_i64().unwrap_or(0), "printing"),
        rows
    );
    Ok(page(detail["card_name"].as_str().unwrap_or("Price"), "prices", &body))
}

fn ui_format_page(detail: &Value) -> Result<String> {
    let mut arch_rows = String::new();
    if let Some(arr) = detail["archetypes"].as_array() {
        for a in arr {
            arch_rows.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{:.1}%</td></tr>",
                esc(a["name"].as_str().unwrap_or("")),
                a["decks"],
                a["share"].as_f64().unwrap_or(0.0) * 100.0
            ));
        }
    }
    let mut deck_rows = String::new();
    if let Some(arr) = detail["decks"].as_array() {
        for d in arr {
            let legal = d["legal"].as_bool().unwrap_or(false);
            deck_rows.push_str(&format!(
                "<tr><td><a href=\"/decks/{}\">{}</a></td><td>{}</td><td>{}</td><td><span class=\"badge {}\">{}</span></td></tr>",
                esc(d["slug"].as_str().unwrap_or("")),
                esc(d["name"].as_str().unwrap_or("")),
                esc(d["author"].as_str().unwrap_or("")),
                esc(d["archetype"].as_str().unwrap_or("")),
                if legal { "legal" } else { "illegal" },
                if legal { "legal" } else { "illegal" }
            ));
        }
    }
    let body = format!(
        "<p><a href=\"/formats\">← Back to formats</a></p><div class=\"page-head\"><div><h1>{} <span class=\"chip\">{}</span></h1><p class=\"lead\">Legal sets: {} · Banned: {}</p></div></div>\
<p class=\"muted\">{} · {} legal / {} illegal</p>\
<div class=\"card\"><h2>Meta archetypes</h2><div class=\"table-wrap\"><table class=\"data-table\"><thead><tr><th scope=\"col\">Archetype</th><th scope=\"col\">Decks</th><th scope=\"col\">Share</th></tr></thead><tbody>{}</tbody></table></div></div>\
<div class=\"card\"><h2>Decks</h2><div class=\"table-wrap\"><table class=\"data-table\"><thead><tr><th scope=\"col\">Deck</th><th scope=\"col\">Author</th><th scope=\"col\">Archetype</th><th scope=\"col\">Legality</th></tr></thead><tbody>{}</tbody></table></div></div>",
        esc(detail["name"].as_str().unwrap_or("")),
        esc(detail["code"].as_str().unwrap_or("")),
        esc(&join_strings(&detail["legal_sets"])),
        esc(&join_strings(&detail["banned"])),
        count_label(detail["deck_count"].as_i64().unwrap_or(0), "deck"),
        detail["legal_decks"],
        detail["illegal_decks"],
        arch_rows,
        deck_rows
    );
    Ok(page(detail["name"].as_str().unwrap_or("Format"), "formats", &body))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_app() -> (tempfile::TempDir, App) {
        let dir = tempfile::tempdir().unwrap();
        let app = App::open(dir.path()).unwrap();
        (dir, app)
    }

    #[test]
    fn fixture_hashes_are_stable_and_cover_every_embedded_file() {
        let hashes = fixture_hashes();
        assert_eq!(hashes.len(), 7);
        for (name, sha, bytes) in &hashes {
            assert!(!name.is_empty());
            assert_eq!(sha.len(), 64, "{name}");
            assert!(*bytes > 0, "{name}");
        }
        let decks = hashes
            .iter()
            .find(|(n, _, _)| *n == "fixtures/decks.json")
            .unwrap();
        assert_eq!(decks.1, sha256_hex(FIXTURE_DECKS.as_bytes()));
        assert_eq!(decks.2, FIXTURE_DECKS.len());
    }

    #[test]
    fn parse_decklist_deterministic_and_sections() {
        let raw = "# comment\nDeck\n4 Lightning Bolt (M10) 146\n1 Lightning Bolt (M10) 146\n2x Monastery Swiftspear (KTK) 137\n1 Counterspell (MH2) 267\nSideboard:\nSB: 2 Counterspell (MH2) 267\nCommander\n1 Braids, Arisen Nightmare (DMU) 84\n";
        let parsed = parse_decklist(raw).unwrap();
        assert_eq!(
            parsed.counts,
            Counts {
                mainboard: 8,
                sideboard: 2,
                commander: 1,
                total: 11
            }
        );
        assert_eq!(
            parsed.mainboard_dict,
            BTreeMap::from([
                ("Counterspell".to_string(), 1),
                ("Lightning Bolt".to_string(), 5),
                ("Monastery Swiftspear".to_string(), 2),
            ])
        );
        assert_eq!(
            parsed.sideboard_dict,
            BTreeMap::from([("Counterspell".to_string(), 2)])
        );
        assert_eq!(
            parsed.commander_dict,
            BTreeMap::from([("Braids, Arisen Nightmare".to_string(), 1)])
        );
        let names: Vec<&str> = parsed.mainboard.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["Counterspell", "Lightning Bolt", "Monastery Swiftspear"]
        );
        let bolt = parsed
            .mainboard
            .iter()
            .find(|e| e.name == "Lightning Bolt")
            .unwrap();
        assert_eq!(bolt.quantity, 5);
        assert_eq!(bolt.set_code.as_deref(), Some("M10"));
        assert_eq!(bolt.collector_number.as_deref(), Some("146"));
        assert!(!bolt.foil);
        assert_eq!(parsed.hash.len(), 64);

        // Reordered input with the same cards normalises to the same value and hash.
        let reordered = "Sideboard\n2 Counterspell (MH2) 267\nDeck\n1 Counterspell (MH2) 267\n2 Monastery Swiftspear (KTK) 137\n1 Lightning Bolt (M10) 146\n4 Lightning Bolt (M10) 146\nCommander\n1 Braids, Arisen Nightmare (DMU) 84\n";
        let parsed2 = parse_decklist(reordered).unwrap();
        assert_eq!(parsed, parsed2);
        assert_eq!(parsed.hash, parsed2.hash);

        // Foil marker and trailing quantity shape.
        let foil_deck = parse_decklist("1 Lightning Bolt (M10) 146 *F*\nSol Ring 1\n").unwrap();
        let foil_bolt = foil_deck
            .mainboard
            .iter()
            .find(|e| e.name == "Lightning Bolt")
            .unwrap();
        assert!(foil_bolt.foil);
        assert_eq!(foil_bolt.set_code.as_deref(), Some("M10"));
        let sol = foil_deck
            .mainboard
            .iter()
            .find(|e| e.name == "Sol Ring")
            .unwrap();
        assert_eq!(sol.quantity, 1);
        assert_eq!(sol.set_code, None);

        // Malformed lines and unsupported sections are rejected deterministically.
        for bad in [
            "",
            "Lightning Bolt\n",
            "0 Lightning Bolt\n",
            "1\n",
            "Maybeboard\n1 Sol Ring\n",
        ] {
            let err = parse_decklist(bad).unwrap_err().to_string();
            assert!(err.starts_with("bad_decklist:"), "{bad}: {err}");
        }
    }

    #[test]
    fn clean_card_name_rules_and_database_cleanup() {
        let aliases = BTreeMap::from([
            ("lightnig bolt".to_string(), "Lightning Bolt".to_string()),
            ("snapcaster magee".to_string(), "Snapcaster Mage".to_string()),
        ]);
        let canonical = BTreeMap::from([
            ("lightning bolt".to_string(), "Lightning Bolt".to_string()),
            ("snapcaster mage".to_string(), "Snapcaster Mage".to_string()),
        ]);
        let (name, rules) = clean_card_name("  lightnig   bolt  ", &aliases, &canonical);
        assert_eq!(name, "Lightning Bolt");
        assert!(rules.contains(&"normalize".to_string()), "{rules:?}");
        assert!(rules.contains(&"alias".to_string()), "{rules:?}");

        let (name, rules) = clean_card_name("snapcaster magee", &aliases, &canonical);
        assert_eq!(name, "Snapcaster Mage");
        assert!(rules.contains(&"alias".to_string()), "{rules:?}");

        let (name, rules) = clean_card_name("lightning bolt", &aliases, &canonical);
        assert_eq!(name, "Lightning Bolt");
        assert!(rules.contains(&"canonical_case".to_string()), "{rules:?}");

        let empty = BTreeMap::new();
        let (name, rules) = clean_card_name("Urza\u{2019}s  Saga*", &empty, &empty);
        assert_eq!(name, "Urza's Saga");
        assert_eq!(rules, vec!["normalize".to_string()]);

        let (name, _) = clean_card_name("Wear//Tear.", &empty, &empty);
        assert_eq!(name, "Wear // Tear");

        let (name, rules) = clean_card_name("Lightning Bolt", &aliases, &canonical);
        assert_eq!(name, "Lightning Bolt");
        assert!(rules.is_empty(), "{rules:?}");

        let (_dir, mut app) = temp_app();
        let raw = "4 Lightning Bolt (M10) 146\n1 Lightnig Bolt (M10) 146\n2 Sol Ring (C21) 263\n";
        let imported = app
            .import_decklist(
                raw,
                Some("user-supplied"),
                ImportDeckOpts {
                    name: Some("Clean Deck".to_string()),
                    format: Some("standard".to_string()),
                    ..Default::default()
                },
            )
            .unwrap();
        let deck_id = imported["deck_id"].as_i64().unwrap();
        let dry = app.clean_database(false).unwrap();
        assert_eq!(dry["renamed"], 1, "{dry}");
        assert_eq!(dry["merged"], 1, "{dry}");
        assert_eq!(dry["changed"], true);
        assert_eq!(dry["applied"], false);
        assert_eq!(dry["dry_run"], true);
        let before = app.deck_detail(&deck_id.to_string()).unwrap();
        assert_eq!(before["mainboard_dict"]["Lightning Bolt"], 4);
        assert_eq!(before["mainboard_dict"]["Lightnig Bolt"], 1);

        let applied = app.clean_database(true).unwrap();
        assert_eq!(applied["applied"], true);
        assert_eq!(applied["renamed"], 1);
        assert_eq!(applied["merged"], 1);
        let after = app.deck_detail(&deck_id.to_string()).unwrap();
        assert_eq!(after["mainboard_dict"]["Lightning Bolt"], 5);
        assert_eq!(after["mainboard_dict"]["Lightnig Bolt"], Value::Null);
        assert_eq!(after["counts"]["mainboard"], 7);
        let (meta, _) = app.load_deck(&deck_id.to_string()).unwrap();
        assert!(meta.raw_decklist.contains("5 Lightning Bolt (M10) 146"));

        let again = app.clean_database(true).unwrap();
        assert_eq!(again["renamed"], 0);
        assert_eq!(again["merged"], 0);
        assert_eq!(again["changed"], false);
        assert_eq!(again["applied"], false);
    }

    #[test]
    fn explicit_source_modes_and_disabled_refusal() {
        let (_dir, mut app) = temp_app();
        let sources = app.sources_summary().unwrap();
        assert_eq!(sources["count"], 6);
        assert_eq!(sources["enabled_count"], 3);
        assert_eq!(sources["disabled_count"], 3);
        assert!(sources["policy"]
            .as_str()
            .unwrap()
            .contains("no default network scraping"));
        for name in ["mtggoldfish", "aetherhub", "mtgazone"] {
            let entry = sources["sources"]
                .as_array()
                .unwrap()
                .iter()
                .find(|s| s["name"] == name)
                .unwrap();
            assert_eq!(entry["enabled"], false);
            assert!(entry["reason"]
                .as_str()
                .unwrap()
                .contains("live scraping disabled"));
            let err = app.ensure_source(Some(name)).unwrap_err().to_string();
            assert!(err.starts_with("source_disabled:"), "{err}");
            assert!(err.contains(name), "{err}");
        }
        let missing = app.ensure_source(None).unwrap_err().to_string();
        assert!(missing.starts_with("source_required:"), "{missing}");
        let unknown = app
            .ensure_source(Some("http://example.invalid"))
            .unwrap_err()
            .to_string();
        assert!(unknown.starts_with("unknown_source:"), "{unknown}");
        assert_eq!(
            app.ensure_source(Some("user-supplied")).unwrap(),
            "user-supplied"
        );
        assert_eq!(
            app.ensure_source(Some("permitted-fixture")).unwrap(),
            "permitted-fixture"
        );
        assert_eq!(
            app.ensure_source(Some("permitted-snapshot")).unwrap(),
            "permitted-snapshot"
        );

        let before = app.list_decks().unwrap()["count"].as_i64().unwrap();
        let denied = app
            .import_decklist(
                "4 Lightning Bolt (M10) 146\n",
                Some("mtggoldfish"),
                ImportDeckOpts::default(),
            )
            .unwrap_err()
            .to_string();
        assert!(denied.starts_with("source_disabled:"), "{denied}");
        assert_eq!(
            app.list_decks().unwrap()["count"].as_i64().unwrap(),
            before,
            "disabled import must not mutate the database"
        );
        let ok = app
            .import_decklist(
                "4 Lightning Bolt (M10) 146\n",
                Some("user-supplied"),
                ImportDeckOpts {
                    name: Some("Allowed Deck".to_string()),
                    format: Some("standard".to_string()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(ok["imported"], true);
        assert_eq!(ok["source"], "user-supplied");
        assert_eq!(
            app.list_decks().unwrap()["count"].as_i64().unwrap(),
            before + 1
        );
    }

    #[test]
    fn content_hash_provenance_dedupe() {
        let (_dir, mut app) = temp_app();
        let raw = "4 Lightning Bolt (M10) 146\n2 Ponder (C18) 93\n";
        let opts = || ImportDeckOpts {
            name: Some("Dedupe Deck".to_string()),
            format: Some("standard".to_string()),
            ..Default::default()
        };
        let first = app
            .import_decklist(raw, Some("user-supplied"), opts())
            .unwrap();
        assert_eq!(first["imported"], true);
        assert_eq!(first["duplicate"], false);
        assert_eq!(first["inserted"], 1);
        let sha = first["sha256"].as_str().unwrap().to_string();
        assert_eq!(sha.len(), 64);
        let decks_after_first = app.list_decks().unwrap()["count"].as_i64().unwrap();

        let second = app
            .import_decklist(raw, Some("user-supplied"), opts())
            .unwrap();
        assert_eq!(second["imported"], false);
        assert_eq!(second["duplicate"], true);
        assert_eq!(second["inserted"], 0);
        assert_eq!(second["sha256"].as_str().unwrap(), sha);
        assert_eq!(
            app.list_decks().unwrap()["count"].as_i64().unwrap(),
            decks_after_first
        );
        let imports: i64 = app
            .conn
            .query_row(
                "SELECT COUNT(*) FROM imports WHERE sha256 = ?1",
                [&sha],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(imports, 1);

        let prov = app.provenance().unwrap();
        let entries = prov["entries"].as_array().unwrap();
        let matches: Vec<_> = entries
            .iter()
            .filter(|e| {
                e["source"] == "import:decklist:user-supplied"
                    && e["sha256"].as_str() == Some(sha.as_str())
            })
            .collect();
        assert_eq!(matches.len(), 1, "import provenance must be appended once");
        assert!(entries.iter().any(|e| {
            e["source"] == "embedded:fixtures/decks.json"
                && e["sha256"].as_str() == Some(sha256_hex(FIXTURE_DECKS.as_bytes()).as_str())
        }));

        let third = app
            .import_decklist(
                "4 Ponder (C18) 93\n",
                Some("user-supplied"),
                opts(),
            )
            .unwrap();
        assert_eq!(third["inserted"], 1);
        assert_ne!(third["sha256"].as_str().unwrap(), sha);
        assert_eq!(
            app.list_decks().unwrap()["count"].as_i64().unwrap(),
            decks_after_first + 1
        );
    }

    #[test]
    fn deck_price_format_pages_computed_from_fixture() {
        let (_dir, app) = temp_app();
        let decks = app.list_decks().unwrap();
        assert_eq!(decks["count"], 5);
        assert_eq!(decks["decks"][0]["slug"], "fixture-standard-mono-red");
        assert_eq!(
            app.list_decks_filtered(Some("standard"), None).unwrap()["count"],
            2
        );
        assert_eq!(
            app.list_decks_filtered(Some("modern"), None).unwrap()["count"],
            2
        );
        assert_eq!(
            app.list_decks_filtered(None, Some("Burn")).unwrap()["count"],
            1
        );

        let mono_red = app.deck_detail("fixture-standard-mono-red").unwrap();
        assert_eq!(
            mono_red["counts"],
            json!({"mainboard": 12, "sideboard": 3, "commander": 0, "total": 15})
        );
        assert_eq!(
            mono_red["mainboard_dict"],
            json!({"Lava Spike": 4, "Lightning Bolt": 4, "Monastery Swiftspear": 4})
        );
        assert_eq!(mono_red["price"]["mainboard_usd_cents"], 1196);
        assert_eq!(mono_red["price"]["sideboard_usd_cents"], 1850);
        assert_eq!(mono_red["price"]["total_usd_cents"], 3046);
        assert_eq!(mono_red["price"]["missing_priced"], json!([]));
        assert_eq!(mono_red["legality"]["legal"], true);
        assert_eq!(mono_red["legality"]["format"], "standard");

        // Exact fixture JSON equality with the deterministic parser output.
        let seed: Vec<DeckSeed> = serde_json::from_str(FIXTURE_DECKS).unwrap();
        let parsed = parse_decklist(&seed[0].decklist).unwrap();
        assert_eq!(
            mono_red["mainboard"],
            serde_json::to_value(&parsed.mainboard).unwrap()
        );
        assert_eq!(
            mono_red["sideboard"],
            serde_json::to_value(&parsed.sideboard).unwrap()
        );
        assert_eq!(
            mono_red["mainboard_dict"],
            serde_json::to_value(&parsed.mainboard_dict).unwrap()
        );
        assert_eq!(
            mono_red["counts"],
            serde_json::to_value(&parsed.counts).unwrap()
        );
        assert_eq!(mono_red["hash"].as_str().unwrap(), parsed.hash);

        let azorius = app
            .deck_detail("fixture-standard-azorius-control")
            .unwrap();
        assert_eq!(azorius["price"]["total_usd_cents"], 3630);
        assert_eq!(azorius["legality"]["legal"], true);

        let commander = app.deck_detail("fixture-commander-artifacts").unwrap();
        assert_eq!(
            commander["counts"],
            json!({"mainboard": 4, "sideboard": 0, "commander": 1, "total": 5})
        );
        assert_eq!(
            commander["mainboard_dict"],
            json!({"Arcane Signet": 1, "Command Tower": 1, "Sol Ring": 2})
        );
        assert_eq!(commander["price"]["total_usd_cents"], 560);

        let burn = app.deck_detail("fixture-modern-burn").unwrap();
        assert_eq!(burn["legality"]["legal"], true);
        let phoenix = app.deck_detail("fixture-modern-phoenix").unwrap();
        assert_eq!(phoenix["legality"]["legal"], false);
        let viols = phoenix["legality"]["violations"].as_array().unwrap();
        assert_eq!(viols.len(), 1);
        assert_eq!(viols[0]["name"], "Faithless Looting");
        assert_eq!(viols[0]["reason"], "banned");
        assert!(app
            .deck_detail("9999")
            .unwrap_err()
            .to_string()
            .starts_with("deck_not_found:"));

        let prices = app.prices_summary(None).unwrap();
        assert_eq!(prices["count"], 19);
        assert_eq!(prices["printing_count"], 20);
        let bolt = app.price_detail("Lightning Bolt").unwrap();
        assert_eq!(bolt["card_name"], "Lightning Bolt");
        assert_eq!(bolt["printing_count"], 2);
        assert_eq!(bolt["best_usd"], 1.25);
        assert_eq!(bolt["min_usd"], 1.25);
        assert_eq!(bolt["max_usd"], 25.0);
        assert_eq!(bolt["best_printing"]["set_code"], "M10");
        assert_eq!(bolt["printings"][0]["set_code"], "M10");
        assert_eq!(
            app.price_detail("lightning bolt").unwrap()["card_name"],
            "Lightning Bolt"
        );
        assert_eq!(
            app.price_detail("lightnig bolt").unwrap()["card_name"],
            "Lightning Bolt"
        );
        assert!(app
            .price_detail("Not A Card")
            .unwrap_err()
            .to_string()
            .starts_with("card_not_found:"));
        let filtered_prices = app.prices_summary(Some("bolt")).unwrap();
        assert_eq!(filtered_prices["count"], 2);
        assert_eq!(filtered_prices["printing_count"], 3);

        let formats = app.formats_summary().unwrap();
        assert_eq!(formats["count"], 4);
        let standard = formats["formats"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["code"] == "standard")
            .unwrap()
            .clone();
        assert_eq!(standard["deck_count"], 2);
        assert_eq!(standard["banned"], json!(["Fable of the Mirror-Breaker"]));
        let archetypes = standard["archetypes"].as_array().unwrap();
        assert_eq!(archetypes.len(), 2);
        let control = archetypes.iter().find(|a| a["name"] == "Control").unwrap();
        assert_eq!(control["decks"], 1);
        assert!((control["share"].as_f64().unwrap() - 0.5).abs() < 1e-12);

        let standard_detail = app.format_detail("standard").unwrap();
        assert_eq!(standard_detail["legal_decks"], 2);
        assert_eq!(standard_detail["illegal_decks"], 0);
        let modern_detail = app.format_detail("modern").unwrap();
        assert_eq!(modern_detail["legal_decks"], 1);
        assert_eq!(modern_detail["illegal_decks"], 1);
        assert!(modern_detail["decks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["slug"] == "fixture-modern-phoenix" && d["legal"] == false));
        assert!(app
            .format_detail("vintage")
            .unwrap_err()
            .to_string()
            .starts_with("format_not_found:"));
    }

    #[test]
    fn export_import_roundtrip_and_idempotent_import() {
        let (_dir1, mut app1) = temp_app();
        let imported = app1
            .import_decklist(
                "4 Lightning Bolt (M10) 146\n1 Consider (MID) 44\n",
                Some("user-supplied"),
                ImportDeckOpts {
                    name: Some("Smoke Roundtrip".to_string()),
                    format: Some("standard".to_string()),
                    archetype: Some("Control".to_string()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(imported["imported"], true);
        let exported = app1.export_state().unwrap();
        assert_eq!(exported["port"], PORT_ID);
        assert_eq!(exported["decks"].as_array().unwrap().len(), 6);
        assert_eq!(exported["prices"].as_array().unwrap().len(), 20);
        assert_eq!(exported["formats"].as_array().unwrap().len(), 4);
        let raw = serde_json::to_string(&exported).unwrap();

        let (_dir2, mut app2) = temp_app();
        let roundtrip = app2.import_dataset(&raw, Some("user-supplied")).unwrap();
        assert_eq!(roundtrip["imported"], true);
        assert_eq!(roundtrip["duplicate"], false);
        assert_eq!(roundtrip["counts"]["decks"], 1);
        assert_eq!(roundtrip["decks_skipped"], 5);
        assert_eq!(app2.list_decks().unwrap()["count"], 6);
        assert!(app2.deck_detail("smoke-roundtrip").is_ok());

        let dup = app2.import_dataset(&raw, Some("user-supplied")).unwrap();
        assert_eq!(dup["duplicate"], true);
        assert_eq!(dup["inserted"], 0);
        assert_eq!(app2.list_decks().unwrap()["count"], 6);

        let dataset = r#"{"prices":[{"card_name":"Smoke Card","set_code":"TST","collector_number":"1","vendor":"fixture-vendor","usd":1.0,"tix":0.1,"eur":0.9}]}"#;
        let price_import = app2
            .import_dataset(dataset, Some("permitted-snapshot"))
            .unwrap();
        assert_eq!(price_import["counts"]["prices"], 1);
        assert_eq!(app2.price_detail("Smoke Card").unwrap()["best_usd"], 1.0);
        let price_dup = app2
            .import_dataset(dataset, Some("permitted-snapshot"))
            .unwrap();
        assert_eq!(price_dup["duplicate"], true);
        assert_eq!(price_dup["inserted"], 0);

        for bad in [
            "{}",
            "not json",
            r#"{"decks":[{"name":"x"}]}"#,
            r#"{"prices":[{"card_name":""}]}"#,
        ] {
            let err = app2
                .import_dataset(bad, Some("user-supplied"))
                .unwrap_err()
                .to_string();
            assert!(err.starts_with("bad_import:"), "{bad}: {err}");
        }
        assert!(app2
            .import_dataset(&raw, None)
            .unwrap_err()
            .to_string()
            .starts_with("source_required:"));
        assert!(app2
            .import_dataset(&raw, Some("mtggoldfish"))
            .unwrap_err()
            .to_string()
            .starts_with("source_disabled:"));
    }

    #[test]
    fn ui_pages_render_core_routes() {
        let (_dir, app) = temp_app();
        let empty = HashMap::new();
        for path in [
            "/",
            "/decks",
            "/decks/fixture-standard-mono-red",
            "/prices",
            "/prices/Lightning%20Bolt",
            "/formats",
            "/formats/standard",
            "/sources",
            "/import",
            "/provenance",
        ] {
            let html = app
                .render_page(path, &empty)
                .unwrap()
                .unwrap_or_else(|| panic!("missing UI page {path}"));
            assert!(
                html.contains("<html") && html.contains("/static/app.css"),
                "bad UI page {path}"
            );
            assert_eq!(html.matches("<h1").count(), 1, "expected one h1 on {path}");
            assert!(html.contains("<nav class=\"site-nav\" aria-label=\"Main\">"));
            assert!(html.contains("aria-current=\"page\""));
            assert!(html.contains("class=\"skip-link\""));
            assert!(html.contains("<main id=\"content\">"));
            assert!(html.contains("class=\"site-footer\""));
            assert!(html.contains("role=\"search\""));
        }
        let home = app.render_page("/", &empty).unwrap().unwrap();
        assert!(home.contains("<form"));
        assert!(home.contains("GoldfishScrape"));
        assert!(home.contains("permitted"));
        assert!(home.contains("<h1>GoldfishScrape Homepage</h1>"));
        assert!(home.contains("Popular decks"));
        assert!(home.contains("Tools &amp; features"));
        assert!(home.contains("class=\"deck-card\""));
        let deck = app
            .render_page("/decks/fixture-standard-mono-red", &empty)
            .unwrap()
            .unwrap();
        assert!(deck.contains("Mono-Red Aggro"));
        assert!(deck.contains("Lightning Bolt"));
        assert!(deck.contains("legal"));
        let import_page = app.render_page("/import", &empty).unwrap().unwrap();
        assert!(import_page.contains("/api/parse-decklist"));
        assert!(import_page.contains("clean-database"));
        assert!(import_page.contains("mtggoldfish"));
        for id in ["parseText", "importText", "datasetText"] {
            assert!(
                import_page.contains(&format!("<label for=\"{id}\">")),
                "missing label for {id}"
            );
        }
        assert!(import_page.contains("aria-live=\"polite\""));
        let sources = app.render_page("/sources", &empty).unwrap().unwrap();
        assert!(sources.contains("mtggoldfish"));
        assert!(sources.contains("disabled"));
        assert!(sources.contains("No default network scraping."));
        let provenance = app.render_page("/provenance", &empty).unwrap().unwrap();
        assert!(provenance.contains("class=\"data-table hash-table\""));
        assert!(provenance.contains("class=\"path\""));
        assert!(APP_CSS.contains("--brand: #ee9746"));
        assert!(APP_CSS.contains(".hash-table"));
        assert!(APP_CSS.contains("@media (max-width: 720px)"));

        let mut query = HashMap::new();
        query.insert("format".to_string(), "standard".to_string());
        let filtered = app.render_page("/decks", &query).unwrap().unwrap();
        assert!(filtered.contains("Fixture Standard"));
        assert!(!filtered.contains("Fixture Modern"));
        assert!(app.render_page("/nope", &empty).unwrap().is_none());
        assert!(app.render_page("/decks/nope", &empty).unwrap().is_none());
        assert!(app.render_page("/prices/Nope", &empty).unwrap().is_none());
    }
}
