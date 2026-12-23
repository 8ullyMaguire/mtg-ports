//! P32 — clean-room mtg-mazz3rr deck data importer/normaliser parity core.
//!
//! Local-first implementation of the user-visible behaviour of `mazz3rr/mtg`:
//! Scryfall-shaped bulk card snapshots, Arena/MTGO decklist parsing, deck
//! normalisation/validation with content-hash dedupe (`regular`/`extended`
//! decklist IDs), explicit source modes (live scrapers refused by name),
//! normalised exports (arena/regular/extended/json/forge/xmage) and provenance.
//! No upstream Python code or scraped data is copied; embedded data is a
//! hand-authored clean-room fixture.

use anyhow::{anyhow, Context, Result};
use port_core::{open_db, record_provenance, sha256_hex};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const PORT_ID: &str = "p32-mtg-mazz3rr";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const ROUTE_COUNT: usize = 22;
pub const ATTRIBUTION: &str = "Clean-room behavior port of mazz3rr/mtg deck data importer/normaliser (MIT upstream reference; no upstream code or data copied; no scraping or default network fetch).";
pub const MIN_MAINDECK_SIZE: i64 = 60;
pub const MAX_SIDEBOARD_SIZE: i64 = 15;
pub const MIN_AGGRO_CMC: f64 = 2.3;
pub const MAX_CONTROL_CREATURES_COUNT: i64 = 10;

pub const FIXTURE_CARDS: &str = include_str!("../fixtures/cards.json");
pub const FIXTURE_DECK: &str = include_str!("../fixtures/deck-arena.txt");
pub const FIXTURE_COMMANDER: &str = include_str!("../fixtures/deck-commander.txt");
pub const FIXTURE_EXPECTED_REGULAR: &str = include_str!("../fixtures/expected-regular.txt");
pub const FIXTURE_EXPECTED_EXTENDED: &str = include_str!("../fixtures/expected-extended.txt");
pub const FIXTURE_SOURCES: &str = include_str!("../fixtures/sources.json");
pub const MIGRATION_0001: &str = include_str!("../migrations/0001_init.sql");
pub const ASSET_INDEX: &str = include_str!("../assets/index.html");
pub const ASSET_APP_JS: &str = include_str!("../assets/app.js");
pub const ASSET_STYLE: &str = include_str!("../assets/style.css");

const THEMES: &[&str] = &[
    "Affinity", "Aristocrats", "Artifacts", "Auras", "Blink", "Bogles", "Burn", "Cantrips",
    "Cascade", "Control", "Counters", "Counterspells", "Cycling", "Discard", "Dredge", "Elves",
    "Enchantments", "Energy", "Equipment", "Exile", "Flash", "Goblins", "Graveyard", "Landfall",
    "Lands", "Lifegain", "Mill", "Prowess", "Ramp", "Sacrifice", "Spells", "Tokens", "Tribal",
    "Vehicles", "Wizards", "Zombies",
];

fn port_err(code: &str, detail: impl std::fmt::Display) -> anyhow::Error {
    anyhow!("{code}: {detail}")
}

pub fn fixture_hashes() -> Vec<(&'static str, String, usize)> {
    [
        ("fixtures/cards.json", FIXTURE_CARDS),
        ("fixtures/deck-arena.txt", FIXTURE_DECK),
        ("fixtures/deck-commander.txt", FIXTURE_COMMANDER),
        ("fixtures/expected-regular.txt", FIXTURE_EXPECTED_REGULAR),
        ("fixtures/expected-extended.txt", FIXTURE_EXPECTED_EXTENDED),
        ("fixtures/sources.json", FIXTURE_SOURCES),
        ("migrations/0001_init.sql", MIGRATION_0001),
        ("assets/index.html", ASSET_INDEX),
        ("assets/app.js", ASSET_APP_JS),
        ("assets/style.css", ASSET_STYLE),
    ]
    .iter()
    .map(|(name, content)| (*name, sha256_hex(content.as_bytes()), content.len()))
    .collect()
}

// ---------------------------------------------------------------------------
// Card data model and clean-room snapshot parsing
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Card {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub oracle_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub mana_cost: String,
    #[serde(default)]
    pub cmc: f64,
    #[serde(default)]
    pub type_line: String,
    #[serde(default)]
    pub oracle_text: String,
    #[serde(default)]
    pub colors: Vec<String>,
    #[serde(default)]
    pub color_identity: Vec<String>,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub set: String,
    #[serde(default)]
    pub set_name: String,
    #[serde(default)]
    pub collector_number: String,
    #[serde(default)]
    pub rarity: String,
    #[serde(default)]
    pub released_at: String,
    #[serde(default)]
    pub legalities: BTreeMap<String, String>,
    #[serde(default)]
    pub layout: String,
    #[serde(default)]
    pub is_companion: bool,
    #[serde(default)]
    pub power: Option<String>,
    #[serde(default)]
    pub toughness: Option<String>,
}

fn value_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn value_string_vec(v: Option<&Value>) -> Vec<String> {
    v.and_then(|x| x.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|i| {
                    value_string(i).map(|s| s.trim().to_ascii_uppercase())
                })
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn value_f64(v: Option<&Value>) -> f64 {
    match v {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
        Some(Value::String(s)) => s.trim().parse::<f64>().unwrap_or(0.0),
        _ => 0.0,
    }
}

fn value_bool(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => matches!(s.trim().to_ascii_lowercase().as_str(), "true" | "1" | "yes"),
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        _ => false,
    }
}

fn value_legalities(v: Option<&Value>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if let Some(obj) = v.and_then(|x| x.as_object()) {
        for (k, val) in obj {
            if let Some(s) = value_string(val) {
                out.insert(k.clone(), s);
            }
        }
    }
    out
}

fn card_from_object(
    obj: &serde_json::Map<String, Value>,
    index: usize,
) -> Result<Card> {
    let name = obj
        .get("name")
        .and_then(value_string)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| port_err("bad_import", format!("card {index} is missing a name")))?;
    let get = |key: &str| obj.get(key);
    let mut card = Card {
        id: get("id").and_then(value_string).unwrap_or_default(),
        oracle_id: get("oracle_id").and_then(value_string).unwrap_or_default(),
        name: name.clone(),
        mana_cost: get("mana_cost").and_then(value_string).unwrap_or_default(),
        cmc: value_f64(get("cmc")),
        type_line: get("type_line").and_then(value_string).unwrap_or_default(),
        oracle_text: get("oracle_text").and_then(value_string).unwrap_or_default(),
        colors: value_string_vec(get("colors")),
        color_identity: value_string_vec(get("color_identity")),
        keywords: get("keywords")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(value_string).collect())
            .unwrap_or_default(),
        set: get("set")
            .and_then(value_string)
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase(),
        set_name: get("set_name").and_then(value_string).unwrap_or_default(),
        collector_number: get("collector_number")
            .and_then(value_string)
            .unwrap_or_default()
            .trim()
            .to_string(),
        rarity: get("rarity")
            .and_then(value_string)
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase(),
        released_at: get("released_at").and_then(value_string).unwrap_or_default(),
        legalities: value_legalities(get("legalities")),
        layout: get("layout")
            .and_then(value_string)
            .unwrap_or_else(|| "normal".to_string()),
        is_companion: value_bool(get("is_companion"))
            || get("keywords").map(|v| value_string_vec(Some(v)).iter().any(|k| k == "COMPANION")).unwrap_or(false),
        power: get("power").and_then(value_string),
        toughness: get("toughness").and_then(value_string),
    };
    if card.id.trim().is_empty() {
        let seed = format!("{}|{}|{}", card.name, card.set, card.collector_number);
        card.id = format!("imported-{}", &sha256_hex(seed.as_bytes())[..16]);
    }
    if card.oracle_id.trim().is_empty() {
        card.oracle_id = card.id.clone();
    }
    Ok(card)
}

fn is_token_card(obj: &serde_json::Map<String, Value>) -> bool {
    let layout = obj
        .get("layout")
        .and_then(value_string)
        .unwrap_or_default()
        .to_ascii_lowercase();
    if layout == "token" {
        return true;
    }
    let type_line = obj
        .get("type_line")
        .and_then(value_string)
        .unwrap_or_default()
        .to_ascii_lowercase();
    type_line.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == "token")
}

fn is_not_legal_anywhere(obj: &serde_json::Map<String, Value>) -> bool {
    match obj.get("legalities").and_then(|v| v.as_object()) {
        Some(legal) if !legal.is_empty() => legal
            .values()
            .all(|v| value_string(v).map(|s| s == "not_legal").unwrap_or(false)),
        _ => false,
    }
}

/// Parse Scryfall bulk-shaped card JSON (array, `{"data": [...]}` or
/// `{"cards": [...]}`). Token cards and cards legal in no format are skipped,
/// mirroring upstream `bulk_data(legal_only, non_token_only)`.
pub fn parse_cards_json(raw: &str) -> Result<(Vec<Card>, usize)> {
    let value: Value = serde_json::from_str(raw)
        .map_err(|e| port_err("bad_import", format!("invalid JSON: {e}")))?;
    let arr = match &value {
        Value::Array(a) => a,
        Value::Object(o) => o
            .get("data")
            .and_then(|v| v.as_array())
            .or_else(|| o.get("cards").and_then(|v| v.as_array()))
            .ok_or_else(|| {
                port_err(
                    "bad_import",
                    "expected a JSON array of cards or an object with data/cards array",
                )
            })?,
        _ => {
            return Err(port_err(
                "bad_import",
                "expected a JSON array of cards or an object with data/cards array",
            ))
        }
    };
    if arr.is_empty() {
        return Err(port_err("bad_import", "card snapshot contains no cards"));
    }
    let mut cards = Vec::with_capacity(arr.len());
    let mut skipped = 0usize;
    for (idx, item) in arr.iter().enumerate() {
        let obj = item
            .as_object()
            .ok_or_else(|| port_err("bad_import", format!("card {idx} must be a JSON object")))?;
        if is_token_card(obj) || is_not_legal_anywhere(obj) {
            skipped += 1;
            continue;
        }
        cards.push(card_from_object(obj, idx)?);
    }
    if cards.is_empty() {
        return Err(port_err(
            "bad_import",
            "card snapshot contains no importable cards",
        ));
    }
    Ok((cards, skipped))
}

// ---------------------------------------------------------------------------
// Name normalisation and card lookup
// ---------------------------------------------------------------------------

pub fn collapse_ws(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Normalise card names/separators: unicode punctuation folding, split-card
/// separator (`///`, `/`, `//` -> ` // `), whitespace collapse.
pub fn normalize_name(raw: &str) -> String {
    let mut folded = String::with_capacity(raw.len());
    for ch in raw.chars() {
        let mapped = match ch {
            '\u{2018}' | '\u{2019}' => '\'',
            '\u{201C}' | '\u{201D}' => '"',
            '\u{2013}' | '\u{2014}' | '\u{2011}' => '-',
            '\u{00A0}' => ' ',
            '\u{A789}' => ':',
            c => c,
        };
        folded.push(mapped);
    }
    let collapsed = collapse_ws(&folded);
    let split_norm = if collapsed.contains('/') {
        let parts: Vec<&str> = collapsed
            .split('/')
            .map(|p| p.trim())
            .filter(|p| !p.is_empty())
            .collect();
        if parts.len() >= 2 {
            parts.join(" // ")
        } else {
            collapsed
        }
    } else {
        collapsed
    };
    collapse_ws(split_norm.trim())
}

fn find_by_name<'a>(cards: &'a [Card], name: &str) -> Option<&'a Card> {
    let key = normalize_name(name).to_ascii_lowercase();
    if let Some(card) = cards.iter().find(|c| c.name.to_ascii_lowercase() == key) {
        return Some(card);
    }
    // First-face fallback in both directions: querying "Fire" finds
    // "Fire // Ice", and querying "Fire // Ice" finds either printing.
    let face_key = key.split_once(" // ").map(|(f, _)| f.trim()).unwrap_or(&key);
    if let Some(card) = cards.iter().find(|c| {
        let card_name = c.name.to_ascii_lowercase();
        let card_face = card_name
            .split_once(" // ")
            .map(|(f, _)| f.trim())
            .unwrap_or(&card_name);
        card_face == face_key
    }) {
        return Some(card);
    }
    None
}

/// Resolve a card by set/collector (when supplied and the name agrees), then by
/// scryfall/oracle id, then by case-insensitive name (with multiface first-face
/// fallback). Mirrors upstream `DeckParser.find_card` order.
pub fn resolve_card(
    cards: &[Card],
    name: &str,
    set_code: Option<&str>,
    collector_number: Option<&str>,
    scryfall_id: Option<&str>,
    oracle_id: Option<&str>,
) -> Result<Card> {
    let wanted = normalize_name(name);
    if let (Some(set), Some(collector)) = (set_code, collector_number) {
        let s = set.trim().to_ascii_lowercase();
        let c = collector.trim();
        if let Some(card) = cards.iter().find(|card| {
            card.set.eq_ignore_ascii_case(&s)
                && card.collector_number.eq_ignore_ascii_case(c)
                && normalize_name(&card.name).eq_ignore_ascii_case(&wanted)
        }) {
            return Ok(card.clone());
        }
    }
    if let Some(id) = scryfall_id.filter(|s| !s.trim().is_empty()) {
        if let Some(card) = cards.iter().find(|c| c.id.eq_ignore_ascii_case(id.trim())) {
            return Ok(card.clone());
        }
    }
    if let Some(id) = oracle_id.filter(|s| !s.trim().is_empty()) {
        if let Some(card) = cards
            .iter()
            .find(|c| c.oracle_id.eq_ignore_ascii_case(id.trim()))
        {
            return Ok(card.clone());
        }
    }
    if let Some(card) = find_by_name(cards, &wanted) {
        return Ok(card.clone());
    }
    Err(port_err(
        "card_not_found",
        format!("Unable to find card '{name}'"),
    ))
}

pub fn card_from_name(cards: &[Card], name: &str) -> Option<Card> {
    find_by_name(cards, name).cloned()
}

// ---------------------------------------------------------------------------
// Arena/MTGO decklist parsing
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CardEntry {
    pub quantity: i64,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collector_number: Option<String>,
    #[serde(default)]
    pub foil: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct Counts {
    #[serde(default)]
    pub mainboard: i64,
    #[serde(default)]
    pub sideboard: i64,
    #[serde(default)]
    pub commander: i64,
    #[serde(default)]
    pub companion: i64,
    #[serde(default)]
    pub total: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct DeckMetadata {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archetype: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ParsedDeck {
    pub metadata: DeckMetadata,
    pub mainboard: Vec<CardEntry>,
    pub sideboard: Vec<CardEntry>,
    pub commander: Vec<CardEntry>,
    pub companion: Vec<CardEntry>,
    pub counts: Counts,
    pub regular_sha256: String,
    pub extended_sha256: String,
    pub decklist_id: String,
    pub decklist_extended_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedDecklists {
    pub object: String,
    pub count: usize,
    pub decks: Vec<ParsedDeck>,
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

fn section_candidates(kind: &str) -> &'static [&'static str] {
    match kind {
        "main" => &[
            "main", "maindeck", "main deck", "mainboard", "main board", "deck", "decklist",
            "deck list", "牌库", "牌庫", "mazzo", "デッキ", "덱", "колода", "mazo", "malet",
        ],
        "side" => &[
            "side", "sideboard", "sidedeck", "sidelist", "side board", "side deck", "side list",
            "备牌", "備牌", "réserve", "サイドボード", "사이드보드", "резерв", "banquillo",
            "reserva",
        ],
        "commander" => &[
            "commander", "指挥官", "指揮官", "commandant", "kommandeur", "comandante", "統率者",
            "コマンダー", "사령관", "командир",
        ],
        "companion" => &[
            "companion", "伙伴", "夥伴", "compagnon", "gefährte", "compagno", "相棒", "동료",
            "companheiro", "компаньон", "compañero",
        ],
        "about" => &["about"],
        _ => &[],
    }
}

/// Match bracketed Forge-style sections such as `[metadata]`, `[Main]`,
/// `[Commander]` and `[Sideboard]`.
fn bracketed_section_kind(trimmed: &str) -> Option<&'static str> {
    let inner = trimmed.strip_prefix('[')?.strip_suffix(']')?;
    let lower = collapse_ws(inner).to_ascii_lowercase();
    match lower.as_str() {
        "metadata" => Some("metadata"),
        "main" | "mainboard" | "main deck" | "deck" => Some("main"),
        "side" | "sideboard" | "side deck" => Some("side"),
        "commander" => Some("commander"),
        "companion" => Some("companion"),
        _ => None,
    }
}

/// Recognize metadata header lines from Forge (`Name=...`) and XMage
/// (`NAME:...`) exported decks. Returns the canonical metadata field name.
fn metadata_header(line: &str) -> Option<(&'static str, String)> {
    let sep = line.find(|c| c == ':' || c == '=')?;
    if sep == 0 {
        return None;
    }
    let key = line[..sep].trim().to_ascii_lowercase();
    let value = line[sep + 1..].trim();
    if value.is_empty() {
        return None;
    }
    let field = match key.as_str() {
        "name" => "name",
        "format" => "format",
        "author" => "author",
        "date" => "date",
        "url" => "url",
        "archetype" => "archetype",
        "theme" => "theme",
        "source" => "source",
        _ => return None,
    };
    Some((field, value.to_string()))
}

fn apply_metadata(metadata: &mut DeckMetadata, field: &str, value: String) {
    match field {
        "name" => metadata.name = Some(value),
        "format" => metadata.format = Some(value),
        "author" => metadata.author = Some(value),
        "date" => metadata.date = Some(value),
        "url" => metadata.url = Some(value),
        "archetype" => metadata.archetype = Some(value),
        "theme" => metadata.theme = Some(value),
        // `Source` is consumed so it is not mistaken for a card line; the
        // port records provenance through explicit source modes.
        _ => {}
    }
}

/// Strip an optional trailing section count such as `Deck (60)`, `Sideboard 15`
/// or `Commander: 1`, then match the section keyword case-insensitively.
fn section_kind(line: &str) -> Option<&'static str> {
    let mut trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(kind) = bracketed_section_kind(trimmed) {
        return Some(kind);
    }
    if trimmed.ends_with(':') {
        trimmed = trimmed[..trimmed.len() - 1].trim_end();
    }
    // strip trailing count with optional brackets/parens
    let mut core = trimmed;
    if let Some(last_space) = core.rfind(char::is_whitespace) {
        let tail = &core[last_space + 1..];
        let tail_no_brackets = tail
            .trim_end_matches([')', ']'])
            .trim_start_matches(['(', '[']);
        if !tail_no_brackets.is_empty() && tail_no_brackets.chars().all(|c| c.is_ascii_digit()) {
            core = core[..last_space].trim_end();
        }
    } else if let Some(open) = core.rfind('(') {
        if core.ends_with(')') {
            core = core[..open].trim_end();
        }
    }
    if let Some(open) = core.rfind('(') {
        if core.ends_with(')') {
            core = core[..open].trim_end();
        }
    }
    if let Some(open) = core.rfind('[') {
        if core.ends_with(']') {
            core = core[..open].trim_end();
        }
    }
    if core.ends_with(':') {
        core = core[..core.len() - 1].trim_end();
    }
    let lower = collapse_ws(core).to_ascii_lowercase();
    for kind in ["main", "side", "commander", "companion", "about"] {
        if section_candidates(kind).iter().any(|c| *c == lower) {
            return Some(kind);
        }
    }
    None
}

/// Parse the leading `[SET:COLLECTOR]` marker of an XMage card line, e.g.
/// `[M10:146] Lightning Bolt`.
fn split_xmage_prefix(rest: &str) -> Option<(String, String, String)> {
    let trimmed = rest.trim();
    let bracketed = trimmed.strip_prefix('[')?;
    let close = bracketed.find(']')?;
    let inside = &bracketed[..close];
    let after = bracketed[close + 1..].trim();
    if after.is_empty() {
        return None;
    }
    let (set, collector) = inside.split_once(':')?;
    let set = set.trim();
    let collector = collector.trim();
    if !valid_set_code(set) || collector.is_empty() {
        return None;
    }
    if !collector
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '*' || c == '+')
    {
        return None;
    }
    Some((
        set.to_ascii_lowercase(),
        collector.to_string(),
        after.to_string(),
    ))
}

fn split_extended(name_and_rest: &str) -> (String, Option<String>, Option<String>, bool) {
    let mut name = name_and_rest.trim().to_string();
    let mut set_code = None;
    let mut collector = None;
    // Forge exports use `Name|SET` (optionally `Name|SET|COLLECTOR`).
    if name.contains('|') {
        let parts: Vec<&str> = name.split('|').map(str::trim).collect();
        if parts.len() >= 2 && !parts[0].is_empty() && valid_set_code(parts[1]) {
            let set = parts[1].to_ascii_lowercase();
            let coll = parts
                .get(2)
                .filter(|c| {
                    !c.is_empty()
                        && c.chars()
                            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '*' || ch == '+')
                })
                .map(|c| c.to_string());
            return (normalize_name(parts[0]), Some(set), coll, false);
        }
    }
    if let Some(open) = name.rfind('(') {
        if let Some(close_rel) = name[open + 1..].find(')') {
            let close = open + 1 + close_rel;
            let inside = name[open + 1..close].trim();
            let after = name[close + 1..].trim();
            let after_tokens: Vec<&str> = after.split_whitespace().collect();
            if valid_set_code(inside) && after_tokens.len() == 1 {
                let coll = after_tokens[0];
                if !coll.is_empty()
                    && coll
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '*' || c == '+')
                {
                    let before = name[..open].trim();
                    if !before.is_empty() {
                        set_code = Some(inside.to_ascii_lowercase());
                        collector = Some(coll.to_string());
                        name = before.to_string();
                    }
                }
            }
        }
    }
    let mut foil = false;
    if let Some(last) = name.split_whitespace().last() {
        let lower = last.to_ascii_lowercase();
        if lower == "*f*" || lower == "(foil)" || lower == "[foil]" {
            foil = true;
            name = name[..name.len() - last.len()].trim_end().to_string();
        }
    }
    (normalize_name(&name), set_code, collector, foil)
}

fn parse_playset_line(line: &str) -> Option<(i64, String, Option<String>, Option<String>, bool)> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let first_end = trimmed
        .find(char::is_whitespace)
        .unwrap_or(trimmed.len());
    let first = &trimmed[..first_end];
    let (qty, rest) = if let Some(q) = parse_qty_token(first) {
        let rest = trimmed[first_end..].trim();
        if rest.is_empty() {
            return None;
        }
        (q, rest)
    } else {
        // inverted: `Lightning Bolt 4` (last token is quantity)
        let last_start = trimmed
            .rfind(char::is_whitespace)
            .map(|i| i + 1)
            .unwrap_or(0);
        let last = &trimmed[last_start..];
        let q = parse_qty_token(last)?;
        let rest = trimmed[..last_start].trim();
        if rest.is_empty() {
            return None;
        }
        (q, rest)
    };
    if qty <= 0 || qty > 999 {
        return Some((qty, String::new(), None, None, false));
    }
    // XMage exports put the printing before the name: `4 [M10:146] Lightning Bolt`.
    if let Some((set_code, collector, card_name)) = split_xmage_prefix(rest) {
        return Some((qty, normalize_name(&card_name), Some(set_code), Some(collector), false));
    }
    let (name, set_code, collector, foil) = split_extended(rest);
    Some((qty, name, set_code, collector, foil))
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

fn arena_display_name(name: &str) -> String {
    if name.contains(" // ") {
        name.replace(" // ", " /// ")
    } else {
        name.to_string()
    }
}

fn parsed_decklist_text(parsed: &ParsedDeck, extended: bool) -> String {
    let line = |e: &CardEntry| -> String {
        let name = arena_display_name(&e.name);
        if extended {
            if let (Some(set), Some(coll)) = (&e.set_code, &e.collector_number) {
                format!("{} {} ({}) {}", e.quantity, name, set.to_ascii_uppercase(), coll)
            } else {
                format!("{} {}", e.quantity, name)
            }
        } else {
            format!("{} {}", e.quantity, name)
        }
    };
    let mut lines: Vec<String> = Vec::new();
    if !parsed.commander.is_empty() {
        lines.push("Commander".to_string());
        lines.extend(parsed.commander.iter().map(line));
        lines.push(String::new());
    }
    if !parsed.companion.is_empty() {
        lines.push("Companion".to_string());
        lines.extend(parsed.companion.iter().map(line));
        lines.push(String::new());
    }
    lines.push("Deck".to_string());
    lines.extend(parsed.mainboard.iter().map(line));
    if !parsed.sideboard.is_empty() {
        lines.push(String::new());
        lines.push("Sideboard".to_string());
        lines.extend(parsed.sideboard.iter().map(line));
    }
    lines.join("\n")
}

pub fn decklist_id_from_sha(sha: &str) -> String {
    let s: String = sha.chars().take(32).collect();
    if s.len() < 32 {
        return s;
    }
    format!(
        "{}-{}-{}-{}-{}",
        &s[0..8],
        &s[8..12],
        &s[12..16],
        &s[16..20],
        &s[20..32]
    )
}

fn finalize_parsed(
    metadata: DeckMetadata,
    mut mainboard: Vec<CardEntry>,
    mut sideboard: Vec<CardEntry>,
    mut commander: Vec<CardEntry>,
    mut companion: Vec<CardEntry>,
) -> Result<ParsedDeck> {
    mainboard = merge_entries(mainboard);
    sideboard = merge_entries(sideboard);
    commander = merge_entries(commander);
    companion = merge_entries(companion);
    if mainboard.is_empty() && sideboard.is_empty() && commander.is_empty() && companion.is_empty() {
        return Err(port_err("bad_decklist", "decklist contains no cards"));
    }
    let sum = |entries: &[CardEntry]| -> i64 { entries.iter().map(|e| e.quantity).sum() };
    let counts = Counts {
        mainboard: sum(&mainboard),
        sideboard: sum(&sideboard),
        commander: sum(&commander),
        companion: sum(&companion),
        total: sum(&mainboard) + sum(&sideboard) + sum(&commander) + sum(&companion),
    };
    let mut parsed = ParsedDeck {
        metadata,
        mainboard,
        sideboard,
        commander,
        companion,
        counts,
        regular_sha256: String::new(),
        extended_sha256: String::new(),
        decklist_id: String::new(),
        decklist_extended_id: String::new(),
    };
    let regular = parsed_decklist_text(&parsed, false);
    let extended = parsed_decklist_text(&parsed, true);
    parsed.regular_sha256 = sha256_hex(regular.as_bytes());
    parsed.extended_sha256 = sha256_hex(extended.as_bytes());
    parsed.decklist_id = decklist_id_from_sha(&parsed.regular_sha256);
    parsed.decklist_extended_id = decklist_id_from_sha(&parsed.extended_sha256);
    Ok(parsed)
}

#[derive(Default)]
struct SectionState {
    metadata: DeckMetadata,
    mainboard: Vec<CardEntry>,
    sideboard: Vec<CardEntry>,
    commander: Vec<CardEntry>,
    companion: Vec<CardEntry>,
    current: Option<&'static str>,
    in_about: bool,
    has_any: bool,
}

impl SectionState {
    fn reset(&mut self) {
        *self = SectionState::default();
    }
    fn has_cards(&self) -> bool {
        !self.mainboard.is_empty()
            || !self.sideboard.is_empty()
            || !self.commander.is_empty()
            || !self.companion.is_empty()
    }
    fn main_count(&self) -> i64 {
        self.mainboard.iter().map(|e| e.quantity).sum()
    }
    fn finish(&mut self) -> Option<Result<ParsedDeck>> {
        if !self.has_cards() {
            return None;
        }
        let meta = std::mem::take(&mut self.metadata);
        let main = std::mem::take(&mut self.mainboard);
        let side = std::mem::take(&mut self.sideboard);
        let cmd = std::mem::take(&mut self.commander);
        let comp = std::mem::take(&mut self.companion);
        let current = self.current;
        let in_about = self.in_about;
        let has_any = self.has_any;
        self.current = current;
        self.in_about = in_about;
        self.has_any = has_any;
        let result = finalize_parsed(meta, main, side, cmd, comp);
        self.reset();
        Some(result)
    }
}

/// Parse one or more Arena/MTGO decklists. Supports About/Name metadata,
/// Deck/Main/Sideboard/Commander/Companion headers (English + multilingual),
/// regular/extended/inverted playset lines, `SB:` prefixes, comments and
/// duplicate-line quantity merging.
pub fn parse_decklists(raw: &str) -> Result<Vec<ParsedDeck>> {
    let mut decks: Vec<ParsedDeck> = Vec::new();
    let mut state = SectionState::default();

    for (idx, raw_line) in raw.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('#') || trimmed.starts_with("//") || trimmed.starts_with(';') {
            continue;
        }
        if let Some(kind) = section_kind(trimmed) {
            match kind {
                "about" => {
                    if state.has_cards() {
                        if let Some(res) = state.finish() {
                            decks.push(res?);
                        }
                    }
                    state.in_about = true;
                    state.current = Some("about");
                }
                "main" => {
                    if state.main_count() >= 6 {
                        if let Some(res) = state.finish() {
                            decks.push(res?);
                        }
                    }
                    state.in_about = false;
                    state.current = Some("main");
                }
                "side" => {
                    state.in_about = false;
                    state.current = Some("side");
                }
                "commander" => {
                    state.in_about = false;
                    state.current = Some("commander");
                }
                "companion" => {
                    state.in_about = false;
                    state.current = Some("companion");
                }
                "metadata" => {
                    // Forge `[metadata]` block: header keys are handled below.
                    state.in_about = false;
                    state.current = None;
                }
                _ => {}
            }
            continue;
        }
        // Forge `Name=...` / XMage `NAME:...` metadata headers.
        if let Some((field, value)) = metadata_header(trimmed) {
            apply_metadata(&mut state.metadata, field, value);
            continue;
        }
        if state.in_about {
            let lower = trimmed.to_ascii_lowercase();
            if lower.starts_with("name ") || lower.starts_with("name:") {
                let value = trimmed[5..].trim().to_string();
                if !value.is_empty() {
                    state.metadata.name = Some(value);
                }
                continue;
            }
        }
        // SB: prefix (line-level sideboard marker)
        let mut effective = trimmed;
        let mut line_section: Option<&'static str> = None;
        if effective
            .get(..3)
            .map(|p| p.eq_ignore_ascii_case("sb:"))
            .unwrap_or(false)
        {
            effective = effective[3..].trim();
            line_section = Some("side");
        }
        if effective.is_empty() {
            continue;
        }
        let parsed_line = parse_playset_line(effective).ok_or_else(|| {
            port_err(
                "bad_decklist",
                format!("line {line_no}: cannot parse decklist line '{trimmed}'"),
            )
        })?;
        let (quantity, name, set_code, collector_number, foil) = parsed_line;
        if quantity <= 0 || quantity > 999 {
            return Err(port_err(
                "bad_decklist",
                format!("line {line_no}: invalid quantity {quantity}"),
            ));
        }
        if name.is_empty() {
            return Err(port_err(
                "bad_decklist",
                format!("line {line_no}: missing card name"),
            ));
        }
        let entry = CardEntry {
            quantity,
            name,
            set_code,
            collector_number,
            foil,
        };
        let section = line_section
            .or(state.current)
            .filter(|s| *s != "about")
            .unwrap_or("main");
        match section {
            "main" => state.mainboard.push(entry),
            "side" => state.sideboard.push(entry),
            "commander" => state.commander.push(entry),
            "companion" => state.companion.push(entry),
            _ => state.mainboard.push(entry),
        }
        state.has_any = true;
    }
    if let Some(res) = state.finish() {
        decks.push(res?);
    }
    if decks.is_empty() {
        return Err(port_err("bad_decklist", "decklist contains no cards"));
    }
    Ok(decks)
}

pub fn parse_decklist(raw: &str) -> Result<ParsedDeck> {
    let mut decks = parse_decklists(raw)?;
    Ok(decks.remove(0))
}

pub fn parse_decklists_value(raw: &str) -> Result<Value> {
    let decks = parse_decklists(raw)?;
    Ok(json!({
        "object": "parsed_decklists",
        "count": decks.len(),
        "decks": decks,
    }))
}

// ---------------------------------------------------------------------------
// Deck normalisation and derived data model
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct DeckOpts {
    pub name: Option<String>,
    pub author: Option<String>,
    pub format: Option<String>,
    pub archetype: Option<String>,
    pub theme: Option<String>,
    pub url: Option<String>,
    pub date: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NormalizedEntry {
    pub quantity: i64,
    pub name: String,
    pub set: String,
    pub collector_number: String,
    #[serde(default)]
    pub mana_cost: String,
    pub cmc: f64,
    #[serde(default)]
    pub type_line: String,
    #[serde(default)]
    pub rarity: String,
    #[serde(default)]
    pub color_identity: Vec<String>,
    #[serde(default)]
    pub is_basic_land: bool,
    #[serde(default)]
    pub foil: bool,
    #[serde(default)]
    pub card_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NormalizedDeck {
    #[serde(default = "normalized_object")]
    pub object: String,
    pub metadata: DeckMetadata,
    #[serde(default)]
    pub source: String,
    pub commander: Vec<NormalizedEntry>,
    pub companion: Vec<NormalizedEntry>,
    pub mainboard: Vec<NormalizedEntry>,
    pub sideboard: Vec<NormalizedEntry>,
    pub counts: Counts,
    pub mainboard_dict: BTreeMap<String, i64>,
    pub sideboard_dict: BTreeMap<String, i64>,
    pub commander_dict: BTreeMap<String, i64>,
    pub decklist: String,
    pub decklist_extended: String,
    pub decklist_sha256: String,
    pub decklist_extended_sha256: String,
    pub decklist_id: String,
    pub decklist_extended_id: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub color_identity: String,
    #[serde(default)]
    pub archetype: String,
    #[serde(default)]
    pub theme: Option<String>,
    #[serde(default)]
    pub avg_cmc: f64,
    #[serde(default)]
    pub sets: Vec<String>,
    #[serde(default)]
    pub type_counts: BTreeMap<String, i64>,
    #[serde(default)]
    pub rarity_counts: BTreeMap<String, i64>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

fn normalized_object() -> String {
    "normalized_deck".to_string()
}

fn is_basic_land(card: &Card) -> bool {
    let words: Vec<String> = card
        .type_line
        .to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();
    words.iter().any(|w| w == "basic") && words.iter().any(|w| w == "land")
}

fn entry_from_card(card: &Card, quantity: i64, foil: bool) -> NormalizedEntry {
    NormalizedEntry {
        quantity,
        name: card.name.clone(),
        set: card.set.clone(),
        collector_number: card.collector_number.clone(),
        mana_cost: card.mana_cost.clone(),
        cmc: card.cmc,
        type_line: card.type_line.clone(),
        rarity: card.rarity.clone(),
        color_identity: card.color_identity.clone(),
        is_basic_land: is_basic_land(card),
        foil,
        card_id: card.id.clone(),
    }
}

fn resolve_entries(entries: &[CardEntry], cards: &[Card]) -> Result<Vec<NormalizedEntry>> {
    let mut map: BTreeMap<String, NormalizedEntry> = BTreeMap::new();
    for entry in entries {
        let card = resolve_card(
            cards,
            &entry.name,
            entry.set_code.as_deref(),
            entry.collector_number.as_deref(),
            None,
            None,
        )?;
        let key = card.name.to_ascii_lowercase();
        if let Some(existing) = map.get_mut(&key) {
            existing.quantity += entry.quantity;
            existing.foil = existing.foil || entry.foil;
        } else {
            map.insert(key, entry_from_card(&card, entry.quantity, entry.foil));
        }
    }
    Ok(map.into_values().collect())
}

fn reduce_entry_copies(entries: &mut Vec<(String, i64)>, name: &str, amount: i64) -> i64 {
    let mut remaining = amount;
    for (n, qty) in entries.iter_mut() {
        if remaining == 0 {
            break;
        }
        if n.eq_ignore_ascii_case(name) && *qty > 0 {
            let take = (*qty).min(remaining);
            *qty -= take;
            remaining -= take;
        }
    }
    entries.retain(|(_, q)| *q > 0);
    amount - remaining
}

fn normalized_decklist_text(
    commander: &[NormalizedEntry],
    companion: &[NormalizedEntry],
    mainboard: &[NormalizedEntry],
    sideboard: &[NormalizedEntry],
    extended: bool,
) -> String {
    let line = |e: &NormalizedEntry| -> String {
        let name = arena_display_name(&e.name);
        if extended {
            format!(
                "{} {} ({}) {}",
                e.quantity,
                name,
                e.set.to_ascii_uppercase(),
                e.collector_number
            )
        } else {
            format!("{} {}", e.quantity, name)
        }
    };
    let mut lines: Vec<String> = Vec::new();
    if !commander.is_empty() {
        lines.push("Commander".to_string());
        lines.extend(commander.iter().map(line));
        lines.push(String::new());
    }
    if !companion.is_empty() {
        lines.push("Companion".to_string());
        lines.extend(companion.iter().map(line));
        lines.push(String::new());
    }
    lines.push("Deck".to_string());
    lines.extend(mainboard.iter().map(line));
    if !sideboard.is_empty() {
        lines.push(String::new());
        lines.push("Sideboard".to_string());
        lines.extend(sideboard.iter().map(line));
    }
    lines.join("\n")
}

fn first_face_name(name: &str) -> String {
    name.split(" // ")
        .next()
        .unwrap_or(name)
        .trim()
        .to_string()
}

fn color_sort_key(letter: &str) -> u8 {
    match letter.to_ascii_uppercase().as_str() {
        "W" => 0,
        "U" => 1,
        "B" => 2,
        "R" => 3,
        "G" => 4,
        _ => 9,
    }
}

fn color_string(letters: &[String]) -> String {
    let mut set: Vec<String> = letters
        .iter()
        .map(|l| l.trim().to_ascii_uppercase())
        .filter(|l| !l.is_empty())
        .collect();
    set.sort_by(|a, b| color_sort_key(a).cmp(&color_sort_key(b)).then_with(|| a.cmp(b)));
    set.dedup();
    set.join("")
}

fn has_type_word(type_line: &str, word: &str) -> bool {
    type_line
        .to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| w == word)
}

pub fn normalize_deck(
    parsed: &ParsedDeck,
    cards: &[Card],
    opts: &DeckOpts,
    source: &str,
) -> Result<NormalizedDeck> {
    let mut metadata = parsed.metadata.clone();
    for (slot, value) in [
        (&mut metadata.name, &opts.name),
        (&mut metadata.author, &opts.author),
        (&mut metadata.format, &opts.format),
        (&mut metadata.archetype, &opts.archetype),
        (&mut metadata.theme, &opts.theme),
        (&mut metadata.url, &opts.url),
        (&mut metadata.date, &opts.date),
    ] {
        if let Some(v) = value.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            *slot = Some(v.to_string());
        }
    }

    let mut warnings: Vec<String> = Vec::new();
    let mut commander = resolve_entries(&parsed.commander, cards)?;
    if commander.len() > 2 {
        return Err(port_err(
            "invalid_deck",
            format!("Too many commanders: {}", commander.len()),
        ));
    }
    for cmd in &commander {
        if cmd.quantity != 1 {
            return Err(port_err(
                "invalid_deck",
                format!("Commander must be a single card: '{}'", cmd.name),
            ));
        }
    }

    let mut raw_side = parsed.sideboard.clone();
    if !commander.is_empty() && !raw_side.is_empty() {
        warnings.push("Disregarding sideboard for a commander-enabled deck".to_string());
        raw_side.clear();
    }
    let mut mainboard = resolve_entries(&parsed.mainboard, cards)?;
    let mut sideboard = resolve_entries(&raw_side, cards)?;

    // A commander listed in Deck/Sideboard is removed once, as upstream does.
    for cmd in &commander {
        let (name, _) = (cmd.name.clone(), cmd.quantity);
        let mut main_pairs: Vec<(String, i64)> =
            mainboard.iter().map(|e| (e.name.clone(), e.quantity)).collect();
        if reduce_entry_copies(&mut main_pairs, &name, 1) > 0 {
            for e in mainboard.iter_mut() {
                if e.name.eq_ignore_ascii_case(&name) {
                    e.quantity -= 1;
                    break;
                }
            }
            mainboard.retain(|e| e.quantity > 0);
        }
        let mut side_pairs: Vec<(String, i64)> =
            sideboard.iter().map(|e| (e.name.clone(), e.quantity)).collect();
        if reduce_entry_copies(&mut side_pairs, &name, 1) > 0 {
            for e in sideboard.iter_mut() {
                if e.name.eq_ignore_ascii_case(&name) {
                    e.quantity -= 1;
                    break;
                }
            }
            sideboard.retain(|e| e.quantity > 0);
        }
    }

    let companion_entries = resolve_entries(&parsed.companion, cards)?;
    if companion_entries.len() > 1 {
        return Err(port_err("invalid_deck", "More than one companion card"));
    }
    let mut companion: Vec<NormalizedEntry> = Vec::new();
    if let Some(comp) = companion_entries.first() {
        let card = resolve_card(cards, &comp.name, None, None, None, None)?;
        if !card.is_companion {
            return Err(port_err(
                "invalid_deck",
                format!("Not a companion card: '{}'", comp.name),
            ));
        }
        if comp.quantity != 1 {
            return Err(port_err(
                "invalid_deck",
                format!("Companion must be a single card: '{}'", comp.name),
            ));
        }
        companion.push(comp.clone());
        if !sideboard
            .iter()
            .any(|e| e.name.eq_ignore_ascii_case(&comp.name))
        {
            sideboard.push(comp.clone());
            sideboard.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
        }
    }

    let mut side_total: i64 = sideboard.iter().map(|e| e.quantity).sum();
    if side_total > MAX_SIDEBOARD_SIZE {
        warnings.push(format!(
            "Oversized sideboard ({side_total}) cut down to regular size ({MAX_SIDEBOARD_SIZE})"
        ));
        let mut remaining = MAX_SIDEBOARD_SIZE;
        for entry in sideboard.iter_mut() {
            let keep = entry.quantity.min(remaining);
            entry.quantity = keep;
            remaining -= keep;
            if remaining <= 0 {
                break;
            }
        }
        sideboard.retain(|e| e.quantity > 0);
        side_total = sideboard.iter().map(|e| e.quantity).sum();
    }
    let _ = side_total;

    // Validate playsets: basic lands unlimited; commander decks singleton;
    // combined main+sideboard counts must respect the same cap.
    let max_playset = if commander.is_empty() { 4 } else { 1 };
    let mut combined: BTreeMap<String, (i64, bool)> = BTreeMap::new();
    let mut add_combined = |entries: &[NormalizedEntry]| -> Result<()> {
        for entry in entries {
            if !entry.is_basic_land {
                let slot = combined
                    .entry(entry.name.to_ascii_lowercase())
                    .or_insert((0, false));
                slot.0 += entry.quantity;
                slot.1 = entry.is_basic_land;
            }
        }
        Ok(())
    };
    for entry in mainboard.iter().chain(sideboard.iter()).chain(commander.iter()) {
        if entry.is_basic_land {
            continue;
        }
        let cap = if commander
            .iter()
            .any(|c| c.name.eq_ignore_ascii_case(&entry.name))
        {
            1
        } else {
            max_playset
        };
        if entry.quantity > cap {
            return Err(port_err(
                "invalid_deck",
                format!(
                    "Too many occurrences of '{}': {} > {}",
                    entry.name, entry.quantity, cap
                ),
            ));
        }
    }
    add_combined(&mainboard)?;
    add_combined(&sideboard)?;
    add_combined(&commander)?;
    for (name, (qty, basic)) in &combined {
        if *basic {
            continue;
        }
        let cap = if commander
            .iter()
            .any(|c| c.name.to_ascii_lowercase() == *name)
        {
            1
        } else {
            max_playset
        };
        if *qty > cap {
            let display = mainboard
                .iter()
                .chain(sideboard.iter())
                .chain(commander.iter())
                .find(|e| e.name.to_ascii_lowercase() == *name)
                .map(|e| e.name.clone())
                .unwrap_or_else(|| name.clone());
            return Err(port_err(
                "invalid_deck",
                format!("Too many occurrences of '{display}': {qty} > {cap}"),
            ));
        }
    }

    let main_total: i64 = mainboard.iter().map(|e| e.quantity).sum();
    let commander_total: i64 = commander.iter().map(|e| e.quantity).sum();
    if main_total + commander_total < MIN_MAINDECK_SIZE {
        return Err(port_err(
            "invalid_deck",
            format!(
                "Invalid deck size: {} < {}",
                main_total + commander_total,
                MIN_MAINDECK_SIZE
            ),
        ));
    }

    // Sort sections by lowercase name (BTreeMap-based resolve already sorted).
    mainboard.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    sideboard.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    commander.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));

    let decklist = normalized_decklist_text(&commander, &companion, &mainboard, &sideboard, false);
    let decklist_extended =
        normalized_decklist_text(&commander, &companion, &mainboard, &sideboard, true);
    let decklist_sha256 = sha256_hex(decklist.as_bytes());
    let decklist_extended_sha256 = sha256_hex(decklist_extended.as_bytes());
    let decklist_id = decklist_id_from_sha(&decklist_sha256);
    let decklist_extended_id = decklist_id_from_sha(&decklist_extended_sha256);

    let sum = |entries: &[NormalizedEntry]| -> i64 { entries.iter().map(|e| e.quantity).sum() };
    let counts = Counts {
        mainboard: sum(&mainboard),
        sideboard: sum(&sideboard),
        commander: sum(&commander),
        companion: sum(&companion),
        total: sum(&mainboard) + sum(&sideboard) + sum(&commander) + sum(&companion),
    };

    let dict_for = |entries: &[NormalizedEntry]| -> BTreeMap<String, i64> {
        let mut map = BTreeMap::new();
        for e in entries {
            *map.entry(e.name.clone()).or_insert(0) += e.quantity;
        }
        map
    };

    // Stats over commanders + mainboard + sideboard (companion is in sideboard if
    // it was not already there; upstream self.cards also includes it once).
    let all_entries: Vec<&NormalizedEntry> = commander
        .iter()
        .chain(mainboard.iter())
        .chain(sideboard.iter())
        .collect();
    let mut color_letters: Vec<String> = Vec::new();
    let mut identity_letters: Vec<String> = Vec::new();
    let mut cmc_sum = 0.0f64;
    let mut cmc_count = 0i64;
    let mut type_counts: BTreeMap<String, i64> = [
        "artifacts",
        "battles",
        "creatures",
        "enchantments",
        "instants",
        "lands",
        "planeswalkers",
        "sorceries",
        "other",
    ]
    .iter()
    .map(|k| (k.to_string(), 0i64))
    .collect();
    let mut rarity_counts: BTreeMap<String, i64> = ["common", "uncommon", "rare", "mythic", "special"]
        .iter()
        .map(|k| (k.to_string(), 0i64))
        .collect();
    let mut sets: Vec<String> = Vec::new();
    let mut card_names: Vec<String> = Vec::new();
    let mut creature_copies = 0i64;

    for entry in &all_entries {
        let card = resolve_card(cards, &entry.name, None, None, None, None)?;
        // use normalized entry card_id to resolve exact printing is not needed for stats
        let _ = &entry.card_id;
        color_letters.extend(card.colors.iter().cloned());
        identity_letters.extend(card.color_identity.iter().cloned());
        if card.cmc > 0.0 {
            cmc_sum += card.cmc * entry.quantity as f64;
            cmc_count += entry.quantity;
        }
        let mut matched = false;
        for (key, word) in [
            ("artifacts", "artifact"),
            ("battles", "battle"),
            ("creatures", "creature"),
            ("enchantments", "enchantment"),
            ("instants", "instant"),
            ("lands", "land"),
            ("planeswalkers", "planeswalker"),
            ("sorceries", "sorcery"),
        ] {
            if has_type_word(&card.type_line, word) {
                *type_counts.entry(key.to_string()).or_insert(0) += entry.quantity;
                matched = true;
                if word == "creature" {
                    creature_copies += entry.quantity;
                }
            }
        }
        if !matched {
            *type_counts.entry("other".to_string()).or_insert(0) += entry.quantity;
        }
        let rarity = if card.rarity.trim().is_empty() {
            "special".to_string()
        } else {
            card.rarity.to_ascii_lowercase()
        };
        *rarity_counts.entry(rarity).or_insert(0) += entry.quantity;
        if !entry.is_basic_land && !card.set.trim().is_empty() {
            sets.push(card.set.to_ascii_uppercase());
        }
        card_names.push(card.name.clone());
    }
    sets.sort();
    sets.dedup();
    let avg_cmc = if cmc_count > 0 {
        cmc_sum / cmc_count as f64
    } else {
        0.0
    };

    let theme = metadata.theme.clone().or_else(|| {
        metadata.name.as_ref().and_then(|name| {
            name.split_whitespace().find_map(|word| {
                let lower = word.to_ascii_lowercase();
                if ["white", "blue", "black", "red", "green"].contains(&lower.as_str()) {
                    return None;
                }
                THEMES
                    .iter()
                    .find(|t| t.eq_ignore_ascii_case(word))
                    .map(|t| t.to_string())
            })
        })
    });

    let mut archetype = metadata
        .archetype
        .as_ref()
        .map(|a| a.trim().to_ascii_lowercase())
        .filter(|a| ["aggro", "midrange", "control", "combo", "tempo", "ramp"].contains(&a.as_str()))
        .unwrap_or_default();
    if archetype.is_empty() {
        let name_parts: Vec<String> = metadata
            .name
            .as_deref()
            .map(|n| {
                n.split_whitespace()
                    .map(|p| p.trim_matches(|c: char| !c.is_alphanumeric()).to_string())
                    .filter(|p| !p.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        for candidate in ["aggro", "midrange", "control", "combo", "tempo", "ramp"] {
            if name_parts
                .iter()
                .any(|p| p.eq_ignore_ascii_case(candidate))
            {
                archetype = candidate.to_string();
                break;
            }
        }
        if archetype.is_empty() {
            let themed = name_parts
                .iter()
                .any(|p| THEMES.iter().any(|t| t.eq_ignore_ascii_case(p)));
            if !themed {
                let card_part_tokens: Vec<String> = card_names
                    .iter()
                    .flat_map(|n| {
                        n.split(|c: char| !c.is_alphanumeric())
                            .map(|w| w.to_ascii_lowercase())
                            .collect::<Vec<_>>()
                    })
                    .collect();
                if let Some(part) = name_parts.iter().find(|p| {
                    let lower = p.to_ascii_lowercase();
                    card_part_tokens.iter().any(|tok| *tok == lower)
                }) {
                    let is_commander_part = commander.iter().any(|c| {
                        c.name
                            .split(|ch: char| !ch.is_alphanumeric())
                            .any(|w| w.eq_ignore_ascii_case(part))
                    });
                    if !is_commander_part {
                        archetype = "combo".to_string();
                    }
                }
            }
        }
        if archetype.is_empty() {
            archetype = if avg_cmc < MIN_AGGRO_CMC {
                "aggro".to_string()
            } else if creature_copies < MAX_CONTROL_CREATURES_COUNT {
                "control".to_string()
            } else {
                "midrange".to_string()
            };
        }
    }

    let mainboard_dict = dict_for(&mainboard);
    let sideboard_dict = dict_for(&sideboard);
    let commander_dict = dict_for(&commander);
    Ok(NormalizedDeck {
        object: normalized_object(),
        metadata,
        source: source.to_string(),
        commander,
        companion,
        mainboard,
        sideboard,
        counts,
        mainboard_dict,
        sideboard_dict,
        commander_dict,
        decklist,
        decklist_extended,
        decklist_sha256,
        decklist_extended_sha256,
        decklist_id,
        decklist_extended_id,
        color: color_string(&color_letters),
        color_identity: color_string(&identity_letters),
        archetype,
        theme,
        avg_cmc,
        sets,
        type_counts,
        rarity_counts,
        warnings,
    })
}

// ---------------------------------------------------------------------------
// Normalised exports (arena/regular, arena-extended, json, forge, xmage)
// ---------------------------------------------------------------------------

pub const EXPORT_FORMATS: &[&str] = &["arena", "arena-extended", "json", "forge", "xmage"];

pub fn export_formats_json() -> Value {
    json!({"object": "export_formats", "formats": EXPORT_FORMATS})
}

fn export_extension(format: &str) -> &'static str {
    match format {
        "forge" | "xmage" => "dck",
        "json" => "json",
        _ => "txt",
    }
}

fn sanitize_filename_part(input: &str) -> String {
    let mut out = String::new();
    let mut prev_sep = false;
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '.' {
            out.push(ch);
            prev_sep = false;
        } else if ch.is_whitespace()
            || matches!(ch, '_' | '(' | ')' | ',' | '\'' | ':' | '/' | '&' | '+' | '[' | ']')
        {
            if !prev_sep && !out.is_empty() {
                out.push('_');
                prev_sep = true;
            }
        }
    }
    while out.ends_with('_') || out.ends_with('.') {
        out.pop();
    }
    let trimmed = out.trim_matches('_').to_string();
    if trimmed.len() > 80 {
        trimmed[..80].trim_end_matches('_').to_string()
    } else {
        trimmed
    }
}

/// Autogenerated descriptive export filename based on deck metadata, e.g.
/// `modern__cleanroom-fixture_P32_Cleanroom_Mono-Red.dck`. Mirrors the
/// upstream release dumps that ship decodeable, metadata-derived names.
pub fn descriptive_export_filename(
    format: &str,
    date: Option<&str>,
    author: Option<&str>,
    name: Option<&str>,
) -> String {
    let fmt = format.trim().to_ascii_lowercase();
    let fmt_part = sanitize_filename_part(&fmt);
    let mut head = if fmt_part.is_empty() {
        "deck".to_string()
    } else {
        fmt_part
    };
    if let Some(date) = date.map(sanitize_filename_part).filter(|s| !s.is_empty()) {
        head.push('_');
        head.push_str(&date);
    }
    let mut tail: Vec<String> = Vec::new();
    for value in [author, name] {
        if let Some(part) = value.map(sanitize_filename_part).filter(|s| !s.is_empty()) {
            tail.push(part);
        }
    }
    if !tail.is_empty() {
        head.push_str("__");
        head.push_str(&tail.join("_"));
    }
    format!("{head}.{}", export_extension(&fmt))
}

fn forge_line(entry: &NormalizedEntry) -> String {
    format!(
        "{} {}|{}",
        entry.quantity,
        first_face_name(&entry.name),
        entry.set.to_ascii_uppercase()
    )
}

fn xmage_line(entry: &NormalizedEntry, sideboard: bool) -> String {
    if sideboard {
        format!(
            "SB: {} [{}:{}] {}",
            entry.quantity,
            entry.set.to_ascii_uppercase(),
            entry.collector_number,
            first_face_name(&entry.name)
        )
    } else {
        format!(
            "{} [{}:{}] {}",
            entry.quantity,
            entry.set.to_ascii_uppercase(),
            entry.collector_number,
            first_face_name(&entry.name)
        )
    }
}

pub fn export_deck_text(deck: &NormalizedDeck, format: &str) -> Result<String> {
    match format.trim().to_ascii_lowercase().as_str() {
        "arena" | "regular" => Ok(deck.decklist.clone()),
        "arena-extended" | "extended" => Ok(deck.decklist_extended.clone()),
        "json" => {
            let value = json!({
                "metadata": deck.metadata,
                "decklist": deck.decklist_extended,
                "decklist_id": deck.decklist_id,
                "decklist_extended_id": deck.decklist_extended_id,
            });
            serde_json::to_string_pretty(&value).map_err(Into::into)
        }
        "forge" => {
            let name = deck
                .metadata
                .name
                .clone()
                .unwrap_or_else(|| "Untitled".to_string());
            let mut lines = vec!["[metadata]".to_string(), format!("Name={name}")];
            if let Some(fmt) = deck.metadata.format.as_deref().filter(|s| !s.trim().is_empty()) {
                lines.push(format!("Format={fmt}"));
            }
            if let Some(author) = deck.metadata.author.as_deref().filter(|s| !s.trim().is_empty()) {
                lines.push(format!("Author={author}"));
            }
            if let Some(date) = deck.metadata.date.as_deref().filter(|s| !s.trim().is_empty()) {
                lines.push(format!("Date={date}"));
            }
            if !deck.source.trim().is_empty() {
                lines.push(format!("Source={}", deck.source));
            }
            if let Some(url) = deck.metadata.url.as_deref().filter(|s| !s.trim().is_empty()) {
                lines.push(format!("URL={url}"));
            }
            if !deck.commander.is_empty() {
                lines.push("[Commander]".to_string());
                lines.extend(deck.commander.iter().map(forge_line));
            }
            lines.push("[Main]".to_string());
            lines.extend(deck.mainboard.iter().map(forge_line));
            if !deck.sideboard.is_empty() {
                lines.push("[Sideboard]".to_string());
                lines.extend(deck.sideboard.iter().map(forge_line));
            }
            Ok(lines.join("\n"))
        }
        "xmage" => {
            let name = deck
                .metadata
                .name
                .clone()
                .unwrap_or_else(|| "Untitled".to_string());
            let mut lines = vec![format!("NAME:{name}")];
            if let Some(fmt) = deck.metadata.format.as_deref().filter(|s| !s.trim().is_empty()) {
                lines.push(format!("FORMAT:{fmt}"));
            }
            if let Some(author) = deck.metadata.author.as_deref().filter(|s| !s.trim().is_empty()) {
                lines.push(format!("AUTHOR:{author}"));
            }
            if let Some(date) = deck.metadata.date.as_deref().filter(|s| !s.trim().is_empty()) {
                lines.push(format!("DATE:{date}"));
            }
            if !deck.source.trim().is_empty() {
                lines.push(format!("SOURCE:{}", deck.source));
            }
            if let Some(url) = deck.metadata.url.as_deref().filter(|s| !s.trim().is_empty()) {
                lines.push(format!("URL:{url}"));
            }
            lines.extend(deck.mainboard.iter().map(|e| xmage_line(e, false)));
            if !deck.commander.is_empty() {
                lines.extend(deck.commander.iter().map(|e| xmage_line(e, true)));
            } else {
                lines.extend(deck.sideboard.iter().map(|e| xmage_line(e, true)));
            }
            Ok(lines.join("\n"))
        }
        other => Err(port_err(
            "bad_query",
            format!(
                "unknown export format '{other}'; expected one of {}",
                EXPORT_FORMATS.join(", ")
            ),
        )),
    }
}

// ---------------------------------------------------------------------------
// Source modes
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct SourceAllowedSeed {
    name: String,
    reason: String,
}

#[derive(Debug, Deserialize)]
struct SourceDisabledSeed {
    name: String,
    reason: String,
}

#[derive(Debug, Deserialize)]
struct SourcesSeed {
    allowed: Vec<SourceAllowedSeed>,
    disabled: Vec<SourceDisabledSeed>,
}

pub(crate) fn source_seed() -> Result<SourcesSeed> {
    serde_json::from_str(FIXTURE_SOURCES).context("parse fixture sources")
}

pub fn source_policy_lists() -> Result<(Vec<(String, String)>, Vec<(String, String)>)> {
    let seed = source_seed()?;
    Ok((
        seed.allowed
            .into_iter()
            .map(|s| (s.name.to_ascii_lowercase(), s.reason))
            .collect(),
        seed.disabled
            .into_iter()
            .map(|s| (s.name.to_ascii_lowercase(), s.reason))
            .collect(),
    ))
}

/// Validate an explicit source mode against the persisted source registry.
pub fn validate_source_name(source: Option<&str>) -> Result<String> {
    let raw = source
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            port_err(
                "source_required",
                "explicit --source is required (user-supplied, permitted-fixture or permitted-snapshot)",
            )
        })?;
    let name = raw.trim_end_matches('/').to_ascii_lowercase();
    let (allowed, disabled) = source_policy_lists()?;
    if let Some((canonical, _)) = allowed.iter().find(|(n, _)| *n == name) {
        return Ok(canonical.clone());
    }
    if let Some((_, reason)) = disabled.iter().find(|(n, _)| *n == name) {
        return Err(port_err(
            "source_disabled",
            format!("source '{name}' is disabled: {reason}"),
        ));
    }
    Err(port_err(
        "unknown_source",
        format!(
            "unknown source '{name}'; expected one of {}",
            allowed
                .iter()
                .map(|(n, _)| n.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    ))
}

// ---------------------------------------------------------------------------
// SQLite-backed application
// ---------------------------------------------------------------------------

fn table_count(conn: &Connection, table: &str) -> Result<i64> {
    let sql = match table {
        "sources" => "SELECT COUNT(*) FROM sources",
        "meta" => "SELECT COUNT(*) FROM meta",
        "card_snapshots" => "SELECT COUNT(*) FROM card_snapshots",
        "cards" => "SELECT COUNT(*) FROM cards",
        "decklists" => "SELECT COUNT(*) FROM decklists",
        "decks" => "SELECT COUNT(*) FROM decks",
        "imports" => "SELECT COUNT(*) FROM imports",
        _ => return Err(port_err("internal_error", format!("unknown table {table}"))),
    };
    Ok(conn.query_row(sql, [], |r| r.get(0))?)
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

pub struct App {
    pub conn: Connection,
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
            let seed = source_seed()?;
            for s in &seed.allowed {
                self.conn.execute(
                    "INSERT INTO sources(name, enabled, reason) VALUES (?1, 1, ?2)",
                    params![s.name.to_ascii_lowercase(), s.reason],
                )?;
            }
            for s in &seed.disabled {
                self.conn.execute(
                    "INSERT INTO sources(name, enabled, reason) VALUES (?1, 0, ?2)",
                    params![s.name.to_ascii_lowercase(), s.reason],
                )?;
            }
            self.record_embedded("fixtures/sources.json", FIXTURE_SOURCES)?;
        }
        if table_count(&self.conn, "card_snapshots")? == 0 {
            let (cards, skipped) = parse_cards_json(FIXTURE_CARDS)?;
            let _ = skipped;
            let sha = sha256_hex(FIXTURE_CARDS.as_bytes());
            self.conn.execute(
                "INSERT INTO card_snapshots(version, source, sha256, card_count, raw_json) VALUES (?1, ?2, ?3, ?4, ?5)",
                params!["embedded-fixture-1", "permitted-fixture", sha, cards.len() as i64, FIXTURE_CARDS],
            )?;
            let snapshot_id = self.conn.last_insert_rowid();
            self.replace_cards(snapshot_id, &cards)?;
            self.set_meta("active_snapshot_id", &snapshot_id.to_string())?;
            self.record_embedded("fixtures/cards.json", FIXTURE_CARDS)?;
        }
        if table_count(&self.conn, "decks")? == 0 {
            let opts = DeckOpts {
                format: Some("modern".to_string()),
                author: Some("cleanroom-fixture".to_string()),
                ..Default::default()
            };
            self.seed_deck("fixtures/deck-arena.txt", FIXTURE_DECK, "permitted-fixture", opts)?;
            let opts = DeckOpts {
                format: Some("commander".to_string()),
                author: Some("cleanroom-fixture".to_string()),
                ..Default::default()
            };
            self.seed_deck(
                "fixtures/deck-commander.txt",
                FIXTURE_COMMANDER,
                "permitted-fixture",
                opts,
            )?;
        }
        Ok(())
    }

    fn seed_deck(
        &mut self,
        fixture_name: &str,
        raw: &str,
        source: &str,
        opts: DeckOpts,
    ) -> Result<()> {
        let parsed = parse_decklist(raw)?;
        let cards = self.load_cards()?;
        let normalized = normalize_deck(&parsed, &cards, &opts, source)?;
        let sha = sha256_hex(raw.as_bytes());
        self.store_normalized_deck(raw, &sha, source, &normalized, None, Some(fixture_name))?;
        Ok(())
    }

    fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO meta(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    fn replace_cards(&self, snapshot_id: i64, cards: &[Card]) -> Result<()> {
        self.conn.execute("DELETE FROM cards", [])?;
        for card in cards {
            let json = serde_json::to_string(card)?;
            self.conn.execute(
                "INSERT OR REPLACE INTO cards(snapshot_id, scryfall_id, oracle_id, name, name_lower, set_code, collector_number, released_at, card_json) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                params![
                    snapshot_id,
                    card.id,
                    card.oracle_id,
                    card.name,
                    card.name.to_ascii_lowercase(),
                    card.set.to_ascii_lowercase(),
                    card.collector_number,
                    card.released_at,
                    json
                ],
            )?;
        }
        Ok(())
    }

    fn active_snapshot_id(&self) -> Result<Option<i64>> {
        let val: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'active_snapshot_id'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(v) = val {
            if let Ok(id) = v.parse::<i64>() {
                return Ok(Some(id));
            }
        }
        let id: Option<i64> = self
            .conn
            .query_row("SELECT id FROM card_snapshots ORDER BY id DESC LIMIT 1", [], |r| {
                r.get(0)
            })
            .optional()?;
        Ok(id)
    }

    pub fn load_cards(&self) -> Result<Vec<Card>> {
        let Some(snapshot_id) = self.active_snapshot_id()? else {
            return Ok(Vec::new());
        };
        let mut stmt = self.conn.prepare(
            "SELECT card_json FROM cards WHERE snapshot_id = ?1 ORDER BY name_lower ASC, released_at DESC, id ASC",
        )?;
        let rows = stmt.query_map([snapshot_id], |r| r.get::<_, String>(0))?;
        let mut cards = Vec::new();
        for row in rows {
            let raw = row?;
            let card: Card = serde_json::from_str(&raw)
                .map_err(|e| port_err("internal_error", format!("bad stored card: {e}")))?;
            cards.push(card);
        }
        Ok(cards)
    }

    pub fn ensure_source(&self, source: Option<&str>) -> Result<String> {
        let raw = source
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                port_err(
                    "source_required",
                    "explicit --source is required (user-supplied, permitted-fixture or permitted-snapshot)",
                )
            })?;
        let name = raw.trim_end_matches('/').to_ascii_lowercase();
        let row: Option<(i64, String)> = self
            .conn
            .query_row(
                "SELECT enabled, reason FROM sources WHERE name = ?1",
                [&name],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        match row {
            Some((1, _)) => Ok(name),
            Some((_, reason)) => Err(port_err(
                "source_disabled",
                format!("source '{name}' is disabled: {reason}"),
            )),
            None => {
                let (allowed, _) = source_policy_lists()?;
                Err(port_err(
                    "unknown_source",
                    format!(
                        "unknown source '{name}'; expected one of {}",
                        allowed
                            .iter()
                            .map(|(n, _)| n.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                ))
            }
        }
    }

    fn sources_value(&self) -> Result<Value> {
        let mut stmt = self
            .conn
            .prepare("SELECT name, enabled, reason FROM sources ORDER BY enabled DESC, name ASC")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        let mut allowed = Vec::new();
        let mut disabled = Vec::new();
        for row in rows {
            let (name, enabled, reason) = row?;
            let item = json!({"name": name, "reason": reason});
            if enabled == 1 {
                allowed.push(item);
            } else {
                disabled.push(item);
            }
        }
        Ok(json!({
            "object": "sources",
            "allowed": allowed,
            "disabled": disabled,
            "allowed_count": allowed.len(),
            "disabled_count": disabled.len(),
            "policy": "no scraping, no YouTube fetch, no default network request; disabled sources are refused by name",
        }))
    }

    pub fn sources_summary(&self) -> Result<Value> {
        self.sources_value()
    }

    fn snapshot_sha_exists(&self, sha: &str) -> Result<bool> {
        let n: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM card_snapshots WHERE sha256 = ?1",
                [sha],
                |r| r.get(0),
            )?;
        Ok(n > 0)
    }

    fn deck_sha_exists(&self, sha: &str) -> Result<bool> {
        let n: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM decks WHERE source_sha256 = ?1",
                [sha],
                |r| r.get(0),
            )?;
        Ok(n > 0)
    }

    fn import_sha_exists(&self, sha: &str) -> Result<bool> {
        let n: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM imports WHERE sha256 = ?1",
                [sha],
                |r| r.get(0),
            )?;
        Ok(n > 0)
    }

    fn record_import(&self, kind: &str, source: &str, sha: &str, bytes: usize) -> Result<bool> {
        let changed = self.conn.execute(
            "INSERT OR IGNORE INTO imports(kind, source, sha256, bytes) VALUES (?1,?2,?3,?4)",
            params![kind, source, sha, bytes as i64],
        )?;
        if changed > 0 {
            record_provenance(
                &self.data_dir,
                &format!("import:{kind}:{source}"),
                sha,
                bytes,
            )?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn import_cards_internal(
        &mut self,
        raw: &str,
        source: &str,
        version: Option<&str>,
        record_import: bool,
    ) -> Result<Value> {
        let (cards, skipped) = parse_cards_json(raw)?;
        let sha = sha256_hex(raw.as_bytes());
        if self.snapshot_sha_exists(&sha)? {
            let existing_id: Option<i64> = self
                .conn
                .query_row(
                    "SELECT id FROM card_snapshots WHERE sha256 = ?1",
                    [&sha],
                    |r| r.get(0),
                )
                .optional()?;
            return Ok(json!({
                "imported": false,
                "duplicate": true,
                "inserted": 0,
                "kind": "card-snapshot",
                "sha256": sha,
                "source": source,
                "existing_snapshot_id": existing_id
            }));
        }
        let version = version
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("snapshot-{}", &sha[..8]));
        self.conn.execute(
            "INSERT INTO card_snapshots(version, source, sha256, card_count, raw_json) VALUES (?1,?2,?3,?4,?5)",
            params![version, source, sha, cards.len() as i64, raw],
        )?;
        let snapshot_id = self.conn.last_insert_rowid();
        self.replace_cards(snapshot_id, &cards)?;
        self.set_meta("active_snapshot_id", &snapshot_id.to_string())?;
        if record_import {
            self.record_import("card-snapshot", source, &sha, raw.len())?;
        }
        Ok(json!({
            "object": "card_snapshot",
            "imported": true,
            "duplicate": false,
            "inserted": 1,
            "kind": "card-snapshot",
            "id": snapshot_id,
            "version": version,
            "source": source,
            "sha256": sha,
            "bytes": raw.len(),
            "cards": cards.len(),
            "skipped": skipped,
            "active": true
        }))
    }

    pub fn import_cards(
        &mut self,
        raw: &str,
        source: Option<&str>,
        version: Option<&str>,
    ) -> Result<Value> {
        let source = self.ensure_source(source)?;
        self.import_cards_internal(raw, &source, version, true)
    }

    fn snapshot_row_value(&self, id: i64, include_raw: bool) -> Result<Option<Value>> {
        let row = self
            .conn
            .query_row(
                "SELECT id, version, source, sha256, card_count, raw_json, imported_at FROM card_snapshots WHERE id = ?1",
                [id],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, i64>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                    ))
                },
            )
            .optional()?;
        let Some((id, version, source, sha256, card_count, raw_json, imported_at)) = row else {
            return Ok(None);
        };
        let active = self.active_snapshot_id()? == Some(id);
        let mut value = json!({
            "object": "card_snapshot",
            "id": id,
            "version": version,
            "source": source,
            "sha256": sha256,
            "card_count": card_count,
            "active": active,
            "imported_at": imported_at,
        });
        if include_raw {
            value["raw_json"] = json!(raw_json);
        }
        Ok(Some(value))
    }

    pub fn active_snapshot(&self) -> Result<Option<Value>> {
        match self.active_snapshot_id()? {
            Some(id) => self.snapshot_row_value(id, false),
            None => Ok(None),
        }
    }

    pub fn snapshots_summary(&self) -> Result<Value> {
        let active_id = self.active_snapshot_id()?;
        let mut stmt = self.conn.prepare(
            "SELECT id, version, source, sha256, card_count, imported_at FROM card_snapshots ORDER BY id ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, String>(5)?,
            ))
        })?;
        let mut snapshots = Vec::new();
        for row in rows {
            let (id, version, source, sha256, card_count, imported_at) = row?;
            snapshots.push(json!({
                "id": id,
                "version": version,
                "source": source,
                "sha256": sha256,
                "card_count": card_count,
                "active": active_id == Some(id),
                "imported_at": imported_at,
            }));
        }
        Ok(json!({
            "object": "card_snapshots",
            "count": snapshots.len(),
            "active_id": active_id,
            "snapshots": snapshots,
        }))
    }

    pub fn snapshot_detail(&self, id: i64) -> Result<Value> {
        self.snapshot_row_value(id, false)?
            .ok_or_else(|| port_err("snapshot_not_found", format!("snapshot {id} not found")))
    }

    pub fn export_cards(&self, out: Option<&Path>) -> Result<Value> {
        let Some(snapshot_id) = self.active_snapshot_id()? else {
            return Err(port_err("snapshot_not_found", "no active card snapshot"));
        };
        let (version, source, sha, raw): (String, String, String, String) = self.conn.query_row(
            "SELECT version, source, sha256, raw_json FROM card_snapshots WHERE id = ?1",
            [snapshot_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        if let Some(path) = out {
            if let Some(parent) = path.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent)?;
                }
            }
            fs::write(path, raw.as_bytes())
                .with_context(|| format!("write {}", path.display()))?;
        }
        Ok(json!({
            "object": "card_export",
            "exported": true,
            "version": version,
            "source": source,
            "sha256": sha,
            "bytes": raw.len(),
            "file": out.map(|p| p.display().to_string()),
        }))
    }

    pub fn cards_summary(&self, query: Option<&str>) -> Result<Value> {
        let cards = self.load_cards()?;
        let q = query.unwrap_or("").trim().to_ascii_lowercase();
        let filtered: Vec<&Card> = cards
            .iter()
            .filter(|c| {
                q.is_empty()
                    || c.name.to_ascii_lowercase().contains(&q)
                    || c.type_line.to_ascii_lowercase().contains(&q)
                    || c.set.to_ascii_lowercase().contains(&q)
                    || c.oracle_id.to_ascii_lowercase().contains(&q)
            })
            .collect();
        let active = self.active_snapshot()?;
        Ok(json!({
            "object": "card_list",
            "count": filtered.len(),
            "query": q,
            "active_snapshot": active,
            "cards": filtered,
        }))
    }

    pub fn card_detail(
        &self,
        name: &str,
        set_code: Option<&str>,
        collector_number: Option<&str>,
        oracle_id: Option<&str>,
    ) -> Result<Value> {
        let cards = self.load_cards()?;
        let card = resolve_card(
            &cards,
            name,
            set_code,
            collector_number,
            None,
            oracle_id,
        )?;
        Ok(serde_json::to_value(card)?)
    }

    fn unique_slug(&self, base: &str, hash: &str) -> Result<String> {
        let base = if base.is_empty() { "deck" } else { base };
        let exists = |slug: &str| -> Result<bool> {
            let n: i64 = self.conn.query_row(
                "SELECT COUNT(*) FROM decks WHERE slug = ?1",
                [slug],
                |r| r.get(0),
            )?;
            Ok(n > 0)
        };
        if !exists(base)? {
            return Ok(base.to_string());
        }
        let suffix: String = hash.chars().take(8).collect();
        let candidate = format!("{base}-{suffix}");
        if !exists(&candidate)? {
            return Ok(candidate.to_string());
        }
        let mut i = 2;
        loop {
            let next = format!("{candidate}-{i}");
            if !exists(&next)? {
                return Ok(next);
            }
            i += 1;
        }
    }

    fn store_normalized_deck(
        &mut self,
        raw: &str,
        sha: &str,
        source: &str,
        normalized: &NormalizedDeck,
        import_meta: Option<(&str, usize)>,
        embedded_fixture: Option<&str>,
    ) -> Result<i64> {
        // Decklist content dedupe: regular and extended decklists are stored in
        // their own table keyed by SHA-256, shared across decks.
        for (kind, text, text_sha) in [
            ("regular", &normalized.decklist, &normalized.decklist_sha256),
            ("extended", &normalized.decklist_extended, &normalized.decklist_extended_sha256),
        ] {
            let id = decklist_id_from_sha(text_sha);
            self.conn.execute(
                "INSERT OR IGNORE INTO decklists(kind, sha256, decklist_id, text) VALUES (?1,?2,?3,?4)",
                params![kind, text_sha, id, text],
            )?;
        }
        let display_name = normalized
            .metadata
            .name
            .clone()
            .unwrap_or_else(|| "Imported Deck".to_string());
        let slug_base = slugify(&display_name);
        let slug = self.unique_slug(&slug_base, sha)?;
        let author = normalized.metadata.author.clone().unwrap_or_default();
        let format = normalized.metadata.format.clone().unwrap_or_default();
        let normalized_json = serde_json::to_string(normalized)?;
        self.conn.execute(
            "INSERT INTO decks(slug, name, author, format, archetype, color, main_count, side_count, theme, url, date, source, source_sha256, regular_sha256, extended_sha256, raw_decklist, normalized_json) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)",
            params![
                slug,
                display_name,
                author,
                format,
                normalized.archetype,
                normalized.color,
                normalized.counts.mainboard,
                normalized.counts.sideboard,
                normalized.metadata.theme,
                normalized.metadata.url,
                normalized.metadata.date,
                source,
                sha,
                normalized.decklist_sha256,
                normalized.decklist_extended_sha256,
                raw,
                normalized_json
            ],
        )?;
        let deck_id = self.conn.last_insert_rowid();
        if let Some((kind, bytes)) = import_meta {
            self.record_import(kind, source, sha, bytes)?;
        }
        if let Some(fixture) = embedded_fixture {
            self.record_embedded(fixture, raw)?;
        }
        Ok(deck_id)
    }

    fn import_deck_internal(
        &mut self,
        raw: &str,
        source_opt: Option<&str>,
        opts: DeckOpts,
        record_import: bool,
        require_source: bool,
    ) -> Result<Value> {
        let source = if require_source {
            self.ensure_source(source_opt)?
        } else {
            let s = source_opt.unwrap_or("user-supplied");
            // Validate against the registry so disabled sources cannot sneak in.
            self.ensure_source(Some(s))?
        };
        let parsed = parse_decklist(raw)?;
        let sha = sha256_hex(raw.as_bytes());
        if self.deck_sha_exists(&sha)? {
            let existing: Option<(i64, String)> = self
                .conn
                .query_row(
                    "SELECT id, slug FROM decks WHERE source_sha256 = ?1 ORDER BY id LIMIT 1",
                    [&sha],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let (existing_id, existing_slug) = match existing {
                Some((id, slug)) => (Some(id), Some(slug)),
                None => (None, None),
            };
            return Ok(json!({
                "imported": false,
                "duplicate": true,
                "inserted": 0,
                "kind": "decklist",
                "sha256": sha,
                "source": source,
                "existing_deck_id": existing_id,
                "existing_slug": existing_slug
            }));
        }
        let cards = self.load_cards()?;
        let normalized = normalize_deck(&parsed, &cards, &opts, &source)?;
        let deck_id = self.store_normalized_deck(
            raw,
            &sha,
            &source,
            &normalized,
            if record_import {
                Some(("decklist", raw.len()))
            } else {
                None
            },
            None,
        )?;
        let slug: String = self
            .conn
            .query_row("SELECT slug FROM decks WHERE id = ?1", [deck_id], |r| r.get(0))?;
        Ok(json!({
            "imported": true,
            "duplicate": false,
            "inserted": 1,
            "kind": "decklist",
            "sha256": sha,
            "source": source,
            "deck_id": deck_id,
            "slug": slug,
            "counts": normalized.counts,
            "decklist_sha256": normalized.decklist_sha256,
            "decklist_extended_sha256": normalized.decklist_extended_sha256,
            "decklist_id": normalized.decklist_id,
            "decklist_extended_id": normalized.decklist_extended_id,
        }))
    }

    pub fn import_deck(
        &mut self,
        raw: &str,
        source: Option<&str>,
        opts: DeckOpts,
    ) -> Result<Value> {
        self.import_deck_internal(raw, source, opts, true, true)
    }

    pub fn normalize_preview(
        &self,
        raw: &str,
        opts: &DeckOpts,
        source: &str,
    ) -> Result<Value> {
        let parsed = parse_decklist(raw)?;
        let cards = self.load_cards()?;
        let normalized = normalize_deck(&parsed, &cards, opts, source)?;
        Ok(serde_json::to_value(&normalized)?)
    }

    pub fn deck_rows(&self) -> Result<Vec<Value>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, slug, name, author, format, archetype, color, main_count, side_count, source, source_sha256, regular_sha256, extended_sha256, imported_at FROM decks ORDER BY id ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "slug": r.get::<_, String>(1)?,
                "name": r.get::<_, String>(2)?,
                "author": r.get::<_, String>(3)?,
                "format": r.get::<_, String>(4)?,
                "archetype": r.get::<_, String>(5)?,
                "color": r.get::<_, String>(6)?,
                "main_count": r.get::<_, i64>(7)?,
                "side_count": r.get::<_, i64>(8)?,
                "source": r.get::<_, String>(9)?,
                "source_sha256": r.get::<_, String>(10)?,
                "regular_sha256": r.get::<_, String>(11)?,
                "extended_sha256": r.get::<_, String>(12)?,
                "imported_at": r.get::<_, String>(13)?,
            }))
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn decks_summary(
        &self,
        format_filter: Option<&str>,
        archetype_filter: Option<&str>,
    ) -> Result<Value> {
        let fmt = format_filter.unwrap_or("").trim().to_ascii_lowercase();
        let arch = archetype_filter.unwrap_or("").trim().to_ascii_lowercase();
        let rows = self.deck_rows()?;
        let mut decks = Vec::new();
        for mut row in rows {
            let row_fmt = row["format"].as_str().unwrap_or("").to_ascii_lowercase();
            let row_arch = row["archetype"].as_str().unwrap_or("").to_ascii_lowercase();
            if !fmt.is_empty() && row_fmt != fmt {
                continue;
            }
            if !arch.is_empty() && row_arch != arch {
                continue;
            }
            let main_count = row["main_count"].as_i64().unwrap_or(0);
            let side_count = row["side_count"].as_i64().unwrap_or(0);
            row["counts"] = json!({"mainboard": main_count, "sideboard": side_count});
            decks.push(row);
        }
        Ok(json!({
            "object": "deck_list",
            "count": decks.len(),
            "format": fmt,
            "archetype": arch,
            "decks": decks,
        }))
    }

    pub fn deck_detail(&self, key: &str) -> Result<Value> {
        let id_num = key.trim().parse::<i64>().unwrap_or(-1);
        let row = self
            .conn
            .query_row(
                "SELECT id, slug, name, author, format, archetype, color, main_count, side_count, source, source_sha256, regular_sha256, extended_sha256, normalized_json, imported_at FROM decks WHERE slug = ?1 OR id = ?2",
                params![key.trim(), id_num],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                        r.get::<_, i64>(7)?,
                        r.get::<_, i64>(8)?,
                        r.get::<_, String>(9)?,
                        r.get::<_, String>(10)?,
                        r.get::<_, String>(11)?,
                        r.get::<_, String>(12)?,
                        r.get::<_, String>(13)?,
                        r.get::<_, String>(14)?,
                    ))
                },
            )
            .optional()?;
        let Some((
            id,
            slug,
            name,
            author,
            format,
            archetype,
            color,
            main_count,
            side_count,
            source,
            source_sha256,
            regular_sha256,
            extended_sha256,
            normalized_json,
            imported_at,
        )) = row
        else {
            return Err(port_err("deck_not_found", format!("deck '{key}' not found")));
        };
        let mut value: Value = serde_json::from_str(&normalized_json)
            .map_err(|e| port_err("internal_error", format!("bad stored deck JSON: {e}")))?;
        value["id"] = json!(id);
        value["slug"] = json!(slug);
        value["name"] = json!(name);
        value["author"] = json!(author);
        value["format"] = json!(format);
        value["archetype"] = json!(archetype);
        value["color"] = json!(color);
        value["main_count"] = json!(main_count);
        value["side_count"] = json!(side_count);
        value["source"] = json!(source);
        value["source_sha256"] = json!(source_sha256);
        value["regular_sha256"] = json!(regular_sha256);
        value["extended_sha256"] = json!(extended_sha256);
        value["imported_at"] = json!(imported_at);
        Ok(value)
    }

    pub fn deck_export(&self, key: &str, format: &str) -> Result<Value> {
        let detail = self.deck_detail(key)?;
        let normalized: NormalizedDeck = serde_json::from_value(detail.clone())
            .map_err(|e| port_err("internal_error", format!("bad stored deck: {e}")))?;
        let text = export_deck_text(&normalized, format)?;
        let sha = sha256_hex(text.as_bytes());
        let filename = descriptive_export_filename(
            format,
            normalized.metadata.date.as_deref(),
            normalized.metadata.author.as_deref(),
            normalized.metadata.name.as_deref(),
        );
        Ok(json!({
            "object": "deck_export",
            "key": key,
            "format": format.trim().to_ascii_lowercase(),
            "sha256": sha,
            "bytes": text.len(),
            "filename": filename,
            "text": text,
        }))
    }

    pub fn import_state(&mut self, raw: &str, source: Option<&str>) -> Result<Value> {
        let source = self.ensure_source(source)?;
        let sha = sha256_hex(raw.as_bytes());
        if self.import_sha_exists(&sha)? {
            return Ok(json!({
                "imported": false,
                "duplicate": true,
                "inserted": 0,
                "kind": "state-snapshot",
                "sha256": sha,
                "source": source,
            }));
        }
        let doc: Value = serde_json::from_str(raw)
            .map_err(|e| port_err("bad_import", format!("invalid state JSON: {e}")))?;
        let obj = doc
            .as_object()
            .ok_or_else(|| port_err("bad_import", "state payload must be a JSON object"))?;
        let schema_ok = obj
            .get("schema")
            .and_then(|v| v.as_str())
            .map(|s| s.starts_with("port-p32-mtg-mazz3rr.state.v1"))
            .unwrap_or(false);
        if !schema_ok {
            return Err(port_err(
                "bad_import",
                "unexpected state schema; expected port-p32-mtg-mazz3rr.state.v1",
            ));
        }
        let mut cards_imported = 0i64;
        let mut cards_duplicate = false;
        if let Some(snap) = obj.get("cards_snapshot") {
            let raw_cards = snap
                .get("raw_json")
                .and_then(|v| v.as_str())
                .ok_or_else(|| port_err("bad_import", "cards_snapshot.raw_json must be a string"))?;
            let snap_source = snap
                .get("source")
                .and_then(|v| v.as_str())
                .unwrap_or(&source);
            let snap_source = self.ensure_source(Some(snap_source))?;
            let version = snap.get("version").and_then(|v| v.as_str());
            let res = self.import_cards_internal(raw_cards, &snap_source, version, false)?;
            if res["imported"].as_bool().unwrap_or(false) {
                cards_imported = 1;
            } else {
                cards_duplicate = true;
            }
        }
        let mut decks_inserted = 0i64;
        let mut decks_skipped = 0i64;
        let mut deck_ids = Vec::new();
        if let Some(decks) = obj.get("decks").and_then(|v| v.as_array()) {
            for item in decks {
                let raw_deck = item
                    .get("raw_decklist")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| port_err("bad_import", "deck entry missing raw_decklist"))?;
                let deck_source = item
                    .get("source")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&source);
                let deck_source = self.ensure_source(Some(deck_source))?;
                let opts = DeckOpts {
                    name: item.get("name").and_then(|v| v.as_str()).map(str::to_string),
                    author: item.get("author").and_then(|v| v.as_str()).map(str::to_string),
                    format: item.get("format").and_then(|v| v.as_str()).map(str::to_string),
                    archetype: item
                        .get("archetype")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                    theme: item.get("theme").and_then(|v| v.as_str()).map(str::to_string),
                    url: item.get("url").and_then(|v| v.as_str()).map(str::to_string),
                    date: item.get("date").and_then(|v| v.as_str()).map(str::to_string),
                };
                let res = self.import_deck_internal(
                    raw_deck,
                    Some(&deck_source),
                    opts,
                    false,
                    false,
                )?;
                if res["imported"].as_bool().unwrap_or(false) {
                    decks_inserted += 1;
                    if let Some(id) = res["deck_id"].as_i64() {
                        deck_ids.push(id);
                    }
                } else {
                    decks_skipped += 1;
                }
            }
        }
        self.record_import("state", &source, &sha, raw.len())?;
        Ok(json!({
            "object": "state_import",
            "imported": true,
            "duplicate": false,
            "inserted": 1,
            "kind": "state-snapshot",
            "schema": "port-p32-mtg-mazz3rr.state.v1",
            "source": source,
            "sha256": sha,
            "cards_snapshots_inserted": cards_imported,
            "cards_snapshot_duplicate": cards_duplicate,
            "decks_inserted": decks_inserted,
            "decks_skipped": decks_skipped,
            "deck_ids": deck_ids,
        }))
    }

    pub fn import_auto(
        &mut self,
        raw: &str,
        source: Option<&str>,
        filename: Option<&str>,
    ) -> Result<Value> {
        // Ensure source validity before doing any work.
        let source_name = self.ensure_source(source)?;
        let trimmed = raw.trim_start();
        if trimmed.starts_with('[') {
            return self.import_cards(raw, Some(&source_name), None);
        }
        if trimmed.starts_with('{') {
            let value: Value = serde_json::from_str(raw)
                .map_err(|e| port_err("bad_import", format!("invalid JSON: {e}")))?;
            let obj = value
                .as_object()
                .ok_or_else(|| port_err("bad_import", "expected JSON object"))?;
            if obj
                .get("schema")
                .and_then(|v| v.as_str())
                .map(|s| s.starts_with("port-p32-mtg-mazz3rr.state.v1"))
                .unwrap_or(false)
            {
                return self.import_state(raw, Some(&source_name));
            }
            if obj.get("data").is_some() || obj.get("cards").is_some() {
                return self.import_cards(raw, Some(&source_name), None);
            }
            if let Some(decklist) = obj.get("decklist").and_then(|v| v.as_str()) {
                let opts = DeckOpts {
                    name: obj.get("name").and_then(|v| v.as_str()).map(str::to_string),
                    author: obj.get("author").and_then(|v| v.as_str()).map(str::to_string),
                    format: obj.get("format").and_then(|v| v.as_str()).map(str::to_string),
                    archetype: obj
                        .get("archetype")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                    theme: obj.get("theme").and_then(|v| v.as_str()).map(str::to_string),
                    url: obj.get("url").and_then(|v| v.as_str()).map(str::to_string),
                    date: obj.get("date").and_then(|v| v.as_str()).map(str::to_string),
                };
                return self.import_deck(decklist, Some(&source_name), opts);
            }
            return Err(port_err(
                "bad_import",
                format!(
                    "unrecognised JSON import payload{}",
                    filename
                        .map(|f| format!(" in {f}"))
                        .unwrap_or_default()
                ),
            ));
        }
        self.import_deck(raw, Some(&source_name), DeckOpts::default())
    }

    pub fn export_state(&self) -> Result<Value> {
        let active = self.active_snapshot()?;
        let cards_snapshot = match self.active_snapshot_id()? {
            Some(id) => {
                let (version, source, sha, raw): (String, String, String, String) = self.conn.query_row(
                    "SELECT version, source, sha256, raw_json FROM card_snapshots WHERE id = ?1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )?;
                Some(json!({
                    "id": id,
                    "version": version,
                    "source": source,
                    "sha256": sha,
                    "raw_json": raw,
                }))
            }
            None => None,
        };
        let mut decks = Vec::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT name, author, format, archetype, theme, url, date, source, raw_decklist, source_sha256, slug FROM decks ORDER BY id ASC",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok(json!({
                    "name": r.get::<_, String>(0)?,
                    "author": r.get::<_, String>(1)?,
                    "format": r.get::<_, String>(2)?,
                    "archetype": r.get::<_, String>(3)?,
                    "theme": r.get::<_, Option<String>>(4)?,
                    "url": r.get::<_, Option<String>>(5)?,
                    "date": r.get::<_, Option<String>>(6)?,
                    "source": r.get::<_, String>(7)?,
                    "raw_decklist": r.get::<_, String>(8)?,
                    "source_sha256": r.get::<_, String>(9)?,
                    "slug": r.get::<_, String>(10)?,
                }))
            })?;
            for row in rows {
                decks.push(row?);
            }
        }
        let decklists = {
            let mut stmt = self.conn.prepare(
                "SELECT kind, sha256, decklist_id, text FROM decklists ORDER BY id ASC",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok(json!({
                    "kind": r.get::<_, String>(0)?,
                    "sha256": r.get::<_, String>(1)?,
                    "decklist_id": r.get::<_, String>(2)?,
                    "text": r.get::<_, String>(3)?,
                }))
            })?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            out
        };
        Ok(json!({
            "object": "state",
            "schema": "port-p32-mtg-mazz3rr.state.v1",
            "port": PORT_ID,
            "version": VERSION,
            "active_snapshot": active,
            "cards_snapshot": cards_snapshot,
            "decks": decks,
            "decklists": decklists,
        }))
    }

    pub fn provenance(&self) -> Result<Value> {
        let path = self.data_dir.join("provenance.jsonl");
        let mut entries = Vec::new();
        if let Ok(text) = fs::read_to_string(&path) {
            for (idx, line) in text.lines().enumerate() {
                if line.trim().is_empty() {
                    continue;
                }
                let mut value: Value = serde_json::from_str(line)
                    .map_err(|e| port_err("internal_error", format!("bad provenance line {}: {e}", idx + 1)))?;
                if let Some(obj) = value.as_object_mut() {
                    obj.insert("line".to_string(), json!(idx + 1));
                }
                entries.push(value);
            }
        }
        Ok(json!({
            "object": "provenance",
            "count": entries.len(),
            "file": path.display().to_string(),
            "entries": entries,
        }))
    }

    pub fn status_summary(&self) -> Result<Value> {
        let active = self.active_snapshot()?;
        let sources = self.sources_value()?;
        Ok(json!({
            "object": "status",
            "port": PORT_ID,
            "version": VERSION,
            "runtime": "rust-single-binary",
            "schema": "port-p32-mtg-mazz3rr.state.v1",
            "attribution": ATTRIBUTION,
            "cards": table_count(&self.conn, "cards")?,
            "card_snapshots": table_count(&self.conn, "card_snapshots")?,
            "decks": table_count(&self.conn, "decks")?,
            "decklists": table_count(&self.conn, "decklists")?,
            "imports": table_count(&self.conn, "imports")?,
            "active_snapshot": active,
            "sources": {
                "allowed": sources["allowed"],
                "disabled_count": sources["disabled_count"],
                "policy": sources["policy"],
            },
            "source_modes": ["user-supplied", "permitted-fixture", "permitted-snapshot"],
            "export_formats": EXPORT_FORMATS,
            "ui_assets": 3,
            "shared_ui_assets": port_ui::asset_count(),
            "routes": ROUTE_COUNT,
            "fixture_hashes": fixture_hashes().iter().map(|(n, h, b)| json!({"name": n, "sha256": h, "bytes": b})).collect::<Vec<_>>(),
            "scraping": false,
            "network": false,
        }))
    }

    // -----------------------------------------------------------------------
    // Server-rendered UI pages
    // -----------------------------------------------------------------------

    pub fn render_page(&self, path: &str, query: &std::collections::HashMap<String, String>) -> Result<Option<String>> {
        let trimmed = path.trim_end_matches('/');
        let path_norm = if trimmed.is_empty() { "/" } else { trimmed };
        match path_norm {
            "/" => Ok(Some(self.page_root(false)?)),
            "/import" => Ok(Some(self.page_root(true)?)),
            "/decks" => Ok(Some(self.page_decks(query)?)),
            "/cards" => Ok(Some(self.page_cards(query)?)),
            "/sources" => Ok(Some(self.page_sources()?)),
            "/provenance" => Ok(Some(self.page_provenance()?)),
            other if other.starts_with("/decks/") => {
                let key = percent_decode(&other["/decks/".len()..]);
                Ok(Some(self.page_deck(&key)?))
            }
            other if other.starts_with("/cards/") => {
                let name = percent_decode(&other["/cards/".len()..]);
                Ok(Some(self.page_card(&name)?))
            }
            _ => Ok(None),
        }
    }

    fn page_root(&self, is_import: bool) -> Result<String> {
        let status = self.status_summary()?;
        let heading = if is_import {
            "Import deck data"
        } else {
            "Parse, normalise and import decks"
        };
        let active = if is_import { "/import" } else { "/" };
        let snapshot = status["active_snapshot"]["version"]
            .as_str()
            .unwrap_or("none")
            .to_string();
        let stats = stat_list(&[
            ("Cards", status["cards"].to_string()),
            ("Card snapshots", status["card_snapshots"].to_string()),
            ("Decks", status["decks"].to_string()),
            ("Decklists", status["decklists"].to_string()),
            ("Imports", status["imports"].to_string()),
            ("Active snapshot", snapshot),
        ]);
        let body = format!(
            r#"<section class="panel" aria-labelledby="import-heading">
<h2 id="import-heading">{heading}</h2>
<p class="lede">Deck data importer and normaliser for explicit files. Allowed source modes: <code>user-supplied</code>, <code>permitted-fixture</code>, <code>permitted-snapshot</code>. Live scrapers (for example <code>youtube</code> and <code>aetherhub</code>) are disabled and refused by name.</p>
<form id="deck-form" aria-label="Decklist parser form">
  <div class="field">
    <label for="decklist">Decklist text (Arena, MTGO, Forge or XMage export)</label>
    <textarea id="decklist" name="decklist" rows="10" aria-describedby="decklist-help" placeholder="About&#10;Name Mono-Red&#10;Deck&#10;4 Lightning Bolt (M10) 146&#10;20 Mountain (M10) 243"></textarea>
    <p class="help" id="decklist-help">Sections: About/Name, Deck/Main, Sideboard, Commander, Companion. Accepts 4x, SB:, comments, regular and extended Arena lines, Forge <code>[Main]</code> / <code>4 Card|SET</code> and XMage <code>4 [SET:COLL] Card</code> exports (import back supported).</p>
  </div>
  <div class="grid">
    <div class="field"><label for="source">Explicit source mode</label>
      <select id="source" name="source" aria-describedby="source-help">
        <option value="user-supplied">user-supplied</option>
        <option value="permitted-fixture">permitted-fixture</option>
        <option value="permitted-snapshot">permitted-snapshot</option>
      </select>
      <p class="help" id="source-help">Required for imports; this binary never fetches the network.</p>
    </div>
    <div class="field"><label for="deck-name">Deck name override</label><input id="deck-name" name="name" type="text" placeholder="optional"></div>
    <div class="field"><label for="deck-author">Author override</label><input id="deck-author" name="author" type="text" placeholder="optional"></div>
    <div class="field"><label for="deck-format">Format override</label><input id="deck-format" name="format" type="text" placeholder="optional"></div>
  </div>
  <div class="row">
    <button class="btn btn-primary" type="submit" data-action="normalize">Normalise (preview)</button>
    <button class="btn" type="button" id="import-deck">Import deck</button>
    <button class="btn btn-ghost" type="button" id="load-sample">Load sample fixture deck</button>
  </div>
</form>
<div class="result-panel">
  <p id="output-status" class="result-status" role="status" aria-live="polite">Ready. Paste a decklist or load the sample fixture deck.</p>
  <pre id="output" aria-live="polite" aria-label="Deck parser output"></pre>
</div>
</section>
<section class="panel" aria-labelledby="cards-heading">
<h2 id="cards-heading">Scryfall-shaped bulk card data</h2>
<p class="lede">Import a card snapshot from JSON you paste below (array, <code>data[]</code> or <code>cards[]</code>). Explicit user-supplied source only; the binary never downloads bulk data.</p>
<form id="card-form" aria-label="Card snapshot import form">
  <div class="field">
    <label for="cards-json">Card bulk JSON</label>
    <textarea id="cards-json" name="cards-json" rows="6" aria-describedby="cards-help" placeholder='[{{"id":"local-1","name":"Lightning Bolt","set":"M10","collector_number":"146","cmc":1,"type_line":"Instant","legalities":{{"modern":"legal"}}}}]'></textarea>
    <p class="help" id="cards-help">Tokens and cards legal nowhere are skipped. Content with the same SHA-256 as an existing snapshot is deduplicated.</p>
  </div>
  <div class="grid">
    <div class="field"><label for="cards-version">Snapshot version label</label><input id="cards-version" name="version" type="text" placeholder="optional, e.g. local-v2"></div>
  </div>
  <div class="row"><button class="btn btn-primary" type="submit">Import card snapshot</button></div>
</form>
<div class="result-panel">
  <p id="card-output-status" class="result-status" role="status" aria-live="polite">No card snapshot imported yet.</p>
  <pre id="card-output" aria-live="polite" aria-label="Card import output"></pre>
</div>
</section>
<section class="panel" aria-labelledby="store-heading">
<h2 id="store-heading">Current store</h2>
{stats}
<p class="note">Parse via <code>POST /api/parse-decklist</code>, normalise via <code>POST /api/normalize</code>, import via <code>POST /api/import-deck?source=user-supplied</code>, card bulk via <code>POST /api/import-cards?source=user-supplied</code>.</p>
<p class="note">Upstream scraping features (YouTube and 43 deck sites) are out of scope; no network client exists in this binary.</p>
</section>"#,
            heading = heading,
            stats = stats,
        );
        Ok(html_page("P32 mtg-mazz3rr", &body, active))
    }

    fn page_decks(&self, query: &std::collections::HashMap<String, String>) -> Result<String> {
        let summary = self.decks_summary(
            query.get("format").map(String::as_str),
            query.get("archetype").map(String::as_str),
        )?;
        let mut rows = String::new();
        for deck in summary["decks"].as_array().unwrap_or(&vec![]) {
            let slug = deck["slug"].as_str().unwrap_or("");
            let name = esc(deck["name"].as_str().unwrap_or(""));
            rows.push_str(&format!(
                "<tr><td><a href=\"/decks/{slug}\">{name}</a></td><td>{}</td><td>{}</td><td>{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td></tr>",
                esc(deck["format"].as_str().unwrap_or("")),
                esc(deck["archetype"].as_str().unwrap_or("")),
                esc(deck["color"].as_str().unwrap_or("")),
                deck["counts"]["mainboard"],
                deck["counts"]["sideboard"],
            ));
        }
        if rows.is_empty() {
            rows.push_str("<tr><td colspan=\"6\">No decks match.</td></tr>".into());
        }
        let body = format!(
            r#"<section class="panel" aria-labelledby="decks-heading">
<h2 id="decks-heading">Decks</h2>
<form method="get" action="/decks" aria-label="Deck filters">
  <div class="grid">
    <div class="field"><label for="format">Format</label><input id="format" name="format" type="text" value="{}" placeholder="modern"></div>
    <div class="field"><label for="archetype">Archetype</label><input id="archetype" name="archetype" type="text" value="{}" placeholder="aggro"></div>
  </div>
  <div class="row">
    <button class="btn btn-primary" type="submit">Filter</button>
    <a class="btn btn-ghost" href="/decks">Clear filters</a>
  </div>
</form>
<p class="lede">{} deck(s) stored.</p>
<div class="table-wrap" role="region" aria-label="Deck list" tabindex="0">
<table>
<caption>Decks — {} matching record(s)</caption>
<thead><tr><th scope="col">Name</th><th scope="col">Format</th><th scope="col">Archetype</th><th scope="col">Color</th><th scope="col" class="num">Main</th><th scope="col" class="num">Side</th></tr></thead>
<tbody>{rows}</tbody>
</table>
</div>
</section>
"#,
            esc(query.get("format").map(String::as_str).unwrap_or("")),
            esc(query.get("archetype").map(String::as_str).unwrap_or("")),
            summary["count"],
            summary["count"],
        );
        Ok(html_page("Decks — P32 mtg-mazz3rr", &body, "/decks"))
    }

    fn page_deck(&self, key: &str) -> Result<String> {
        let deck = self.deck_detail(key)?;
        let name = esc(deck["name"].as_str().unwrap_or(""));
        let slug = esc(deck["slug"].as_str().unwrap_or(""));
        let section_table = |title: &str, entries: &Value| -> String {
            let count: i64 = entries
                .as_array()
                .map(|a| a.iter().map(|e| e["quantity"].as_i64().unwrap_or(0)).sum())
                .unwrap_or(0);
            let mut out = format!(
                "<div class=\"table-wrap\" role=\"region\" aria-label=\"{title} cards\" tabindex=\"0\"><table><caption>{title} — {count} card(s)</caption><thead><tr><th scope=\"col\" class=\"num\">Qty</th><th scope=\"col\">Card</th><th scope=\"col\">Set</th><th scope=\"col\">Collector</th><th scope=\"col\">Type</th></tr></thead><tbody>",
                title = esc(title),
                count = count
            );
            let mut row_count = 0;
            for e in entries.as_array().unwrap_or(&vec![]) {
                row_count += 1;
                out.push_str(&format!(
                    "<tr><td class=\"num\">{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                    e["quantity"],
                    esc(e["name"].as_str().unwrap_or("")),
                    esc(e["set"].as_str().unwrap_or("")),
                    esc(e["collector_number"].as_str().unwrap_or("")),
                    esc(e["type_line"].as_str().unwrap_or("")),
                ));
            }
            if row_count == 0 {
                out.push_str("<tr><td colspan=\"5\">No cards in this section.</td></tr>");
            }
            out.push_str("</tbody></table></div>");
            out
        };
        let commander_section = if deck["commander"].as_array().map(|a| !a.is_empty()).unwrap_or(false) {
            format!(
                "<h3>Commander</h3>{}",
                section_table("Commander", &deck["commander"])
            )
        } else {
            String::new()
        };
        let side_section = if deck["sideboard"].as_array().map(|a| !a.is_empty()).unwrap_or(false) {
            format!(
                "<h3>Sideboard</h3>{}",
                section_table("Sideboard", &deck["sideboard"])
            )
        } else {
            String::new()
        };
        let warnings = deck["warnings"].as_array().cloned().unwrap_or_default();
        let warnings_section = if warnings.is_empty() {
            String::new()
        } else {
            let mut items = String::new();
            for warning in &warnings {
                items.push_str(&format!("<li>{}</li>", esc(warning.as_str().unwrap_or(""))));
            }
            format!("<h3>Warnings</h3><ul class=\"warnings\">{items}</ul>")
        };
        let date = deck["metadata"]["date"].as_str();
        let author = deck["author"]
            .as_str()
            .or_else(|| deck["metadata"]["author"].as_str());
        let deck_name = deck["name"].as_str();
        let fn_arena = descriptive_export_filename("arena", date, author, deck_name);
        let fn_extended = descriptive_export_filename("arena-extended", date, author, deck_name);
        let fn_forge = descriptive_export_filename("forge", date, author, deck_name);
        let fn_xmage = descriptive_export_filename("xmage", date, author, deck_name);
        let fn_json = descriptive_export_filename("json", date, author, deck_name);
        let body = format!(
            r#"<section class="panel" aria-labelledby="deck-heading">
<p class="crumbs"><a href="/decks">← Back to decks</a></p>
<h2 id="deck-heading">{name}</h2>
<dl class="meta-grid">
  <div><dt>Format</dt><dd><code>{fmt}</code></dd></div>
  <div><dt>Archetype</dt><dd>{arch}</dd></div>
  <div><dt>Color</dt><dd>{color}</dd></div>
  <div><dt>Average CMC</dt><dd>{avg:.3}</dd></div>
  <div><dt>Mainboard / Sideboard</dt><dd>{main} / {side}</dd></div>
  <div><dt>Commander / Total</dt><dd>{cmd} / {total}</dd></div>
</dl>
<p class="note">Slug <code>{slug}</code> &middot; source <code>{source}</code> &middot; decklist ID <code>{did}</code> &middot; extended ID <code>{deid}</code></p>
<p class="note">Decklist SHA-256 <code class="hash">{dsha}</code> &middot; extended SHA-256 <code class="hash">{esha}</code></p>
{warnings_section}
<h3>Exports</h3>
<div class="export-links">
  <a href="/api/decks/{slug}/export?format=arena&amp;raw=1&amp;download=1" download="{fn_arena}">arena (.txt)</a>
  <a href="/api/decks/{slug}/export?format=arena-extended&amp;raw=1&amp;download=1" download="{fn_extended}">arena-extended (.txt)</a>
  <a href="/api/decks/{slug}/export?format=forge&amp;raw=1&amp;download=1" download="{fn_forge}">forge (.dck)</a>
  <a href="/api/decks/{slug}/export?format=xmage&amp;raw=1&amp;download=1" download="{fn_xmage}">xmage (.dck)</a>
  <a href="/api/decks/{slug}/export?format=json&amp;raw=1&amp;download=1" download="{fn_json}">json (.json)</a>
</div>
{commander_section}
<h3>Mainboard</h3>{main_table}
{side_section}
<h3>Normalised JSON</h3>
<details class="json-details">
  <summary>Show normalised deck JSON</summary>
  <pre>{json}</pre>
</details>
</section>
"#,
            slug = slug,
            fmt = esc(deck["format"].as_str().unwrap_or("")),
            arch = esc(deck["archetype"].as_str().unwrap_or("")),
            color = esc(deck["color"].as_str().unwrap_or("")),
            avg = deck["avg_cmc"].as_f64().unwrap_or(0.0),
            source = esc(deck["source"].as_str().unwrap_or("")),
            did = esc(deck["decklist_id"].as_str().unwrap_or("")),
            deid = esc(deck["decklist_extended_id"].as_str().unwrap_or("")),
            dsha = esc(deck["decklist_sha256"].as_str().unwrap_or("")),
            esha = esc(deck["decklist_extended_sha256"].as_str().unwrap_or("")),
            main = deck["counts"]["mainboard"],
            side = deck["counts"]["sideboard"],
            cmd = deck["counts"]["commander"],
            total = deck["counts"]["total"],
            warnings_section = warnings_section,
            fn_arena = esc(&fn_arena),
            fn_extended = esc(&fn_extended),
            fn_forge = esc(&fn_forge),
            fn_xmage = esc(&fn_xmage),
            fn_json = esc(&fn_json),
            commander_section = commander_section,
            main_table = section_table("Mainboard", &deck["mainboard"]),
            side_section = side_section,
            json = esc(&serde_json::to_string_pretty(&deck)?),
        );
        Ok(html_page(&format!("{name} — P32 mtg-mazz3rr"), &body, "/decks"))
    }

    fn page_cards(&self, query: &std::collections::HashMap<String, String>) -> Result<String> {
        let q = query.get("q").map(String::as_str);
        let summary = self.cards_summary(q)?;
        let mut rows = String::new();
        for card in summary["cards"].as_array().unwrap_or(&vec![]) {
            let name = card["name"].as_str().unwrap_or("");
            let path = pct_encode(name);
            rows.push_str(&format!(
                "<tr><td><a href=\"/cards/{path}\">{}</a></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                esc(name),
                esc(card["set"].as_str().unwrap_or("")),
                esc(card["collector_number"].as_str().unwrap_or("")),
                esc(card["type_line"].as_str().unwrap_or("")),
                esc(card["rarity"].as_str().unwrap_or("")),
                esc(&card["cmc"].to_string()),
            ));
        }
        if rows.is_empty() {
            rows.push_str("<tr><td colspan=\"6\">No cards match.</td></tr>".into());
        }
        let body = format!(
            r#"<section class="panel" aria-labelledby="cards-list-heading">
<h2 id="cards-list-heading">Cards</h2>
<form method="get" action="/cards" aria-label="Card search">
  <div class="grid">
    <div class="field"><label for="q">Search by name, type or set</label><input id="q" name="q" type="text" value="{}" placeholder="Lightning"></div>
  </div>
  <div class="row">
    <button class="btn btn-primary" type="submit">Search</button>
    <a class="btn btn-ghost" href="/cards">Clear</a>
  </div>
</form>
<p class="lede">{} card(s) in the active card snapshot.</p>
<div class="table-wrap" role="region" aria-label="Card list" tabindex="0">
<table>
<caption>Cards in the active snapshot — {} record(s)</caption>
<thead><tr><th scope="col">Name</th><th scope="col">Set</th><th scope="col">Collector</th><th scope="col">Type</th><th scope="col">Rarity</th><th scope="col" class="num">CMC</th></tr></thead>
<tbody>{rows}</tbody>
</table>
</div>
</section>
"#,
            esc(q.unwrap_or("")),
            summary["count"],
            summary["count"]
        );
        Ok(html_page("Cards — P32 mtg-mazz3rr", &body, "/cards"))
    }

    fn page_card(&self, name: &str) -> Result<String> {
        let card = self.card_detail(name, None, None, None)?;
        let legal_formats: Vec<String> = card["legalities"]
            .as_object()
            .map(|m| {
                m.iter()
                    .filter(|(_, v)| v.as_str() == Some("legal"))
                    .map(|(k, _)| k.clone())
                    .collect()
            })
            .unwrap_or_default();
        let legal_text = if legal_formats.is_empty() {
            "None in the embedded snapshot".to_string()
        } else {
            legal_formats.join(", ")
        };
        let identity = card["color_identity"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str())
                    .collect::<Vec<_>>()
                    .join("")
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Colorless".to_string());
        let oracle_text = card["oracle_text"].as_str().unwrap_or("").trim();
        let body = format!(
            r#"<section class="panel" aria-labelledby="card-heading">
<p class="crumbs"><a href="/cards">← Back to cards</a></p>
<h2 id="card-heading">{name}</h2>
<dl class="meta-grid">
  <div><dt>Card ID</dt><dd><code>{id}</code></dd></div>
  <div><dt>Mana cost</dt><dd><code>{mana}</code></dd></div>
  <div><dt>CMC</dt><dd>{cmc}</dd></div>
  <div><dt>Type</dt><dd>{type_line}</dd></div>
  <div><dt>Set</dt><dd>{set} · #{collector}</dd></div>
  <div><dt>Rarity</dt><dd>{rarity}</dd></div>
  <div><dt>Color identity</dt><dd>{identity}</dd></div>
  <div><dt>Legal in (snapshot)</dt><dd>{legal_text}</dd></div>
  <div><dt>Oracle ID</dt><dd><code>{oracle_id}</code></dd></div>
</dl>
{oracle_block}
<h3>Card JSON</h3>
<details class="json-details">
  <summary>Show card record</summary>
  <pre>{json}</pre>
</details>
</section>
"#,
            name = esc(card["name"].as_str().unwrap_or(name)),
            id = esc(card["id"].as_str().unwrap_or("")),
            mana = esc(card["mana_cost"].as_str().unwrap_or("")),
            cmc = esc(&card["cmc"].to_string()),
            type_line = esc(card["type_line"].as_str().unwrap_or("")),
            set = esc(card["set"].as_str().unwrap_or("")),
            collector = esc(card["collector_number"].as_str().unwrap_or("")),
            rarity = esc(card["rarity"].as_str().unwrap_or("")),
            identity = esc(&identity),
            legal_text = esc(&legal_text),
            oracle_id = esc(card["oracle_id"].as_str().unwrap_or("")),
            oracle_block = if oracle_text.is_empty() {
                String::new()
            } else {
                format!("<p class=\"lede\">{}</p>", esc(oracle_text))
            },
            json = esc(&serde_json::to_string_pretty(&card)?),
        );
        Ok(html_page(
            &format!("{} — P32 mtg-mazz3rr", card["name"].as_str().unwrap_or(name)),
            &body,
            "/cards",
        ))
    }

    fn page_sources(&self) -> Result<String> {
        let sources = self.sources_value()?;
        let source_table = |label: &str, items: &Value, status: &str| -> String {
            let mut rows = String::new();
            let mut count = 0;
            for item in items.as_array().unwrap_or(&vec![]) {
                count += 1;
                rows.push_str(&format!(
                    "<tr><td><code>{}</code></td><td>{}</td><td>{}</td></tr>",
                    esc(item["name"].as_str().unwrap_or("")),
                    status,
                    esc(item["reason"].as_str().unwrap_or("")),
                ));
            }
            format!(
                "<div class=\"table-wrap\" role=\"region\" aria-label=\"{label}\" tabindex=\"0\"><table><caption>{label} — {count} record(s)</caption><thead><tr><th scope=\"col\">Source</th><th scope=\"col\">Status</th><th scope=\"col\">Reason</th></tr></thead><tbody>{rows}</tbody></table></div>",
                label = esc(label)
            )
        };
        let body = format!(
            r#"<section class="panel" aria-labelledby="sources-heading">
<h2 id="sources-heading">Sources</h2>
<p class="lede">{policy}</p>
<h3>Allowed explicit source modes</h3>
{allowed}
<h3>Disabled sources (refused by name)</h3>
<p class="note">{disabled_count} disabled source name(s), including <code>youtube</code>, <code>aetherhub</code>, <code>archidekt</code>, <code>goldfish</code>, <code>moxfield</code> and <code>tappedout</code>.</p>
{disabled}
</section>
"#,
            policy = esc(sources["policy"].as_str().unwrap_or("")),
            allowed = source_table("Allowed explicit source modes", &sources["allowed"], "enabled"),
            disabled_count = sources["disabled_count"],
            disabled = source_table("Disabled sources refused by name", &sources["disabled"], "disabled"),
        );
        Ok(html_page("Sources — P32 mtg-mazz3rr", &body, "/sources"))
    }

    fn page_provenance(&self) -> Result<String> {
        let prov = self.provenance()?;
        let mut rows = String::new();
        for entry in prov["entries"].as_array().unwrap_or(&vec![]) {
            rows.push_str(&format!(
                "<tr><td class=\"num\">{}</td><td><code class=\"path\">{}</code></td><td><code class=\"hash\">{}</code></td><td class=\"num\">{}</td></tr>",
                entry["line"],
                esc(entry["source"].as_str().unwrap_or("")),
                esc(entry["sha256"].as_str().unwrap_or("")),
                entry["bytes"],
            ));
        }
        let body = format!(
            r#"<section class="panel" aria-labelledby="provenance-heading">
<h2 id="provenance-heading">Provenance</h2>
<p class="lede">{count} record(s) in <code class="path">{file}</code>.</p>
<div class="table-wrap" role="region" aria-label="Provenance records" tabindex="0">
<table>
<caption>Provenance records — {count} record(s)</caption>
<thead><tr><th scope="col" class="num">#</th><th scope="col">Source</th><th scope="col">SHA-256</th><th scope="col" class="num">Bytes</th></tr></thead>
<tbody>{rows}</tbody>
</table>
</div>
</section>
"#,
            count = prov["count"],
            file = esc(prov["file"].as_str().unwrap_or("")),
        );
        Ok(html_page("Provenance — P32 mtg-mazz3rr", &body, "/provenance"))
    }
}

fn esc(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn pct_encode(input: &str) -> String {
    let mut out = String::new();
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

pub fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn stat_list(items: &[(&str, String)]) -> String {
    let mut out = String::from("<ul class=\"stats\">");
    for (label, value) in items {
        out.push_str(&format!(
            "<li><span class=\"stat-label\">{}</span><span class=\"stat-value\">{}</span></li>",
            esc(label),
            esc(value)
        ));
    }
    out.push_str("</ul>");
    out
}

fn html_page(title: &str, body: &str, active: &str) -> String {
    let nav_items = [
        ("/", "Import", active == "/" || active == "/import"),
        ("/cards", "Cards", active == "/cards"),
        ("/decks", "Decks", active == "/decks"),
        ("/sources", "Sources", active == "/sources"),
        ("/provenance", "Provenance", active == "/provenance"),
    ];
    let mut nav = String::new();
    for (href, label, is_active) in nav_items {
        if is_active {
            nav.push_str(&format!(
                "<li><a href=\"{href}\" aria-current=\"page\">{label}</a></li>"
            ));
        } else {
            nav.push_str(&format!("<li><a href=\"{href}\">{label}</a></li>"));
        }
    }
    format!(
        r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="description" content="P32 mtg-mazz3rr clean-room local deck data importer and normaliser.">
<title>{title}</title>
<link rel="stylesheet" href="/static/style.css">
</head>
<body>
<a class="skip-link" href="#main">Skip to content</a>
<header class="site-header">
  <div class="header-inner">
    <div class="brand">
      <span class="brand-mark" aria-hidden="true">
        <svg viewBox="0 0 40 40" focusable="false">
          <rect x="4" y="8" width="20" height="27" rx="3" fill="#8a1c1c" stroke="#f8f4f0" stroke-width="1.5"/>
          <rect x="11" y="5" width="20" height="27" rx="3" fill="#33262b" stroke="#f8f4f0" stroke-width="1.5"/>
          <rect x="17" y="12" width="17" height="23" rx="3" fill="#f8f4f0" stroke="#33262b" stroke-width="1.5"/>
        </svg>
      </span>
      <div>
        <p class="eyebrow">Clean-room local port · mtg-mazz3rr</p>
        <h1>P32 mtg-mazz3rr</h1>
      </div>
    </div>
    <ul class="chips" aria-label="Runtime properties">
      <li class="chip">single binary</li>
      <li class="chip">no scraping</li>
      <li class="chip">embedded SQLite</li>
    </ul>
  </div>
  <p class="tagline">Clean-room local deck data importer and normaliser. No scraping, no default network fetch.</p>
  <nav aria-label="Primary">
    <div class="nav-inner">
      <ul class="nav-list">{nav}</ul>
    </div>
  </nav>
</header>
<main id="main" class="page" tabindex="-1">
{body}
</main>
<footer class="site-footer">
  <p>Clean-room behavior port of <code>mazz3rr/mtg</code> (MIT upstream reference); no upstream code, assets or scraped data copied. No network client; scraping surfaces are disabled.</p>
</footer>
<script src="/static/app.js"></script>
</body>
</html>
"##,
        title = esc(title),
        nav = nav,
        body = body,
    )
}

#[cfg(test)]
mod tests;
