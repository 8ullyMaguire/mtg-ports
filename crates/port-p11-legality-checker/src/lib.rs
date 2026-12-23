//! P11 — clean-room Rust single-binary parity port of 8ullyMaguire/mtg
//! `legality_checker`: custom formats `{sets, cards, banned}`, price/rarity
//! percentile rules, Heirloom rarity thresholds, Moxfield CSV, deck parsing,
//! offline update trigger/snapshot loop, CLI + HTTP + embedded UI + SQLite.
//!
//! The upstream project has no licence file, so this crate is a behaviour
//! clone: no upstream code or JSON fixtures were copied. Fixtures under
//! `fixtures/` are small clean-room test data authored for parity tests.

use anyhow::{anyhow, Context, Result};
use port_core::{open_db, record_provenance, sha256_hex};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const PORT_ID: &str = "p11-legality-checker";
pub const TARGET_PERCENTAGE: f64 = 0.9;
pub const RARITY_TARGET_PERCENTAGE: f64 = 0.8;
pub const UPDATE_THRESHOLD_DAYS: i64 = 14;
pub const MAX_USD_PRICE: f64 = 1.0;
pub const MAX_TIX_PRICE: f64 = 0.1;
pub const DEFAULT_FORMAT: &str = "standard.json";

pub const MOXFIELD_CSV_HEADERS: [&str; 10] = [
    "Count",
    "Name",
    "Edition",
    "Condition",
    "Language",
    "Foil",
    "Collector Number",
    "Alter",
    "Playtest Card",
    "Purchase Price",
];

pub const LOWERCASE_WORDS: [&str; 13] = [
    "a", "an", "the", "and", "or", "of", "in", "on", "with", "to", "for", "at", "by",
];

pub const ORACLE_FIXTURE: &str = include_str!("../fixtures/oracle_cards.json");
pub const STANDARD_DEF_FIXTURE: &str = include_str!("../fixtures/format_definitions/standard.json");
pub const PREMODERN_DEF_FIXTURE: &str = include_str!("../fixtures/format_definitions/premodern.json");
pub const HEIRLOOM_DEF_FIXTURE: &str = include_str!("../fixtures/format_definitions/heirloom.json");
pub const WHATSINSTANDARD_FIXTURE: &str = include_str!("../fixtures/whatsinstandard.json");
pub const MOXFIELD_COLLECTION_FIXTURE: &str = include_str!("../fixtures/moxfield_collection.csv");
pub const EXPECTED_PREMODERN_CSV: &str = include_str!("../fixtures/expected_premodern.csv");
pub const MIGRATION_INIT: &str = include_str!("../migrations/0001_init.sql");

const MIGRATIONS: &[(&str, &str)] = &[("0001_init", MIGRATION_INIT)];

// ---------------------------------------------------------------- fixtures

pub fn fixture_hashes() -> Vec<(String, String, usize)> {
    [
        ("fixtures/oracle_cards.json", ORACLE_FIXTURE),
        ("fixtures/format_definitions/standard.json", STANDARD_DEF_FIXTURE),
        ("fixtures/format_definitions/premodern.json", PREMODERN_DEF_FIXTURE),
        ("fixtures/format_definitions/heirloom.json", HEIRLOOM_DEF_FIXTURE),
        ("fixtures/whatsinstandard.json", WHATSINSTANDARD_FIXTURE),
        ("fixtures/moxfield_collection.csv", MOXFIELD_COLLECTION_FIXTURE),
        ("fixtures/expected_premodern.csv", EXPECTED_PREMODERN_CSV),
    ]
    .into_iter()
    .map(|(name, text)| {
        (
            name.to_string(),
            sha256_hex(text.as_bytes()),
            text.len(),
        )
    })
    .collect()
}

// ---------------------------------------------------------------- cards

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Prices {
    #[serde(default)]
    pub usd: Option<Value>,
    #[serde(default)]
    pub tix: Option<Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Card {
    pub name: String,
    #[serde(default)]
    pub set: String,
    #[serde(default)]
    pub set_name: Option<String>,
    #[serde(default)]
    pub rarity: String,
    #[serde(default)]
    pub prices: Prices,
    #[serde(default)]
    pub legalities: HashMap<String, String>,
    #[serde(default)]
    pub colors: Vec<String>,
    #[serde(default)]
    pub color_identity: Vec<String>,
    #[serde(default)]
    pub type_line: String,
    #[serde(default)]
    pub oracle_text: Option<String>,
    #[serde(default)]
    pub mana_cost: Option<String>,
    #[serde(default)]
    pub cmc: Option<f64>,
    #[serde(default)]
    pub power: Option<String>,
    #[serde(default)]
    pub toughness: Option<String>,
    #[serde(default)]
    pub loyalty: Option<String>,
    #[serde(default)]
    pub lang: Option<String>,
    #[serde(default)]
    pub collector_number: Option<String>,
    #[serde(default)]
    pub foil: Option<bool>,
    #[serde(default)]
    pub artist: Option<String>,
    #[serde(default)]
    pub reserved: Option<bool>,
}

pub fn parse_oracle_cards(raw: &str) -> Result<Vec<Card>> {
    let cards: Vec<Card> =
        serde_json::from_str(raw).map_err(|e| anyhow!("invalid_format: {e}"))?;
    if cards.iter().any(|c| c.name.trim().is_empty()) {
        return Err(anyhow!("invalid_format: card with empty name"));
    }
    Ok(cards)
}

pub fn safe_float(value: Option<&Value>) -> f64 {
    match value {
        None => f64::INFINITY,
        Some(Value::Null) => f64::INFINITY,
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::INFINITY),
        Some(Value::String(s)) => s.trim().parse::<f64>().unwrap_or(f64::INFINITY),
        Some(Value::Bool(b)) => {
            if *b {
                1.0
            } else {
                0.0
            }
        }
        _ => f64::INFINITY,
    }
}

fn price_raw<'a>(card: &'a Card, key: &str) -> Option<&'a Value> {
    if key == "usd" {
        card.prices.usd.as_ref()
    } else {
        card.prices.tix.as_ref()
    }
}

impl Card {
    pub fn usd(&self) -> f64 {
        safe_float(self.prices.usd.as_ref())
    }

    pub fn tix(&self) -> f64 {
        safe_float(self.prices.tix.as_ref())
    }

    pub fn legality(&self, format: &str) -> Option<&str> {
        self.legalities.get(format).map(|s| s.as_str())
    }
}

// ---------------------------------------------------------------- formats

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct FormatFile {
    #[serde(default)]
    pub sets: Vec<String>,
    #[serde(default)]
    pub cards: Vec<String>,
    #[serde(default)]
    pub banned: Vec<String>,
}

impl FormatFile {
    pub fn canonical_json(&self) -> Result<String> {
        serde_json::to_string(self).context("serialize format")
    }

    pub fn hash(&self) -> Result<String> {
        Ok(sha256_hex(self.canonical_json()?.as_bytes()))
    }
}

pub fn normalize_format_id(id: &str) -> Result<String> {
    let mut s = id.trim().to_lowercase();
    if let Some(stripped) = s.strip_suffix(".json") {
        s = stripped.to_string();
    }
    if s.is_empty() || s.contains('/') || s.contains('\\') || s.contains("..") {
        return Err(anyhow!("bad_request: invalid format id"));
    }
    Ok(s)
}

// ---------------------------------------------------------------- text utils

pub fn capitalize(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let mut result = Vec::new();
    for (i, word) in words.iter().enumerate() {
        let parts: Vec<String> = word
            .split('-')
            .map(|p| {
                if i == 0 || !LOWERCASE_WORDS.contains(&p) {
                    let lower = p.to_lowercase();
                    let mut chars = lower.chars();
                    match chars.next() {
                        Some(first) => {
                            first.to_uppercase().collect::<String>() + chars.as_str()
                        }
                        None => String::new(),
                    }
                } else {
                    p.to_string()
                }
            })
            .collect();
        result.push(parts.join("-"));
    }
    result.join(" ")
}

fn remove_delimited(text: &mut String, open: char, close: char) {
    loop {
        let Some(start) = text.find(open) else { break };
        let Some(rel_end) = text[start + 1..].find(close) else {
            break;
        };
        let end = start + 1 + rel_end;
        let mut out = String::with_capacity(text.len());
        out.push_str(&text[..start]);
        out.push_str(&text[end + 1..]);
        *text = out;
    }
}

fn line_quantity(line: &str) -> u32 {
    let trimmed = line.trim();
    let mut digits = String::new();
    for ch in trimmed.chars() {
        if ch.is_ascii_digit() {
            digits.push(ch);
        } else {
            break;
        }
    }
    if digits.is_empty() {
        1
    } else {
        digits.parse::<u32>().unwrap_or(1).max(1)
    }
}

/// Normalize one decklist line with upstream shapes: `4 Name`, `2x Name`,
/// `#` comments, `Deck:`/`Sideboard:` headers, `(SET)` markers and `*promo*`.
pub fn normalize_card_line(line: &str) -> Option<String> {
    let mut text = line.trim().to_string();
    if text.is_empty() || text.starts_with('#') {
        return None;
    }
    let lower = text.to_ascii_lowercase();
    for kw in ["deck", "sideboard"] {
        if lower.starts_with(kw) {
            let rest = text[kw.len()..].trim_start();
            if rest.starts_with(':') {
                return None;
            }
        }
    }

    // ^\d+\s*x?\s*
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i > 0 {
        let mut j = i;
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if j < bytes.len() && (bytes[j] == b'x' || bytes[j] == b'X') {
            j += 1;
        }
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        text = text[j..].to_string();
    }

    remove_delimited(&mut text, '(', ')');
    remove_delimited(&mut text, '*', '*');
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeckIssue {
    pub card: String,
    pub status: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeckEntry {
    pub qty: u32,
    pub card: String,
}

pub fn parse_deck_entries(decklist: &str) -> Vec<DeckEntry> {
    decklist
        .lines()
        .filter_map(|line| {
            let card = normalize_card_line(line)?;
            Some(DeckEntry {
                qty: line_quantity(line),
                card,
            })
        })
        .collect()
}

/// Validate every normalized card line against legal/banned lower-case sets.
pub fn validate_deck(
    decklist: &str,
    legal_cards: &HashSet<String>,
    banned_cards: &HashSet<String>,
) -> Vec<DeckIssue> {
    let mut results = Vec::new();
    for line in decklist.lines() {
        let Some(card) = normalize_card_line(line) else { continue };
        let card_lower = card.to_lowercase();
        if banned_cards.contains(&card_lower) {
            results.push(DeckIssue {
                card,
                status: "banned".to_string(),
            });
        } else if !legal_cards.contains(&card_lower) {
            results.push(DeckIssue {
                card,
                status: "illegal".to_string(),
            });
        }
    }
    results
}

// ---------------------------------------------------------------- thresholds / filter

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PriceThreshold {
    pub usd: Option<f64>,
    pub tix: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Thresholds {
    pub mode: String,
    pub percentage: f64,
    pub usd: Option<f64>,
    pub tix: Option<f64>,
    pub by_rarity: BTreeMap<String, PriceThreshold>,
}

/// Smallest price at or above the requested percentile of the sorted list.
pub fn get_threshold(prices: &[f64], percentage: f64) -> Option<f64> {
    if prices.is_empty() {
        return None;
    }
    let mut sorted = prices.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
    let len = sorted.len();
    let raw = (len as f64 * percentage).ceil() as isize - 1;
    let index = raw.max(0).min(len as isize - 1) as usize;
    Some(sorted[index])
}

fn extract_prices(cards: &[Card], key: &str) -> Vec<f64> {
    cards
        .iter()
        .filter_map(|c| match price_raw(c, key) {
            Some(v) if !v.is_null() => Some(safe_float(Some(v))),
            _ => None,
        })
        .collect()
}

pub fn compute_thresholds(cards: &[Card], percentage: f64, by_rarity: bool) -> Thresholds {
    if by_rarity {
        let mut rarities: Vec<String> = cards
            .iter()
            .filter(|c| !c.rarity.is_empty())
            .map(|c| c.rarity.clone())
            .collect();
        rarities.sort();
        rarities.dedup();
        let mut by = BTreeMap::new();
        for rarity in rarities {
            let group: Vec<Card> = cards
                .iter()
                .filter(|c| c.rarity == rarity)
                .cloned()
                .collect();
            by.insert(
                rarity,
                PriceThreshold {
                    usd: get_threshold(&extract_prices(&group, "usd"), percentage),
                    tix: get_threshold(&extract_prices(&group, "tix"), percentage),
                },
            );
        }
        Thresholds {
            mode: "rarity".to_string(),
            percentage,
            usd: None,
            tix: None,
            by_rarity: by,
        }
    } else {
        Thresholds {
            mode: "global".to_string(),
            percentage,
            usd: get_threshold(&extract_prices(cards, "usd"), percentage),
            tix: get_threshold(&extract_prices(cards, "tix"), percentage),
            by_rarity: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct CardFilter {
    pub usd_threshold: Option<f64>,
    pub tix_threshold: Option<f64>,
    pub price_thresholds: BTreeMap<String, PriceThreshold>,
    pub banned: HashSet<String>,
    pub allowed_rarities: HashSet<String>,
    pub allowed_sets: HashSet<String>,
    pub legality: Option<String>,
}

impl CardFilter {
    pub fn is_banned(&self, name: &str) -> bool {
        self.banned.contains(&name.to_lowercase())
    }

    pub fn is_wrong_rarity(&self, card: &Card) -> bool {
        !self.allowed_rarities.is_empty() && !self.allowed_rarities.contains(&card.rarity)
    }

    pub fn is_wrong_set(&self, card: &Card) -> bool {
        !self.allowed_sets.is_empty()
            && !self.allowed_sets.contains(&card.set.to_uppercase())
    }

    pub fn is_illegal(&self, card: &Card) -> bool {
        match &self.legality {
            Some(legality) => card.legality(legality) != Some("legal"),
            None => false,
        }
    }

    fn passes_global_thresholds(&self, usd: f64, tix: f64) -> bool {
        if let Some(max) = self.usd_threshold {
            if usd > max {
                return false;
            }
        }
        if let Some(max) = self.tix_threshold {
            if tix > max {
                return false;
            }
        }
        true
    }

    fn passes_rarity_thresholds(&self, card: &Card, usd: f64, tix: f64) -> bool {
        let Some(thresholds) = self.price_thresholds.get(&card.rarity) else {
            return false;
        };
        if thresholds.usd.map(|m| usd > m).unwrap_or(false)
            || thresholds.tix.map(|m| tix > m).unwrap_or(false)
        {
            return false;
        }
        true
    }

    pub fn passes_filters(&self, card: &Card, rarity_based: bool) -> bool {
        if self.is_banned(&card.name) {
            return false;
        }
        if self.is_wrong_rarity(card) {
            return false;
        }
        if self.is_wrong_set(card) {
            return false;
        }
        if self.is_illegal(card) {
            return false;
        }
        let usd = card.usd();
        let tix = card.tix();
        if rarity_based {
            self.passes_rarity_thresholds(card, usd, tix)
        } else {
            self.passes_global_thresholds(usd, tix)
        }
    }

    pub fn filter(&self, cards: &[Card]) -> Vec<Card> {
        let mut filtered: Vec<Card> = cards
            .iter()
            .filter(|c| self.passes_filters(c, false))
            .cloned()
            .collect();
        filtered.sort_by(|a, b| a.name.cmp(&b.name));
        filtered
    }

    pub fn filter_by_rarity(&self, cards: &[Card]) -> BTreeMap<String, Vec<Card>> {
        let mut result: BTreeMap<String, Vec<Card>> = BTreeMap::new();
        for card in cards {
            if self.passes_filters(card, true) {
                result
                    .entry(card.rarity.clone())
                    .or_default()
                    .push(card.clone());
            }
        }
        for list in result.values_mut() {
            list.sort_by(|a, b| a.name.cmp(&b.name));
        }
        result
    }

    /// Return sorted uppercased sets and sorted legal card names. When
    /// price_thresholds are configured, the rarity-based thresholds apply;
    /// otherwise the global usd/tix thresholds apply (as used by build_format).
    pub fn filter_sets_and_names(&self, cards: &[Card]) -> (Vec<String>, Vec<String>) {
        let rarity_based = !self.price_thresholds.is_empty();
        let mut legal_cards = Vec::new();
        let mut sets: HashSet<String> = HashSet::new();
        for card in cards {
            if self.passes_filters(card, rarity_based) {
                legal_cards.push(card.name.clone());
                sets.insert(card.set.to_uppercase());
            }
        }
        let mut sets_sorted: Vec<String> = sets.into_iter().collect();
        sets_sorted.sort();
        legal_cards.sort();
        (sets_sorted, legal_cards)
    }
}

pub fn heirloom_price_thresholds() -> BTreeMap<String, PriceThreshold> {
    [
        ("common", 0.13_f64),
        ("uncommon", 0.25_f64),
        ("rare", 0.50_f64),
        ("mythic", 1.00_f64),
    ]
    .into_iter()
    .map(|(rarity, cap)| {
        (
            rarity.to_string(),
            PriceThreshold {
                usd: Some(cap),
                tix: Some(cap),
            },
        )
    })
    .collect()
}

// ---------------------------------------------------------------- builders

pub fn build_format(
    cards: &[Card],
    definition: &FormatFile,
    max_usd: Option<f64>,
    max_tix: Option<f64>,
    banned_override: Option<&[String]>,
    allowed_rarities: Option<&[String]>,
    legality: Option<&str>,
) -> FormatFile {
    let banned_src = banned_override
        .map(|b| b.to_vec())
        .unwrap_or_else(|| definition.banned.clone());
    let mut banned: Vec<String> = banned_src.iter().map(|c| capitalize(c)).collect();
    banned.sort();
    banned.dedup();

    let filter = CardFilter {
        usd_threshold: max_usd,
        tix_threshold: max_tix,
        price_thresholds: BTreeMap::new(),
        banned: banned.iter().map(|b| b.to_lowercase()).collect(),
        allowed_rarities: allowed_rarities
            .map(|r| r.iter().map(|s| s.to_lowercase()).collect())
            .unwrap_or_default(),
        allowed_sets: definition
            .sets
            .iter()
            .map(|s| s.to_uppercase())
            .collect(),
        legality: legality.map(|s| s.to_string()),
    };
    let (sets, card_names) = filter.filter_sets_and_names(cards);
    FormatFile {
        sets,
        cards: card_names,
        banned,
    }
}

pub fn build_format_with_thresholds(
    cards: &[Card],
    price_thresholds: &BTreeMap<String, PriceThreshold>,
    banned: &[String],
    legality: Option<&str>,
) -> FormatFile {
    let filter = CardFilter {
        usd_threshold: None,
        tix_threshold: None,
        price_thresholds: price_thresholds.clone(),
        banned: banned.iter().map(|b| b.to_lowercase()).collect(),
        allowed_rarities: HashSet::new(),
        allowed_sets: HashSet::new(),
        legality: legality.map(|s| s.to_string()),
    };
    let (sets, card_names) = filter.filter_sets_and_names(cards);
    FormatFile {
        sets,
        cards: card_names,
        banned: banned.to_vec(),
    }
}

pub fn build_validator_json(cards: &[Card], banned: &[String]) -> FormatFile {
    let mut sets: Vec<String> = cards.iter().map(|c| c.set.clone()).collect();
    sets.sort();
    sets.dedup();
    FormatFile {
        sets,
        cards: cards.iter().map(|c| c.name.clone()).collect(),
        banned: banned.to_vec(),
    }
}

pub fn filter_global_percentile(
    cards: &[Card],
    percentage: f64,
    legality: &str,
) -> (Thresholds, Vec<String>) {
    let eligible: Vec<Card> = cards
        .iter()
        .filter(|c| c.legality(legality) == Some("legal"))
        .cloned()
        .collect();
    let thresholds = compute_thresholds(&eligible, percentage, false);
    let filter = CardFilter {
        usd_threshold: thresholds.usd,
        tix_threshold: thresholds.tix,
        price_thresholds: BTreeMap::new(),
        banned: HashSet::new(),
        allowed_rarities: HashSet::new(),
        allowed_sets: HashSet::new(),
        legality: Some(legality.to_string()),
    };
    let names = filter
        .filter(&eligible)
        .into_iter()
        .map(|c| c.name)
        .collect();
    (thresholds, names)
}

pub fn filter_rarity_percentile(
    cards: &[Card],
    percentage: f64,
    legality: &str,
) -> (Thresholds, FormatFile) {
    let eligible: Vec<Card> = cards
        .iter()
        .filter(|c| c.legality(legality) == Some("legal"))
        .cloned()
        .collect();
    let thresholds = compute_thresholds(&eligible, percentage, true);
    let built = build_format_with_thresholds(
        &eligible,
        &thresholds.by_rarity,
        &[],
        Some(legality),
    );
    (thresholds, built)
}

// ---------------------------------------------------------------- Moxfield CSV

fn price_value_to_string(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(other) => other.to_string(),
    }
}

pub fn moxfield_csv(cards: &[Card]) -> Result<String> {
    let mut wtr = csv::WriterBuilder::new()
        .terminator(csv::Terminator::Any(b'\n'))
        .from_writer(Vec::new());
    wtr.write_record(MOXFIELD_CSV_HEADERS)?;
    for card in cards {
        let edition = if !card.set.is_empty() {
            card.set.clone()
        } else {
            card.set_name.clone().unwrap_or_default()
        };
        let language = card
            .lang
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "en".to_string());
        let foil = if card.foil == Some(true) { "Yes" } else { "No" };
        let collector = card.collector_number.clone().unwrap_or_default();
        let purchase = price_value_to_string(card.prices.usd.as_ref());
        wtr.write_record([
            "1",
            card.name.as_str(),
            edition.as_str(),
            "",
            language.as_str(),
            foil,
            collector.as_str(),
            "",
            "",
            purchase.as_str(),
        ])?;
    }
    let bytes = wtr.into_inner().context("finish moxfield csv")?;
    String::from_utf8(bytes).context("moxfield csv utf8")
}

pub fn parse_moxfield_csv_to_format(csv_text: &str) -> Result<FormatFile> {
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(true)
        .from_reader(csv_text.as_bytes());
    let headers = reader.headers().context("bad_request: missing CSV header")?.clone();
    let name_idx = headers
        .iter()
        .position(|h| h.eq_ignore_ascii_case("Name"))
        .ok_or_else(|| anyhow!("bad_request: CSV must contain a Name column"))?;
    let edition_idx = headers
        .iter()
        .position(|h| h.eq_ignore_ascii_case("Edition"));
    let mut cards = Vec::new();
    let mut sets: HashSet<String> = HashSet::new();
    for record in reader.records() {
        let record = record.map_err(|e| anyhow!("bad_request: invalid CSV row: {e}"))?;
        if let Some(name) = record.get(name_idx) {
            let name = name.trim();
            if !name.is_empty() {
                cards.push(name.to_string());
            }
        }
        if let Some(idx) = edition_idx {
            if let Some(edition) = record.get(idx) {
                let edition = edition.trim();
                if !edition.is_empty() {
                    sets.insert(edition.to_uppercase());
                }
            }
        }
    }
    let mut sets_sorted: Vec<String> = sets.into_iter().collect();
    sets_sorted.sort();
    Ok(FormatFile {
        sets: sets_sorted,
        cards,
        banned: Vec::new(),
    })
}

// ---------------------------------------------------------------- update trigger / dates

pub fn today_utc() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let z = secs.div_euclid(86_400) + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CivilDate {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

pub fn parse_date_prefix(s: &str) -> Option<CivilDate> {
    let s = s.trim();
    if s.len() < 10 {
        return None;
    }
    let date_part = &s[..10];
    let mut parts = date_part.split('-');
    let year: i32 = parts.next()?.parse().ok()?;
    let month: u32 = parts.next()?.parse().ok()?;
    let day: u32 = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some(CivilDate { year, month, day })
}

pub fn days_from_civil(date: CivilDate) -> i64 {
    let y = if date.month <= 2 {
        date.year as i64 - 1
    } else {
        date.year as i64
    };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if date.month > 2 {
        date.month as i64 - 3
    } else {
        date.month as i64 + 9
    };
    let doy = (153 * mp + 2) / 5 + date.day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn days_between(older: &str, newer: &str) -> Option<i64> {
    let a = parse_date_prefix(older)?;
    let b = parse_date_prefix(newer)?;
    Some(days_from_civil(b) - days_from_civil(a))
}

pub fn get_latest_released_set<'a>(sets: &'a [Value], now_date: &str) -> Option<&'a Value> {
    let now = parse_date_prefix(now_date)?;
    let now_days = days_from_civil(now);
    let mut best: Option<(i64, &Value)> = None;
    for set in sets {
        let Some(exact) = set
            .get("enterDate")
            .and_then(|d| d.get("exact"))
            .and_then(|v| v.as_str())
        else {
            continue;
        };
        let Some(date) = parse_date_prefix(exact) else {
            continue;
        };
        let days = days_from_civil(date);
        if days <= now_days && best.map(|(d, _)| days > d).unwrap_or(true) {
            best = Some((days, set));
        }
    }
    best.map(|(_, set)| set)
}

pub fn check_for_update(
    latest_set: &Value,
    saved_data: &Value,
    threshold_days: i64,
    now_date: &str,
) -> bool {
    let saved_updated = saved_data
        .get("updated_at")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty());
    let saved_latest = saved_data
        .get("latest_set")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty());
    if saved_updated.is_none() || saved_latest.is_none() {
        return true;
    }
    let Some(latest_name) = latest_set.get("name").and_then(|v| v.as_str()) else {
        return false;
    };
    if saved_latest == Some(latest_name) {
        return false;
    }
    let Some(release_iso) = latest_set
        .get("enterDate")
        .and_then(|d| d.get("exact"))
        .and_then(|v| v.as_str())
    else {
        return false;
    };
    match days_between(release_iso, now_date) {
        Some(days) => days >= threshold_days,
        None => false,
    }
}

// ---------------------------------------------------------------- search engine

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct QueryFilter {
    pub keyword: String,
    pub value: String,
    pub negate: bool,
}

pub fn parse_query(query: &str) -> std::result::Result<Vec<QueryFilter>, String> {
    let chars: Vec<char> = query.chars().collect();
    let mut tokens: Vec<String> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        let mut token = String::new();
        let mut in_quotes = false;
        while i < chars.len() {
            let ch = chars[i];
            if ch == '"' {
                in_quotes = !in_quotes;
                i += 1;
                if !in_quotes && (i >= chars.len() || chars[i].is_whitespace()) {
                    break;
                }
                continue;
            }
            if ch.is_whitespace() && !in_quotes {
                break;
            }
            token.push(ch);
            i += 1;
        }
        if in_quotes {
            return Err(format!("unterminated quote near '{token}'"));
        }
        if !token.is_empty() {
            tokens.push(token);
        }
    }

    let mut filters = Vec::new();
    for token in tokens {
        let mut token = token;
        let mut negate = false;
        if let Some(rest) = token.strip_prefix('-') {
            negate = true;
            token = rest.to_string();
        } else if token.to_lowercase().starts_with("not:") {
            negate = true;
            token = token[4..].to_string();
        }
        if let Some((key, val)) = token.split_once(':') {
            if key.trim().is_empty() {
                filters.push(QueryFilter {
                    keyword: "o".to_string(),
                    value: token.clone(),
                    negate,
                });
            } else {
                filters.push(QueryFilter {
                    keyword: key.trim().to_lowercase(),
                    value: val.to_string(),
                    negate,
                });
            }
        } else if !token.is_empty() {
            filters.push(QueryFilter {
                keyword: "o".to_string(),
                value: token,
                negate,
            });
        }
    }
    Ok(filters)
}

fn apply_filter(card: &Card, f: &QueryFilter) -> bool {
    let value = f.value.as_str();
    let lower = value.to_lowercase();
    let result = match f.keyword.as_str() {
        "c" | "color" => card.colors.iter().any(|c| c.eq_ignore_ascii_case(value)),
        "id" | "identity" => card
            .color_identity
            .iter()
            .any(|c| c.eq_ignore_ascii_case(value)),
        "t" | "type" => card.type_line.to_lowercase().contains(&lower),
        "o" | "oracle" | "fo" | "fulloracle" => card
            .oracle_text
            .as_deref()
            .unwrap_or("")
            .to_lowercase()
            .contains(&lower),
        "r" | "rarity" => card.rarity.to_lowercase() == lower,
        "s" | "set" => card.set.to_lowercase() == lower,
        "f" => card.legality(&lower) == Some("legal"),
        "banned" => card.legality(&lower) == Some("banned"),
        "restricted" => card.legality(&lower) == Some("restricted"),
        "is" => match lower.as_str() {
            "reserved" => card.reserved.unwrap_or(false),
            "foil" => card.foil.unwrap_or(false),
            _other => false,
        },
        "mana" => card.mana_cost.as_deref() == Some(value),
        "mv" | "cmc" => value
            .parse::<f64>()
            .ok()
            .map(|n| card.cmc == Some(n))
            .unwrap_or(false),
        "power" => card.power.as_deref() == Some(value),
        "toughness" => card.toughness.as_deref() == Some(value),
        "loyalty" => card.loyalty.as_deref() == Some(value),
        "lang" => card
            .lang
            .as_deref()
            .map(|l| l.eq_ignore_ascii_case(value))
            .unwrap_or(false),
        "a" | "artist" => card
            .artist
            .as_deref()
            .map(|a| a.eq_ignore_ascii_case(value))
            .unwrap_or(false),
        _ => {
            card.name.to_lowercase().contains(&lower)
                || card
                    .oracle_text
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(&lower)
        }
    };
    if f.negate {
        !result
    } else {
        result
    }
}

pub fn apply_filters(card: &Card, filters: &[QueryFilter]) -> bool {
    filters.iter().all(|f| apply_filter(card, f))
}

fn sort_cards(cards: &mut [Card], sort_key: &str, direction: &str) {
    let reverse = direction == "desc";
    cards.sort_by(|a, b| {
        let ord = match sort_key {
            "usd" => a.usd().partial_cmp(&b.usd()).unwrap_or(Ordering::Equal),
            "tix" => a.tix().partial_cmp(&b.tix()).unwrap_or(Ordering::Equal),
            "cmc" | "mv" => a
                .cmc
                .unwrap_or(0.0)
                .partial_cmp(&b.cmc.unwrap_or(0.0))
                .unwrap_or(Ordering::Equal),
            "rarity" => a.rarity.cmp(&b.rarity),
            "set" => a.set.cmp(&b.set),
            _ => a.name.cmp(&b.name),
        };
        if reverse {
            ord.reverse()
        } else {
            ord
        }
    });
}

pub fn search_cards_in(
    cards: &[Card],
    query: &str,
    sort_key: &str,
    direction: &str,
    limit: Option<usize>,
) -> Result<Vec<Card>> {
    let filters = parse_query(query).map_err(|e| anyhow!("bad_query: {e}"))?;
    let mut result: Vec<Card> = cards
        .iter()
        .filter(|c| apply_filters(c, &filters))
        .cloned()
        .collect();
    sort_cards(&mut result, sort_key, direction);
    if let Some(limit) = limit {
        result.truncate(limit);
    }
    Ok(result)
}

// ---------------------------------------------------------------- HTML helpers

pub fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn display_format_name(id: &str) -> String {
    id.split(|c| c == '_' || c == '-')
        .filter(|part| !part.is_empty())
        .map(capitalize)
        .collect::<Vec<_>>()
        .join(" ")
}

fn layout(_title: &str, body: &str) -> String {
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n\n<head>\n  <meta charset=\"utf-8\">\n\
         \n  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         \n  <title>🐴 MTG Tool</title>\n  <style>\n\
         \x20   textarea {{\n      width: 400px;\n      max-width: 100%;\n      height: 200px;\n    }}\n\n\
         \x20   select,\n    input {{\n      margin-bottom: 10px;\n    }}\n\n\
         \x20   .error {{\n      color: #c00000;\n    }}\n\n\
         \x20   .ok {{\n      color: #008000;\n    }}\n\n\
         \x20   nav a {{\n      margin-right: 15px;\n    }}\n\n\
         \x20   code {{\n      overflow-wrap: anywhere;\n    }}\n  </style>\n</head>\n\n\
         <body>\n  <nav>\n    <a href=\"/search\">Card Search</a>\n    <a href=\"/validator\">Deck Validator</a>\n  </nav>\n  <hr>\n  <main>\n{body}\n  </main>\n</body>\n\n</html>\n"
    )
}

// ---------------------------------------------------------------- validation result

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct DeckPrices {
    pub usd: f64,
    pub tix: f64,
    pub priced_cards: usize,
    pub unpriced_cards: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct DeckLimits {
    pub max_usd: Option<f64>,
    pub max_tix: Option<f64>,
    pub over_budget: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ValidationResult {
    pub format: String,
    pub legal: bool,
    pub issues: Vec<DeckIssue>,
    pub deck_hash: String,
    pub cards_checked: usize,
    pub legal_count: usize,
    pub banned_count: usize,
    pub deck_prices: DeckPrices,
    pub limits: Option<DeckLimits>,
}

// ---------------------------------------------------------------- records

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct FormatRecord {
    pub id: String,
    pub name: String,
    pub sets: Vec<String>,
    pub cards: Vec<String>,
    pub banned: Vec<String>,
    pub source: String,
    pub hash: String,
}

impl FormatRecord {
    pub fn file(&self) -> FormatFile {
        FormatFile {
            sets: self.sets.clone(),
            cards: self.cards.clone(),
            banned: self.banned.clone(),
        }
    }

    pub fn to_value(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "sets": self.sets,
            "cards": self.cards,
            "banned": self.banned,
            "source": self.source,
            "hash": self.hash,
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct DefinitionRecord {
    pub id: String,
    pub name: String,
    pub sets: Vec<String>,
    pub cards: Vec<String>,
    pub banned: Vec<String>,
    pub hash: String,
}

impl DefinitionRecord {
    pub fn file(&self) -> FormatFile {
        FormatFile {
            sets: self.sets.clone(),
            cards: self.cards.clone(),
            banned: self.banned.clone(),
        }
    }

    pub fn to_value(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "sets": self.sets,
            "cards": self.cards,
            "banned": self.banned,
            "hash": self.hash,
        })
    }
}

// ---------------------------------------------------------------- App

pub struct App {
    pub data_dir: PathBuf,
    conn: Connection,
    pub cards: Vec<Card>,
}

impl App {
    pub fn open(data_dir: &Path) -> Result<Self> {
        fs::create_dir_all(data_dir)
            .with_context(|| format!("create data dir {}", data_dir.display()))?;
        let conn = open_db(data_dir, MIGRATIONS)?;
        let mut app = App {
            data_dir: data_dir.to_path_buf(),
            conn,
            cards: Vec::new(),
        };
        app.seed_cards()?;
        app.cards = app.load_cards()?;
        app.seed_definitions()?;
        if app.count_table("formats")? == 0 {
            app.seed_formats()?;
        }
        app.materialize_files()?;
        Ok(app)
    }

    fn count_table(&self, table: &str) -> Result<i64> {
        let sql = format!("SELECT COUNT(*) FROM {table}");
        let count: i64 = self.conn.query_row(&sql, [], |row| row.get(0))?;
        Ok(count)
    }

    fn seed_cards(&mut self) -> Result<()> {
        if self.count_table("cards")? > 0 {
            return Ok(());
        }
        let cards = parse_oracle_cards(ORACLE_FIXTURE)?;
        let tx = self.conn.unchecked_transaction()?;
        for card in &cards {
            let raw = serde_json::to_string(card)?;
            tx.execute(
                "INSERT OR REPLACE INTO cards(name, raw_json) VALUES (?1, ?2)",
                params![card.name, raw],
            )?;
        }
        tx.commit()?;
        record_provenance(
            &self.data_dir,
            "embedded:fixtures/oracle_cards.json",
            &sha256_hex(ORACLE_FIXTURE.as_bytes()),
            ORACLE_FIXTURE.len(),
        )?;
        Ok(())
    }

    fn load_cards(&self) -> Result<Vec<Card>> {
        let mut stmt = self
            .conn
            .prepare("SELECT raw_json FROM cards ORDER BY rowid")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut cards = Vec::new();
        for raw in rows {
            let raw = raw?;
            cards.push(serde_json::from_str::<Card>(&raw).context("parse stored card")?);
        }
        Ok(cards)
    }

    fn seed_definitions(&mut self) -> Result<()> {
        if self.count_table("format_definitions")? > 0 {
            return Ok(());
        }
        let seeds = [
            ("standard", STANDARD_DEF_FIXTURE, "fixtures/format_definitions/standard.json"),
            ("premodern", PREMODERN_DEF_FIXTURE, "fixtures/format_definitions/premodern.json"),
            ("heirloom", HEIRLOOM_DEF_FIXTURE, "fixtures/format_definitions/heirloom.json"),
        ];
        for (id, raw, fixture_name) in seeds {
            let file: FormatFile =
                serde_json::from_str(raw).map_err(|e| anyhow!("invalid_format: {e}"))?;
            self.upsert_definition(id, &capitalize(id), &file)?;
            record_provenance(
                &self.data_dir,
                &format!("embedded:{fixture_name}"),
                &sha256_hex(raw.as_bytes()),
                raw.len(),
            )?;
        }
        Ok(())
    }

    fn seed_formats(&mut self) -> Result<()> {
        let cards = self.cards.clone();
        let defs = self.list_definition_records()?;
        for def in defs {
            let file = def.file();
            let built = match def.id.as_str() {
                "standard" => build_format(
                    &cards,
                    &file,
                    Some(MAX_USD_PRICE),
                    Some(MAX_TIX_PRICE),
                    None,
                    None,
                    Some("standard"),
                ),
                "heirloom" => build_format_with_thresholds(
                    &cards,
                    &heirloom_price_thresholds(),
                    &file.banned,
                    Some("legacy"),
                ),
                _ => build_format(
                    &cards,
                    &file,
                    Some(MAX_USD_PRICE),
                    Some(MAX_TIX_PRICE),
                    None,
                    None,
                    None,
                ),
            };
            let source = format!("embedded:fixtures/format_definitions/{}.json", def.id);
            self.upsert_format(&def.id, &def.name, &built, &source)?;
        }
        Ok(())
    }

    fn write_definition_file(&self, id: &str, file: &FormatFile) -> Result<()> {
        let dir = self.data_dir.join("format_definitions");
        fs::create_dir_all(&dir)?;
        let text = serde_json::to_string_pretty(file)?;
        let path = dir.join(format!("{id}.json"));
        fs::write(&path, text).with_context(|| format!("write {}", path.display()))?;
        Ok(())
    }

    fn write_format_file(&self, id: &str, file: &FormatFile) -> Result<()> {
        let dir = self.data_dir.join("formats");
        fs::create_dir_all(&dir)?;
        let text = serde_json::to_string_pretty(file)?;
        let path = dir.join(format!("{id}.json"));
        fs::write(&path, text).with_context(|| format!("write {}", path.display()))?;
        Ok(())
    }

    fn materialize_files(&self) -> Result<()> {
        for def in self.list_definition_records()? {
            self.write_definition_file(&def.id, &def.file())?;
        }
        for fmt in self.list_format_records()? {
            self.write_format_file(&fmt.id, &fmt.file())?;
        }
        Ok(())
    }

    pub fn upsert_definition(
        &self,
        id: &str,
        name: &str,
        file: &FormatFile,
    ) -> Result<DefinitionRecord> {
        let id = normalize_format_id(id)?;
        let hash = file.hash()?;
        self.conn.execute(
            "INSERT INTO format_definitions(id, name, file_name, sets_json, cards_json, banned_json, hash, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, datetime('now'))
             ON CONFLICT(id) DO UPDATE SET
               name=excluded.name, file_name=excluded.file_name, sets_json=excluded.sets_json,
               cards_json=excluded.cards_json, banned_json=excluded.banned_json,
               hash=excluded.hash, updated_at=datetime('now')",
            params![
                id,
                name,
                format!("{id}.json"),
                serde_json::to_string(&file.sets)?,
                serde_json::to_string(&file.cards)?,
                serde_json::to_string(&file.banned)?,
                hash
            ],
        )?;
        self.write_definition_file(&id, file)?;
        Ok(DefinitionRecord {
            id,
            name: name.to_string(),
            sets: file.sets.clone(),
            cards: file.cards.clone(),
            banned: file.banned.clone(),
            hash,
        })
    }

    pub fn upsert_format(
        &self,
        id: &str,
        name: &str,
        file: &FormatFile,
        source: &str,
    ) -> Result<FormatRecord> {
        let id = normalize_format_id(id)?;
        let hash = file.hash()?;
        self.conn.execute(
            "INSERT INTO formats(id, name, file_name, sets_json, cards_json, banned_json, source, hash, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, datetime('now'))
             ON CONFLICT(id) DO UPDATE SET
               name=excluded.name, file_name=excluded.file_name, sets_json=excluded.sets_json,
               cards_json=excluded.cards_json, banned_json=excluded.banned_json,
               source=excluded.source, hash=excluded.hash, updated_at=datetime('now')",
            params![
                id,
                name,
                format!("{id}.json"),
                serde_json::to_string(&file.sets)?,
                serde_json::to_string(&file.cards)?,
                serde_json::to_string(&file.banned)?,
                source,
                hash
            ],
        )?;
        self.write_format_file(&id, file)?;
        Ok(FormatRecord {
            id,
            name: name.to_string(),
            sets: file.sets.clone(),
            cards: file.cards.clone(),
            banned: file.banned.clone(),
            source: source.to_string(),
            hash,
        })
    }

    fn row_to_format_record(
        id: String,
        name: String,
        sets_json: String,
        cards_json: String,
        banned_json: String,
        source: String,
        hash: String,
    ) -> Result<FormatRecord> {
        Ok(FormatRecord {
            id,
            name,
            sets: serde_json::from_str(&sets_json).unwrap_or_default(),
            cards: serde_json::from_str(&cards_json).unwrap_or_default(),
            banned: serde_json::from_str(&banned_json).unwrap_or_default(),
            source,
            hash,
        })
    }

    pub fn list_format_records(&self) -> Result<Vec<FormatRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, sets_json, cards_json, banned_json, source, hash
             FROM formats ORDER BY id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, name, sets_json, cards_json, banned_json, source, hash) = row?;
            out.push(Self::row_to_format_record(
                id, name, sets_json, cards_json, banned_json, source, hash,
            )?);
        }
        Ok(out)
    }

    pub fn list_definition_records(&self) -> Result<Vec<DefinitionRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, sets_json, cards_json, banned_json, hash
             FROM format_definitions ORDER BY id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, name, sets_json, cards_json, banned_json, hash) = row?;
            out.push(DefinitionRecord {
                id,
                name,
                sets: serde_json::from_str(&sets_json).unwrap_or_default(),
                cards: serde_json::from_str(&cards_json).unwrap_or_default(),
                banned: serde_json::from_str(&banned_json).unwrap_or_default(),
                hash,
            });
        }
        Ok(out)
    }

    pub fn get_format_record(&self, id: &str) -> Result<FormatRecord> {
        let id = normalize_format_id(id)?;
        let row = self
            .conn
            .query_row(
                "SELECT id, name, sets_json, cards_json, banned_json, source, hash
                 FROM formats WHERE id = ?1",
                params![id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, String>(5)?,
                        row.get::<_, String>(6)?,
                    ))
                },
            )
            .optional()?;
        match row {
            Some((id, name, sets_json, cards_json, banned_json, source, hash)) => {
                Self::row_to_format_record(id, name, sets_json, cards_json, banned_json, source, hash)
            }
            None => Err(anyhow!("format_not_found: {id}")),
        }
    }

    pub fn get_definition_record(&self, id: &str) -> Result<DefinitionRecord> {
        let id = normalize_format_id(id)?;
        let row = self
            .conn
            .query_row(
                "SELECT id, name, sets_json, cards_json, banned_json, hash
                 FROM format_definitions WHERE id = ?1",
                params![id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, String>(5)?,
                    ))
                },
            )
            .optional()?;
        match row {
            Some((id, name, sets_json, cards_json, banned_json, hash)) => Ok(DefinitionRecord {
                id,
                name,
                sets: serde_json::from_str(&sets_json).unwrap_or_default(),
                cards: serde_json::from_str(&cards_json).unwrap_or_default(),
                banned: serde_json::from_str(&banned_json).unwrap_or_default(),
                hash,
            }),
            None => Err(anyhow!("definition_not_found: {id}")),
        }
    }

    pub fn format_file(&self, id: &str) -> Result<FormatFile> {
        Ok(self.get_format_record(id)?.file())
    }

    pub fn format_detail(&self, id: &str) -> Result<Value> {
        Ok(self.get_format_record(id)?.to_value())
    }

    pub fn formats_summary(&self) -> Result<Value> {
        let records = self.list_format_records()?;
        let items: Vec<Value> = records
            .iter()
            .map(|r| {
                json!({
                    "id": r.id,
                    "name": r.name,
                    "sets_count": r.sets.len(),
                    "cards_count": r.cards.len(),
                    "banned_count": r.banned.len(),
                    "source": r.source,
                    "hash": r.hash,
                })
            })
            .collect();
        Ok(json!({"count": items.len(), "formats": items}))
    }

    pub fn definitions_summary(&self) -> Result<Value> {
        let records = self.list_definition_records()?;
        let items: Vec<Value> = records
            .iter()
            .map(|r| {
                json!({
                    "id": r.id,
                    "name": r.name,
                    "sets_count": r.sets.len(),
                    "cards_count": r.cards.len(),
                    "banned_count": r.banned.len(),
                    "hash": r.hash,
                })
            })
            .collect();
        Ok(json!({"count": items.len(), "definitions": items}))
    }

    pub fn format_cards(&self, id: &str) -> Result<Value> {
        let record = self.get_format_record(id)?;
        Ok(json!({
            "format": record.id,
            "name": record.name,
            "count": record.cards.len(),
            "sets": record.sets,
            "cards": record.cards,
            "banned": record.banned,
        }))
    }

    pub fn cards_for_format(&self, id: &str) -> Result<Vec<Card>> {
        let record = self.get_format_record(id)?;
        let by_name: HashMap<String, Card> = self
            .cards
            .iter()
            .map(|c| (c.name.to_lowercase(), c.clone()))
            .collect();
        Ok(record
            .cards
            .iter()
            .filter_map(|name| by_name.get(&name.to_lowercase()).cloned())
            .collect())
    }

    pub fn format_moxfield_csv(&self, id: &str) -> Result<String> {
        let cards = self.cards_for_format(id)?;
        moxfield_csv(&cards)
    }

    pub fn build_format_from_definition(
        &mut self,
        def_id: &str,
        max_usd: Option<f64>,
        max_tix: Option<f64>,
        legality: Option<&str>,
        allowed_rarities: Option<&[String]>,
        banned_override: Option<&[String]>,
    ) -> Result<FormatRecord> {
        let def = self.get_definition_record(def_id)?;
        let built = build_format(
            &self.cards,
            &def.file(),
            max_usd,
            max_tix,
            banned_override,
            allowed_rarities,
            legality,
        );
        let source = format!("definition:{}", def.id);
        self.upsert_format(&def.id, &def.name, &built, &source)
    }

    pub fn build_heirloom_format(&mut self, def_id: &str, id_override: Option<&str>) -> Result<FormatRecord> {
        let def = self.get_definition_record(def_id)?;
        let built = build_format_with_thresholds(
            &self.cards,
            &heirloom_price_thresholds(),
            &def.banned,
            Some("legacy"),
        );
        let id = id_override.unwrap_or(&def.id);
        let name = capitalize(&normalize_format_id(id)?);
        let source = format!("rules:heirloom_thresholds:{}", def.id);
        self.upsert_format(id, &name, &built, &source)
    }

    pub fn build_rarity_format(
        &mut self,
        id: &str,
        percentage: f64,
        legality: &str,
        input_cards: Option<&[Card]>,
        source: &str,
    ) -> Result<(Thresholds, FormatRecord)> {
        let cards: Vec<Card> = input_cards
            .map(|c| c.to_vec())
            .unwrap_or_else(|| self.cards.clone());
        let (thresholds, built) = filter_rarity_percentile(&cards, percentage, legality);
        let name = capitalize(&normalize_format_id(id)?);
        let record = self.upsert_format(id, &name, &built, source)?;
        Ok((thresholds, record))
    }

    pub fn build_all_formats(&mut self, max_usd: f64, max_tix: f64) -> Result<Vec<FormatRecord>> {
        let defs = self.list_definition_records()?;
        let mut out = Vec::new();
        for def in defs {
            let record = if def.id == "heirloom" {
                self.build_heirloom_format(&def.id, None)?
            } else {
                let legality = if def.id == "standard" { Some("standard") } else { None };
                self.build_format_from_definition(
                    &def.id,
                    Some(max_usd),
                    Some(max_tix),
                    legality,
                    None,
                    None,
                )?
            };
            out.push(record);
        }
        Ok(out)
    }

    pub fn percentile_report(
        &self,
        mode: &str,
        percentage: Option<f64>,
        legality: &str,
        input_cards: Option<&[Card]>,
    ) -> Result<Value> {
        let cards: Vec<Card> = input_cards
            .map(|c| c.to_vec())
            .unwrap_or_else(|| self.cards.clone());
        match mode {
            "global" => {
                let pct = percentage.unwrap_or(TARGET_PERCENTAGE);
                let (thresholds, names) = filter_global_percentile(&cards, pct, legality);
                Ok(json!({
                    "mode": "global",
                    "percentage": pct,
                    "legality": legality,
                    "thresholds": thresholds,
                    "count": names.len(),
                    "cards": names,
                }))
            }
            "rarity" => {
                let pct = percentage.unwrap_or(RARITY_TARGET_PERCENTAGE);
                let (thresholds, built) = filter_rarity_percentile(&cards, pct, legality);
                Ok(json!({
                    "mode": "rarity",
                    "percentage": pct,
                    "legality": legality,
                    "thresholds": thresholds,
                    "count": built.cards.len(),
                    "sets": built.sets,
                    "cards": built.cards,
                    "banned": built.banned,
                }))
            }
            other => Err(anyhow!("bad_request: unknown percentile mode '{other}'")),
        }
    }

    pub fn validate(
        &mut self,
        format_id: &str,
        decklist: &str,
        max_deck_usd: Option<f64>,
        max_deck_tix: Option<f64>,
    ) -> Result<ValidationResult> {
        let record = self.get_format_record(format_id)?;
        let legal_cards: HashSet<String> = record.cards.iter().map(|c| c.to_lowercase()).collect();
        let banned_cards: HashSet<String> = record.banned.iter().map(|b| b.to_lowercase()).collect();
        let mut issues = validate_deck(decklist, &legal_cards, &banned_cards);

        let by_name: HashMap<String, &Card> = self
            .cards
            .iter()
            .map(|c| (c.name.to_lowercase(), c))
            .collect();
        let entries = parse_deck_entries(decklist);
        let mut usd = 0.0_f64;
        let mut tix = 0.0_f64;
        let mut priced_cards = 0usize;
        let mut unpriced_cards = 0usize;
        for entry in &entries {
            match by_name.get(&entry.card.to_lowercase()) {
                Some(card) => {
                    let cu = card.usd();
                    let ct = card.tix();
                    if cu.is_finite() && ct.is_finite() {
                        usd += cu * entry.qty as f64;
                        tix += ct * entry.qty as f64;
                        priced_cards += 1;
                    } else {
                        if cu.is_finite() {
                            usd += cu * entry.qty as f64;
                        }
                        if ct.is_finite() {
                            tix += ct * entry.qty as f64;
                        }
                        unpriced_cards += 1;
                    }
                }
                None => unpriced_cards += 1,
            }
        }
        let mut over_usd = false;
        let mut over_tix = false;
        if let Some(limit) = max_deck_usd {
            if usd > limit {
                over_usd = true;
            }
        }
        if let Some(limit) = max_deck_tix {
            if tix > limit {
                over_tix = true;
            }
        }
        if over_usd || over_tix {
            issues.push(DeckIssue {
                card: "deck".to_string(),
                status: "over_budget".to_string(),
            });
        }
        let limits = if max_deck_usd.is_some() || max_deck_tix.is_some() {
            Some(DeckLimits {
                max_usd: max_deck_usd,
                max_tix: max_deck_tix,
                over_budget: over_usd || over_tix,
            })
        } else {
            None
        };

        let result = ValidationResult {
            format: record.id.clone(),
            legal: issues.is_empty(),
            issues: issues.clone(),
            deck_hash: sha256_hex(decklist.as_bytes()),
            cards_checked: entries.len(),
            legal_count: record.cards.len(),
            banned_count: record.banned.len(),
            deck_prices: DeckPrices {
                usd,
                tix,
                priced_cards,
                unpriced_cards,
            },
            limits,
        };
        self.conn.execute(
            "INSERT INTO validations(format_id, deck_hash, legal, issues_json) VALUES (?1, ?2, ?3, ?4)",
            params![
                result.format,
                result.deck_hash,
                if result.legal { 1 } else { 0 },
                serde_json::to_string(&result.issues)?
            ],
        )?;
        Ok(result)
    }

    pub fn check_card(&self, format_id: &str, name: &str) -> Result<Value> {
        let record = self.get_format_record(format_id)?;
        let lower = name.to_lowercase();
        let in_pool = record.cards.iter().any(|c| c.to_lowercase() == lower);
        let banned = record.banned.iter().any(|c| c.to_lowercase() == lower);
        let status = if banned {
            "banned"
        } else if in_pool {
            "legal"
        } else {
            "illegal"
        };
        Ok(json!({
            "format": record.id,
            "card": name,
            "status": status,
            "legal": status == "legal",
            "in_pool": in_pool,
            "banned": banned,
        }))
    }

    pub fn search(&self, query: &str, sort_key: &str, direction: &str, limit: Option<usize>) -> Result<Vec<Card>> {
        search_cards_in(&self.cards, query, sort_key, direction, limit)
    }

    pub fn search_json(
        &self,
        query: &str,
        sort_key: &str,
        direction: &str,
        limit: Option<usize>,
    ) -> Result<Value> {
        if query.trim().is_empty() {
            return Err(anyhow!("bad_query: q is required"));
        }
        let results = self.search(query, sort_key, direction, limit)?;
        Ok(json!({
            "query": query,
            "count": results.len(),
            "results": results,
        }))
    }

    pub fn validations_summary(&self) -> Result<Value> {
        let mut stmt = self.conn.prepare(
            "SELECT id, format_id, deck_hash, legal, issues_json, created_at
             FROM validations ORDER BY id DESC LIMIT 50",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(json!({
                "id": row.get::<_, i64>(0)?,
                "format": row.get::<_, String>(1)?,
                "deck_hash": row.get::<_, String>(2)?,
                "legal": row.get::<_, i64>(3)? != 0,
                "issues": row.get::<_, String>(4)?,
                "created_at": row.get::<_, String>(5)?,
            }))
        })?;
        let mut items = Vec::new();
        for row in rows {
            let mut v = row?;
            if let Some(issues) = v.get("issues").and_then(|x| x.as_str()) {
                let parsed: Value = serde_json::from_str(issues).unwrap_or(json!([]));
                v["issues"] = parsed;
            }
            items.push(v);
        }
        Ok(json!({"count": items.len(), "validations": items}))
    }

    // ------------------------------------------------------------ provenance / import-export

    pub fn import_format_definition(
        &mut self,
        raw: &str,
        source: &str,
        id_override: Option<&str>,
    ) -> Result<DefinitionRecord> {
        let file: FormatFile =
            serde_json::from_str(raw).map_err(|e| anyhow!("invalid_format: {e}"))?;
        let id = if let Some(id) = id_override {
            normalize_format_id(id)?
        } else {
            let name = file
                .sets
                .is_empty()
                .then_some(())
                .map(|_| "imported")
                .unwrap_or("imported");
            normalize_format_id(name)?
        };
        let name = capitalize(&id);
        let record = self.upsert_definition(&id, &name, &file)?;
        record_provenance(&self.data_dir, source, &sha256_hex(raw.as_bytes()), raw.len())?;
        Ok(record)
    }

    pub fn import_format(
        &mut self,
        raw: &str,
        source: &str,
        id_override: Option<&str>,
    ) -> Result<FormatRecord> {
        let file: FormatFile =
            serde_json::from_str(raw).map_err(|e| anyhow!("invalid_format: {e}"))?;
        let id = if let Some(id) = id_override {
            normalize_format_id(id)?
        } else {
            normalize_format_id("imported")?
        };
        let name = capitalize(&id);
        let record = self.upsert_format(&id, &name, &file, source)?;
        record_provenance(&self.data_dir, source, &sha256_hex(raw.as_bytes()), raw.len())?;
        Ok(record)
    }

    pub fn import_csv_format(
        &mut self,
        csv_text: &str,
        source: &str,
        id: &str,
    ) -> Result<FormatRecord> {
        let file = parse_moxfield_csv_to_format(csv_text)?;
        let name = capitalize(&normalize_format_id(id)?);
        let record = self.upsert_format(id, &name, &file, source)?;
        record_provenance(
            &self.data_dir,
            source,
            &sha256_hex(csv_text.as_bytes()),
            csv_text.len(),
        )?;
        Ok(record)
    }

    pub fn import_oracle_cards(&mut self, raw: &str, source: &str) -> Result<usize> {
        let cards = parse_oracle_cards(raw)?;
        let tx = self.conn.unchecked_transaction()?;
        for card in &cards {
            let card_raw = serde_json::to_string(card)?;
            tx.execute(
                "INSERT OR REPLACE INTO cards(name, raw_json) VALUES (?1, ?2)",
                params![card.name, card_raw],
            )?;
        }
        tx.commit()?;
        self.cards = self.load_cards()?;
        record_provenance(&self.data_dir, source, &sha256_hex(raw.as_bytes()), raw.len())?;
        Ok(cards.len())
    }

    pub fn export_state(&self) -> Result<Value> {
        let definitions: Vec<Value> = self
            .list_definition_records()?
            .iter()
            .map(|d| d.to_value())
            .collect();
        let formats: Vec<Value> = self
            .list_format_records()?
            .iter()
            .map(|f| f.to_value())
            .collect();
        let snapshots: Vec<Value> = self.snapshots()?.as_array().cloned().unwrap_or_default();
        Ok(json!({
            "port": PORT_ID,
            "version": port_core::VERSION,
            "format_definitions": definitions,
            "formats": formats,
            "snapshots": snapshots,
        }))
    }

    pub fn import_snapshot(&mut self, raw: &str, source: &str) -> Result<Value> {
        let doc: Value =
            serde_json::from_str(raw).map_err(|e| anyhow!("bad_request: invalid JSON: {e}"))?;
        let obj = doc
            .as_object()
            .ok_or_else(|| anyhow!("bad_request: import payload must be a JSON object"))?;
        let record_hash = sha256_hex(raw.as_bytes());
        let mut result = json!({"imported": true, "source": source, "sha256": record_hash});

        if obj.get("port").and_then(|v| v.as_str()) == Some(PORT_ID) {
            let mut def_count = 0usize;
            let mut fmt_count = 0usize;
            if let Some(defs) = obj.get("format_definitions").and_then(|v| v.as_array()) {
                for item in defs {
                    let id = item
                        .get("id")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| anyhow!("bad_request: definition id required"))?;
                    let file = format_file_from_value(item)?;
                    let name = item
                        .get("name")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| capitalize(&normalize_format_id(id).unwrap_or_default()));
                    self.upsert_definition(id, &name, &file)?;
                    def_count += 1;
                }
            }
            if let Some(fmts) = obj.get("formats").and_then(|v| v.as_array()) {
                for item in fmts {
                    let id = item
                        .get("id")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| anyhow!("bad_request: format id required"))?;
                    let file = format_file_from_value(item)?;
                    let name = item
                        .get("name")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| capitalize(&normalize_format_id(id).unwrap_or_default()));
                    let src = item
                        .get("source")
                        .and_then(|v| v.as_str())
                        .unwrap_or(source)
                        .to_string();
                    self.upsert_format(id, &name, &file, &src)?;
                    fmt_count += 1;
                }
            }
            result["kind"] = json!("state-snapshot");
            result["definitions"] = json!(def_count);
            result["formats"] = json!(fmt_count);
        } else if let Some(kind) = obj.get("kind").and_then(|v| v.as_str()) {
            match kind {
                "format-definition" => {
                    let id = obj
                        .get("id")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| anyhow!("bad_request: definition id required"))?;
                    let file = format_file_from_value(&doc)?;
                    let name = obj
                        .get("name")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| capitalize(&normalize_format_id(id).unwrap_or_default()));
                    self.upsert_definition(id, &name, &file)?;
                    result["kind"] = json!("format-definition");
                    result["id"] = json!(normalize_format_id(id)?);
                }
                "format" | "format-file" => {
                    let id = obj
                        .get("id")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| anyhow!("bad_request: format id required"))?;
                    let file = format_file_from_value(&doc)?;
                    let name = obj
                        .get("name")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| capitalize(&normalize_format_id(id).unwrap_or_default()));
                    self.upsert_format(id, &name, &file, source)?;
                    result["kind"] = json!("format");
                    result["id"] = json!(normalize_format_id(id)?);
                }
                other => return Err(anyhow!("bad_request: unknown import kind '{other}'")),
            }
        } else if obj.get("definition").and_then(|v| v.as_bool()) == Some(true)
            || (obj.get("id").is_none() && obj.get("name").is_some())
        {
            let file = format_file_from_value(&doc)?;
            let id = obj
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("imported");
            let name = obj
                .get("name")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| capitalize(&normalize_format_id(id).unwrap_or_default()));
            self.upsert_definition(id, &name, &file)?;
            result["kind"] = json!("format-definition");
            result["id"] = json!(normalize_format_id(id)?);
        } else if obj.contains_key("sets") || obj.contains_key("cards") || obj.contains_key("banned") {
            let file = format_file_from_value(&doc)?;
            let id = obj
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("imported");
            let name = obj
                .get("name")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| capitalize(&normalize_format_id(id).unwrap_or_default()));
            self.upsert_format(id, &name, &file, source)?;
            result["kind"] = json!("format");
            result["id"] = json!(normalize_format_id(id)?);
        } else {
            return Err(anyhow!("bad_request: unrecognised import payload"));
        }
        record_provenance(&self.data_dir, source, &record_hash, raw.len())?;
        Ok(result)
    }

    // ------------------------------------------------------------ update / snapshots

    fn get_setting(&self, key: &str) -> Result<Option<Value>> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT value_json FROM settings WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()?;
        Ok(raw.and_then(|s| serde_json::from_str(&s).ok()))
    }

    fn set_setting(&self, key: &str, value: &Value) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings(key, value_json) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json",
            params![key, serde_json::to_string(value)?],
        )?;
        Ok(())
    }

    pub fn record_snapshot(
        &self,
        kind: &str,
        name: &str,
        latest_set: Option<&str>,
        payload: &Value,
    ) -> Result<Value> {
        let payload_json = serde_json::to_string(payload)?;
        let hash = sha256_hex(payload_json.as_bytes());
        self.conn.execute(
            "INSERT INTO snapshots(kind, name, latest_set, hash, payload_json)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![kind, name, latest_set, hash, payload_json],
        )?;
        let id = self.conn.last_insert_rowid();
        Ok(json!({
            "id": id,
            "kind": kind,
            "name": name,
            "latest_set": latest_set,
            "hash": hash,
            "created_at": "",
        }))
    }

    pub fn snapshots(&self) -> Result<Value> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, name, latest_set, hash, created_at FROM snapshots ORDER BY id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(json!({
                "id": row.get::<_, i64>(0)?,
                "kind": row.get::<_, String>(1)?,
                "name": row.get::<_, String>(2)?,
                "latest_set": row.get::<_, Option<String>>(3)?,
                "hash": row.get::<_, String>(4)?,
                "created_at": row.get::<_, String>(5)?,
            }))
        })?;
        let mut items = Vec::new();
        for row in rows {
            items.push(row?);
        }
        Ok(json!({"count": items.len(), "snapshots": items}))
    }

    pub fn snapshot_detail(&self, id: i64) -> Result<Value> {
        let row = self
            .conn
            .query_row(
                "SELECT id, kind, name, latest_set, hash, payload_json, created_at
                 FROM snapshots WHERE id = ?1",
                params![id],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, Option<String>>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, String>(5)?,
                        row.get::<_, String>(6)?,
                    ))
                },
            )
            .optional()?;
        match row {
            Some((id, kind, name, latest_set, hash, payload, created_at)) => {
                let payload: Value = serde_json::from_str(&payload).unwrap_or(json!(null));
                Ok(json!({
                    "id": id,
                    "kind": kind,
                    "name": name,
                    "latest_set": latest_set,
                    "hash": hash,
                    "created_at": created_at,
                    "payload": payload,
                }))
            }
            None => Err(anyhow!("snapshot_not_found: {id}")),
        }
    }

    pub fn update_check(
        &mut self,
        sets_raw: Option<&str>,
        source: &str,
        now_date: &str,
        force: bool,
    ) -> Result<Value> {
        let raw = sets_raw.unwrap_or(WHATSINSTANDARD_FIXTURE);
        let doc: Value =
            serde_json::from_str(raw).map_err(|e| anyhow!("invalid_format: {e}"))?;
        record_provenance(
            &self.data_dir,
            source,
            &sha256_hex(raw.as_bytes()),
            raw.len(),
        )?;
        let sets = doc
            .get("sets")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let latest = get_latest_released_set(&sets, now_date).cloned();
        if latest.is_none() && !force {
            return Ok(json!({
                "updated": false,
                "reason": "no_released_sets",
                "latest_set": Value::Null,
                "now": now_date,
            }));
        }
        let latest_name = latest
            .as_ref()
            .and_then(|v| v.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown")
            .to_string();
        let saved = self
            .get_setting("last_updated")?
            .unwrap_or_else(|| json!({"updated_at": null, "latest_set": null}));
        let latest_value = latest.clone().unwrap_or_else(|| json!({"name": latest_name}));
        let should_update = force
            || check_for_update(
                &latest_value,
                &saved,
                UPDATE_THRESHOLD_DAYS,
                now_date,
            );
        if !should_update {
            return Ok(json!({
                "updated": false,
                "reason": "no_update_needed",
                "latest_set": latest_name,
                "saved_latest_set": saved.get("latest_set").cloned().unwrap_or(Value::Null),
                "now": now_date,
            }));
        }

        let rebuilt = self.build_all_formats(MAX_USD_PRICE, MAX_TIX_PRICE)?;
        let summaries: Vec<Value> = rebuilt
            .iter()
            .map(|r| {
                json!({
                    "id": r.id,
                    "name": r.name,
                    "sets": r.sets.len(),
                    "cards": r.cards.len(),
                    "banned": r.banned.len(),
                    "hash": r.hash,
                })
            })
            .collect();
        let payload = json!({
            "latest_set": latest_name,
            "updated_at": now_date,
            "threshold_days": UPDATE_THRESHOLD_DAYS,
            "formats": summaries,
        });
        let snapshot = self.record_snapshot(
            "format-refresh",
            &latest_name,
            Some(&latest_name),
            &payload,
        )?;
        self.set_setting(
            "last_updated",
            &json!({"updated_at": now_date, "latest_set": latest_name}),
        )?;
        Ok(json!({
            "updated": true,
            "reason": if force { "forced" } else { "threshold_met" },
            "latest_set": latest_name,
            "now": now_date,
            "snapshot": snapshot,
            "formats": summaries,
        }))
    }

    pub fn status_summary(&self) -> Result<Value> {
        Ok(json!({
            "port": PORT_ID,
            "cards": self.cards.len(),
            "format_definitions": self.count_table("format_definitions")?,
            "formats": self.count_table("formats")?,
            "snapshots": self.count_table("snapshots")?,
            "validations": self.count_table("validations")?,
            "fixture_hashes": fixture_hashes().iter().map(|(name, hash, bytes)| json!({"name": name, "sha256": hash, "bytes": bytes})).collect::<Vec<_>>(),
        }))
    }

    // ------------------------------------------------------------ UI

    fn format_options(&self, selected: &str) -> Result<String> {
        let formats = self.list_format_records()?;
        let mut out = String::new();
        for fmt in formats {
            let sel = if fmt.id == selected { " selected" } else { "" };
            out.push_str(&format!(
                "\n    <option value=\"{}.json\"{}>\n      {}\n    </option>\n",
                html_escape(&fmt.id),
                sel,
                html_escape(&display_format_name(&fmt.id))
            ));
        }
        Ok(out)
    }

    pub fn render_page(
        &self,
        path: &str,
        query: &HashMap<String, String>,
    ) -> Result<Option<String>> {
        match path {
            "/" | "/search" => {
                let q = query.get("q").cloned().unwrap_or_default();
                let results = if q.trim().is_empty() {
                    Vec::new()
                } else {
                    self.search(&q, "name", "asc", Some(50)).unwrap_or_default()
                };
                let mut rows = String::new();
                for card in &results {
                    rows.push_str(&format!(
                        "  <li>\n    <strong>{}</strong> - {} - {}\n  </li>\n",
                        html_escape(&card.name),
                        html_escape(&card.type_line),
                        html_escape(card.mana_cost.as_deref().unwrap_or(""))
                    ));
                }
                let body = format!(
                    "<h1>MTG Card Search</h1>\n\
                     <form method=\"GET\">\n  \
                     <input type=\"text\" name=\"q\" placeholder=\"Enter Scryfall query...\" value=\"{}\" aria-label=\"Scryfall query\">\n  \
                     <button type=\"submit\">Search</button>\n\
                     </form>\n\n\n\
                     <h2>Results ({})</h2>\n\
                     <ul>\n{}\n</ul>\n",
                    html_escape(&q),
                    results.len(),
                    rows
                );
                Ok(Some(layout("Card Search", &body)))
            }
            "/validator" => {
                let selected = query
                    .get("format")
                    .map(|s| normalize_format_id(s).unwrap_or_else(|_| s.clone()))
                    .unwrap_or_else(|| "standard".to_string());
                let deck = query.get("decklist").cloned().unwrap_or_default();
                Ok(Some(self.render_validator_page(&selected, &deck, None)?))
            }
            "/formats" => {
                let formats = self.list_format_records()?;
                let mut rows = String::new();
                for fmt in formats {
                    rows.push_str(&format!(
                        "<tr><td><a href=\"/format/{}\">{}</a></td><td>{}</td><td>{}</td><td>{}</td></tr>",
                        html_escape(&fmt.id),
                        html_escape(&fmt.name),
                        fmt.sets.len(),
                        fmt.cards.len(),
                        fmt.banned.len()
                    ));
                }
                let body = format!(
                    "<h1>Formats</h1>\n\
                     <table><thead><tr><th>Format</th><th>Sets</th><th>Cards</th><th>Banned</th></tr></thead>\
                     <tbody>{rows}</tbody></table>"
                );
                Ok(Some(layout("Formats", &body)))
            }
            other if other.starts_with("/format/") => {
                let id = &other["/format/".len()..];
                match self.get_format_record(id) {
                    Ok(record) => {
                        let mut cards = String::new();
                        for name in &record.cards {
                            cards.push_str(&format!(
                                "<li>{}</li>\n",
                                html_escape(name)
                            ));
                        }
                        let banned = if record.banned.is_empty() {
                            "<p>No banned cards.</p>".to_string()
                        } else {
                            format!(
                                "<ul>{}</ul>",
                                record
                                    .banned
                                    .iter()
                                    .map(|b| format!("<li>{}</li>\n", html_escape(b)))
                                    .collect::<String>()
                            )
                        };
                        let body = format!(
                            "<h1>{}</h1>\n\
                             <p>hash <code>{}</code> · source <code>{}</code></p>\n\
                             <p><a href=\"/api/formats/{}/csv\">Download Moxfield CSV</a></p>\n\
                             <h2>Legal cards ({})</h2><ul>{cards}</ul>\n\
                             <h2>Banned ({})</h2>{banned}",
                            html_escape(&record.name),
                            html_escape(&record.hash),
                            html_escape(&record.source),
                            html_escape(&record.id),
                            record.cards.len(),
                            record.banned.len()
                        );
                        Ok(Some(layout(&record.name, &body)))
                    }
                    Err(e) if e.to_string().contains("format_not_found") => Ok(None),
                    Err(e) => Err(e),
                }
            }
            _ => Ok(None),
        }
    }

    pub fn render_validator_page(
        &self,
        selected_format: &str,
        deck_text: &str,
        result: Option<&ValidationResult>,
    ) -> Result<String> {
        let options = self.format_options(selected_format)?;
        let output_block = match result {
            None => String::new(),
            Some(res) => {
                let issues: HashMap<String, String> = res
                    .issues
                    .iter()
                    .map(|i| (i.card.to_lowercase(), i.status.clone()))
                    .collect();
                let mut items = String::new();
                for line in deck_text.lines() {
                    let Some(card) = normalize_card_line(line) else { continue };
                    let key = card.to_lowercase();
                    if let Some(status) = issues.get(&key) {
                        items.push_str(&format!(
                            "\n  <li class=\"error\">{} - {}</li>\n",
                            html_escape(&card),
                            html_escape(status)
                        ));
                    } else {
                        items.push_str("\n  <li class=\"ok\"></li>\n");
                    }
                }
                for issue in &res.issues {
                    if issue.card.eq_ignore_ascii_case("deck") {
                        items.push_str(&format!(
                            "\n  <li class=\"error\">{} - {}</li>\n",
                            html_escape(&issue.card),
                            html_escape(&issue.status)
                        ));
                    }
                }
                let list_block = if items.is_empty() {
                    String::new()
                } else {
                    format!("\n<ul>\n{}</ul>\n", items)
                };
                let (class, message) = if res.legal {
                    ("ok", "✅ Your deck is valid.")
                } else {
                    ("error", "❌ Your deck is invalid.")
                };
                format!(
                    "\n\n<h2>Validation Results:</h2>\n{} \n<p class=\"{}\">{}</p>\n",
                    list_block, class, message
                )
            }
        };
        let body = format!(
            "<h1>Deck Validator</h1>\n\
             <form method=\"POST\">\n  \
             <label for=\"format\">Select format:</label>\n  \
             <select name=\"format\" id=\"format\">{options}\n  </select>\n  \
             <a id=\"view-cards-link\" href=\"/format_cards/{}.json\" target=\"_blank\">\n    \
             View allowed cards\n  </a>\n\n  \
             <script>\n    \
             const select = document.getElementById(\"format\");\n    \
             const link = document.getElementById(\"view-cards-link\");\n    \
             select.addEventListener(\"change\", () => {{\n      \
             link.href = \"/format_cards/\" + select.value;\n    }});\n  \
             </script>\n\n  \
             <br>\n  \
             <textarea name=\"decklist\" aria-label=\"Decklist\">{}</textarea><br>\n  \
             <button type=\"submit\">Validate</button>\n\
             </form>\n{}",
            html_escape(selected_format),
            html_escape(deck_text),
            output_block
        );
        Ok(layout("Deck Validator", &body))
    }
}

fn format_file_from_value(v: &Value) -> Result<FormatFile> {
    let obj = v
        .as_object()
        .ok_or_else(|| anyhow!("bad_request: format payload must be an object"))?;
    let list = |key: &str| -> Result<Vec<String>> {
        match obj.get(key) {
            None | Some(Value::Null) => Ok(Vec::new()),
            Some(Value::Array(items)) => Ok(items
                .iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()),
            Some(_) => Err(anyhow!("bad_request: '{key}' must be an array of strings")),
        }
    };
    Ok(FormatFile {
        sets: list("sets")?,
        cards: list("cards")?,
        banned: list("banned")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::tempdir;

    fn test_card(
        name: &str,
        rarity: &str,
        set: &str,
        usd: Option<Value>,
        tix: Option<Value>,
        legalities: &[(&str, &str)],
    ) -> Card {
        Card {
            name: name.to_string(),
            set: set.to_string(),
            set_name: None,
            rarity: rarity.to_string(),
            prices: Prices { usd, tix },
            legalities: legalities
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            colors: Vec::new(),
            color_identity: Vec::new(),
            type_line: String::new(),
            oracle_text: None,
            mana_cost: None,
            cmc: None,
            power: None,
            toughness: None,
            loyalty: None,
            lang: Some("en".to_string()),
            collector_number: None,
            foil: None,
            artist: None,
            reserved: None,
        }
    }

    fn fixture_cards() -> Vec<Card> {
        parse_oracle_cards(ORACLE_FIXTURE).unwrap()
    }

    fn fixture_def(raw: &str) -> FormatFile {
        serde_json::from_str(raw).unwrap()
    }

    #[test]
    fn capitalize_and_normalize_deck_shapes() {
        assert_eq!(capitalize("lightning bolt"), "Lightning Bolt");
        assert_eq!(capitalize("the great aurora"), "The Great Aurora");
        assert_eq!(capitalize("fire-drake of doom"), "Fire-Drake of Doom");
        assert_eq!(capitalize("of shadows"), "Of Shadows");
        assert_eq!(capitalize("a b-c d-e"), "A B-C D-E");

        assert_eq!(normalize_card_line("# This is a comment"), None);
        assert_eq!(normalize_card_line("Deck:"), None);
        assert_eq!(normalize_card_line("Sideboard:"), None);
        assert_eq!(
            normalize_card_line("Sideboard: 3x Lightning Bolt (M11) *promo*"),
            None
        );
        assert_eq!(
            normalize_card_line("2 Shock (SET123)").as_deref(),
            Some("Shock")
        );
        assert_eq!(normalize_card_line("4x Fireball").as_deref(), Some("Fireball"));
        assert_eq!(
            normalize_card_line("   1x Goblin Guide").as_deref(),
            Some("Goblin Guide")
        );
        assert_eq!(normalize_card_line("2x Opt").as_deref(), Some("Opt"));
        assert_eq!(
            normalize_card_line("4 Lightning Bolt (M11) *promo*").as_deref(),
            Some("Lightning Bolt")
        );
        assert_eq!(normalize_card_line(""), None);
    }

    #[test]
    fn validate_deck_flags_banned_and_illegal() {
        let legal: HashSet<String> = ["lightning bolt", "shock", "opt", "black lotus"]
            .into_iter()
            .map(String::from)
            .collect();
        let banned: HashSet<String> = ["black lotus"].into_iter().map(String::from).collect();
        let deck = "# comment\nDeck:\n4 Lightning Bolt\n2 Shock\nBlack Lotus\nOpt\nDark Ritual\n# end\nSideboard:\n";
        let issues = validate_deck(deck, &legal, &banned);
        assert_eq!(
            issues,
            vec![
                DeckIssue {
                    card: "Black Lotus".to_string(),
                    status: "banned".to_string()
                },
                DeckIssue {
                    card: "Dark Ritual".to_string(),
                    status: "illegal".to_string()
                }
            ]
        );

        let legal2: HashSet<String> = ["lightning bolt"].into_iter().map(String::from).collect();
        let banned2: HashSet<String> = ["shock"].into_iter().map(String::from).collect();
        let issues2 = validate_deck("Lightning Bolt\nShock", &legal2, &banned2);
        assert_eq!(issues2.len(), 1);
        assert_eq!(issues2[0].status, "banned");

        let empty_issues = validate_deck(
            "  # Comment line\n4 Lightning Bolt\nDeck:\nSideboard:\n",
            &legal2,
            &HashSet::new(),
        );
        assert!(empty_issues.is_empty());
    }

    #[test]
    fn parse_deck_entries_and_quantities() {
        let entries = parse_deck_entries(
            "4 Lightning Bolt\n2x Opt\nDeck:\n1x Birds of Paradise (LEA)\n# ignore\n1 Counterspell *promo*",
        );
        assert_eq!(
            entries,
            vec![
                DeckEntry {
                    qty: 4,
                    card: "Lightning Bolt".to_string()
                },
                DeckEntry {
                    qty: 2,
                    card: "Opt".to_string()
                },
                DeckEntry {
                    qty: 1,
                    card: "Birds of Paradise".to_string()
                },
                DeckEntry {
                    qty: 1,
                    card: "Counterspell".to_string()
                }
            ]
        );
    }

    #[test]
    fn safe_float_and_percentile_thresholds() {
        assert_eq!(safe_float(Some(&json!(1))), 1.0);
        assert_eq!(safe_float(Some(&json!("2.5"))), 2.5);
        assert!(safe_float(Some(&json!("abc"))).is_infinite());
        assert!(safe_float(None).is_infinite());
        assert!(safe_float(Some(&Value::Null)).is_infinite());

        assert_eq!(get_threshold(&[0.2, 0.5, 1.5], 0.0), Some(0.2));
        assert_eq!(get_threshold(&[0.2, 0.5, 1.5], 0.5), Some(0.5));
        assert_eq!(get_threshold(&[0.2, 0.5, 1.5], 1.0), Some(1.5));
        assert_eq!(get_threshold(&[], 0.5), None);
        assert_eq!(
            get_threshold(
                &[0.05, 0.10, 0.12, 0.15, 3.5, 6.0],
                TARGET_PERCENTAGE
            ),
            Some(6.0)
        );
        assert_eq!(TARGET_PERCENTAGE, 0.9);
        assert_eq!(RARITY_TARGET_PERCENTAGE, 0.8);
    }

    #[test]
    fn card_filter_thresholds_and_rarities() {
        let cards = vec![
            test_card(
                "CardA",
                "common",
                "M21",
                Some(json!(0.5)),
                Some(json!(0.05)),
                &[("standard", "legal")],
            ),
            test_card(
                "CardB",
                "rare",
                "M21",
                Some(json!(1.5)),
                Some(json!(0.15)),
                &[("standard", "legal")],
            ),
            test_card(
                "CardC",
                "common",
                "IKO",
                Some(json!(0.2)),
                Some(json!(0.02)),
                &[("standard", "not_legal")],
            ),
            test_card(
                "CardD",
                "mythic",
                "M21",
                Some(Value::Null),
                Some(Value::Null),
                &[("standard", "legal")],
            ),
            test_card(
                "CardE",
                "common",
                "M21",
                None,
                None,
                &[("standard", "legal")],
            ),
        ];

        let global = compute_thresholds(&cards, 0.5, false);
        assert_eq!(global.mode, "global");
        assert_eq!(global.usd, Some(0.5));
        assert_eq!(global.tix, Some(0.05));
        assert!(global.by_rarity.is_empty());

        let by_rarity = compute_thresholds(&cards, 0.5, true);
        assert_eq!(by_rarity.mode, "rarity");
        assert_eq!(by_rarity.by_rarity["common"].usd, Some(0.2));
        assert_eq!(by_rarity.by_rarity["common"].tix, Some(0.02));
        assert_eq!(by_rarity.by_rarity["rare"].usd, Some(1.5));
        assert_eq!(by_rarity.by_rarity["rare"].tix, Some(0.15));
        assert_eq!(by_rarity.by_rarity["mythic"].usd, None);
        assert_eq!(by_rarity.by_rarity["mythic"].tix, None);

        let mut f = CardFilter {
            usd_threshold: Some(1.0),
            ..Default::default()
        };
        let names: HashSet<String> = f.filter(&cards).iter().map(|c| c.name.clone()).collect();
        assert_eq!(
            names,
            ["CardA", "CardC"].into_iter().map(String::from).collect()
        );

        f = CardFilter {
            tix_threshold: Some(0.1),
            ..Default::default()
        };
        let names: HashSet<String> = f.filter(&cards).iter().map(|c| c.name.clone()).collect();
        assert_eq!(
            names,
            ["CardA", "CardC"].into_iter().map(String::from).collect()
        );

        f = CardFilter {
            legality: Some("standard".to_string()),
            ..Default::default()
        };
        let names: HashSet<String> = f.filter(&cards).iter().map(|c| c.name.clone()).collect();
        assert!(!names.contains("CardC"));
        assert!(names.contains("CardD"));

        f = CardFilter {
            banned: ["CardA", "CardB"]
                .into_iter()
                .map(|s| s.to_lowercase())
                .collect(),
            ..Default::default()
        };
        let names: HashSet<String> = f.filter(&cards).iter().map(|c| c.name.clone()).collect();
        assert_eq!(
            names,
            ["CardC", "CardD", "CardE"]
                .into_iter()
                .map(String::from)
                .collect()
        );

        f = CardFilter {
            allowed_rarities: ["common", "rare"].into_iter().map(String::from).collect(),
            ..Default::default()
        };
        let names: HashSet<String> = f.filter(&cards).iter().map(|c| c.name.clone()).collect();
        assert_eq!(
            names,
            ["CardA", "CardB", "CardC", "CardE"]
                .into_iter()
                .map(String::from)
                .collect()
        );

        f = CardFilter {
            usd_threshold: Some(1.0),
            legality: Some("standard".to_string()),
            allowed_rarities: ["common", "rare"].into_iter().map(String::from).collect(),
            banned: ["CardC".to_string()].into_iter().collect(),
            ..Default::default()
        };
        let names: HashSet<String> = f.filter(&cards).iter().map(|c| c.name.clone()).collect();
        assert_eq!(names, ["CardA"].into_iter().map(String::from).collect());

        let thresholds = compute_thresholds(&cards, 1.0, true);
        let rf = CardFilter {
            price_thresholds: thresholds.by_rarity.clone(),
            ..Default::default()
        };
        let grouped = rf.filter_by_rarity(&cards);
        assert_eq!(
            grouped["common"]
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>(),
            vec!["CardA", "CardC"]
        );
        assert_eq!(grouped["rare"][0].name, "CardB");
        assert_eq!(grouped["mythic"][0].name, "CardD");

        let (sets, legal_names) = rf.filter_sets_and_names(&cards);
        assert_eq!(sets, vec!["IKO".to_string(), "M21".to_string()]);
        assert_eq!(
            legal_names,
            vec![
                "CardA".to_string(),
                "CardB".to_string(),
                "CardC".to_string(),
                "CardD".to_string()
            ]
        );

        let empty_filter = CardFilter::default();
        assert!(empty_filter.filter(&[]).is_empty());
        assert!(empty_filter.filter_by_rarity(&[]).is_empty());
        let (s, n) = empty_filter.filter_sets_and_names(&[]);
        assert!(s.is_empty() && n.is_empty());
    }

    #[test]
    fn build_format_respects_sets_bans_prices_and_legality() {
        let cards = fixture_cards();
        let def = fixture_def(PREMODERN_DEF_FIXTURE);
        let built = build_format(
            &cards,
            &def,
            Some(MAX_USD_PRICE),
            Some(MAX_TIX_PRICE),
            None,
            None,
            None,
        );
        assert_eq!(
            built,
            FormatFile {
                sets: vec!["ICE".to_string(), "LEA".to_string()],
                cards: vec![
                    "Birds of Paradise".to_string(),
                    "Counterspell".to_string(),
                    "Dark Ritual".to_string(),
                    "Lightning Bolt".to_string(),
                    "Swords to Plowshares".to_string(),
                ],
                banned: vec!["Black Lotus".to_string(), "Brainstorm".to_string()],
            }
        );

        let override_banned = vec!["lightning bolt".to_string()];
        let overridden = build_format(
            &cards,
            &def,
            Some(MAX_USD_PRICE),
            Some(MAX_TIX_PRICE),
            Some(&override_banned),
            None,
            None,
        );
        assert_eq!(overridden.banned, vec!["Lightning Bolt".to_string()]);
        assert!(!overridden.cards.contains(&"Lightning Bolt".to_string()));
        assert!(overridden.cards.contains(&"Brainstorm".to_string()));

        let allowed = vec!["common".to_string()];
        let common_only = build_format(
            &cards,
            &def,
            Some(MAX_USD_PRICE),
            Some(MAX_TIX_PRICE),
            None,
            Some(&allowed),
            None,
        );
        assert_eq!(
            common_only.cards,
            vec![
                "Counterspell".to_string(),
                "Dark Ritual".to_string(),
                "Lightning Bolt".to_string()
            ]
        );

        let standard = build_format(
            &cards,
            &FormatFile::default(),
            Some(MAX_USD_PRICE),
            Some(MAX_TIX_PRICE),
            None,
            None,
            Some("standard"),
        );
        assert_eq!(
            standard,
            FormatFile {
                sets: vec!["IKO".to_string(), "M21".to_string()],
                cards: vec![
                    "Forest".to_string(),
                    "Llanowar Elves".to_string(),
                    "Opt".to_string(),
                    "Shock".to_string(),
                ],
                banned: Vec::new(),
            }
        );
    }

    #[test]
    fn heirloom_thresholds_and_filter() {
        let thresholds = heirloom_price_thresholds();
        assert_eq!(thresholds["common"].usd, Some(0.13));
        assert_eq!(thresholds["common"].tix, Some(0.13));
        assert_eq!(thresholds["uncommon"].usd, Some(0.25));
        assert_eq!(thresholds["rare"].usd, Some(0.50));
        assert_eq!(thresholds["mythic"].usd, Some(1.00));

        let cards = fixture_cards();
        let def = fixture_def(HEIRLOOM_DEF_FIXTURE);
        let built = build_format_with_thresholds(
            &cards,
            &thresholds,
            &def.banned,
            Some("legacy"),
        );
        assert_eq!(
            built.cards,
            vec![
                "Birds of Paradise".to_string(),
                "Llanowar Elves".to_string(),
                "Opt".to_string()
            ]
        );
        assert_eq!(
            built.sets,
            vec!["IKO".to_string(), "LEA".to_string(), "M21".to_string()]
        );
        assert_eq!(built.banned, vec!["Black Lotus".to_string()]);
    }

    #[test]
    fn dynamic_percentile_global_and_rarity_rules() {
        let cards = fixture_cards();
        let (global, names) =
            filter_global_percentile(&cards, TARGET_PERCENTAGE, "standard");
        assert_eq!(global.usd, Some(6.0));
        assert_eq!(global.tix, Some(0.5));
        assert_eq!(
            names,
            vec![
                "Fabled Passage".to_string(),
                "Forest".to_string(),
                "Llanowar Elves".to_string(),
                "Opt".to_string(),
                "Shock".to_string(),
                "Uro, Titan of Nature's Wrath".to_string()
            ]
        );

        let (rarity, built) =
            filter_rarity_percentile(&cards, RARITY_TARGET_PERCENTAGE, "standard");
        assert_eq!(rarity.by_rarity["common"].usd, Some(0.15));
        assert_eq!(rarity.by_rarity["common"].tix, Some(0.02));
        assert_eq!(rarity.by_rarity["rare"].usd, Some(3.5));
        assert_eq!(rarity.by_rarity["mythic"].usd, Some(6.0));
        assert_eq!(rarity.by_rarity["basic"].usd, Some(0.05));
        assert_eq!(built.cards.len(), 6);
        assert!(built.cards.contains(&"Fabled Passage".to_string()));
        assert!(built.cards.contains(&"Uro, Titan of Nature's Wrath".to_string()));
        assert!(!built.cards.contains(&"Island".to_string()));
        assert_eq!(
            built.sets,
            vec![
                "ELD".to_string(),
                "IKO".to_string(),
                "M21".to_string(),
                "THB".to_string()
            ]
        );
        assert!(built.banned.is_empty());
    }

    #[test]
    fn moxfield_csv_header_rows_and_roundtrip() {
        let cards = fixture_cards();
        let csv_text = moxfield_csv(&cards).unwrap();
        let mut lines = csv_text.lines();
        assert_eq!(
            lines.next().unwrap(),
            "Count,Name,Edition,Condition,Language,Foil,Collector Number,Alter,Playtest Card,Purchase Price"
        );
        assert!(csv_text.contains("1,Lightning Bolt,lea,,en,No,161,,,0.8\n"));
        assert!(csv_text.contains("1,Snapcaster Mage,isd,,en,Yes,78,,,18.5\n") || csv_text.contains("1,Snapcaster Mage,isd,,en,Yes,78,,,18.50\n"));

        let custom = vec![Card {
            name: "Card Y".to_string(),
            set: String::new(),
            set_name: Some("XYZ".to_string()),
            rarity: "rare".to_string(),
            prices: Prices {
                usd: Some(json!("1.0")),
                tix: None,
            },
            legalities: HashMap::new(),
            colors: Vec::new(),
            color_identity: Vec::new(),
            type_line: String::new(),
            oracle_text: None,
            mana_cost: None,
            cmc: None,
            power: None,
            toughness: None,
            loyalty: None,
            lang: None,
            collector_number: None,
            foil: Some(true),
            artist: None,
            reserved: None,
        }];
        let custom_csv = moxfield_csv(&custom).unwrap();
        assert!(custom_csv.contains("1,Card Y,XYZ,,en,Yes,,,,1.0\n"), "{custom_csv}");

        let parsed = parse_moxfield_csv_to_format(MOXFIELD_COLLECTION_FIXTURE).unwrap();
        assert_eq!(parsed.sets, vec!["ICE".to_string(), "LEA".to_string()]);
        assert_eq!(
            parsed.cards,
            vec!["Brainstorm".to_string(), "Lightning Bolt".to_string()]
        );
        assert!(parsed.banned.is_empty());
    }

    #[test]
    fn build_validator_json_and_threshold_builder() {
        let cards = fixture_cards();
        let banned = vec!["Black Lotus".to_string()];
        let validator = build_validator_json(&cards, &banned);
        assert_eq!(validator.cards.len(), 17);
        assert_eq!(validator.cards[0], "Lightning Bolt");
        assert_eq!(validator.banned, banned);
        let mut sorted_sets = validator.sets.clone();
        sorted_sets.sort();
        assert_eq!(validator.sets, sorted_sets);
        assert!(validator.sets.contains(&"lea".to_string()));

        let thresholds = heirloom_price_thresholds();
        let built = build_format_with_thresholds(&cards, &thresholds, &[], Some("legacy"));
        assert_eq!(
            built.cards,
            vec![
                "Birds of Paradise".to_string(),
                "Llanowar Elves".to_string(),
                "Opt".to_string()
            ]
        );
    }

    #[test]
    fn app_seed_formats_format_files_and_validation() {
        let dir = tempdir().unwrap();
        let mut app = App::open(dir.path()).unwrap();
        let status = app.status_summary().unwrap();
        assert_eq!(status["port"], PORT_ID);
        assert_eq!(status["cards"], 17);
        assert_eq!(status["format_definitions"], 3);
        assert_eq!(status["formats"], 3);

        let premodern = app.format_file("premodern").unwrap();
        assert_eq!(
            premodern,
            FormatFile {
                sets: vec!["ICE".to_string(), "LEA".to_string()],
                cards: vec![
                    "Birds of Paradise".to_string(),
                    "Counterspell".to_string(),
                    "Dark Ritual".to_string(),
                    "Lightning Bolt".to_string(),
                    "Swords to Plowshares".to_string(),
                ],
                banned: vec!["Black Lotus".to_string(), "Brainstorm".to_string()],
            }
        );
        let disk_path = dir.path().join("formats/premodern.json");
        assert!(disk_path.exists());
        let on_disk: FormatFile =
            serde_json::from_str(&fs::read_to_string(&disk_path).unwrap()).unwrap();
        assert_eq!(on_disk, premodern);
        let def_path = dir.path().join("format_definitions/premodern.json");
        assert!(def_path.exists());

        let standard = app.format_file("standard.json").unwrap();
        assert_eq!(
            standard.cards,
            vec![
                "Forest".to_string(),
                "Llanowar Elves".to_string(),
                "Opt".to_string(),
                "Shock".to_string()
            ]
        );
        assert_eq!(standard.sets, vec!["IKO".to_string(), "M21".to_string()]);

        let csv_text = app.format_moxfield_csv("premodern").unwrap();
        assert_eq!(csv_text, EXPECTED_PREMODERN_CSV);

        let valid_deck = "# smoke\nDeck:\n4 Lightning Bolt\n2x Counterspell\n1 Birds of Paradise (LEA) *promo*\n\nSideboard:\n2 Swords to Plowshares\n";
        let result = app.validate("premodern", valid_deck, None, None).unwrap();
        assert!(result.legal, "{:?}", result.issues);
        assert!(result.issues.is_empty());
        assert_eq!(result.cards_checked, 4);
        assert_eq!(result.legal_count, 5);
        assert_eq!(result.banned_count, 2);
        assert_eq!(result.deck_hash.len(), 64);
        assert!((result.deck_prices.usd - 5.65).abs() < 1e-9);
        assert!((result.deck_prices.tix - 0.37).abs() < 1e-9);
        assert_eq!(result.deck_prices.priced_cards, 4);
        assert_eq!(result.deck_prices.unpriced_cards, 0);

        let invalid_deck = "4 Lightning Bolt\n1 Black Lotus\n1 Shock\n1 Not A Card\n";
        let bad = app.validate("premodern", invalid_deck, None, None).unwrap();
        assert!(!bad.legal);
        assert_eq!(bad.issues.len(), 3);
        assert_eq!(bad.issues[0].card, "Black Lotus");
        assert_eq!(bad.issues[0].status, "banned");
        assert_eq!(bad.issues[1].card, "Shock");
        assert_eq!(bad.issues[1].status, "illegal");
        assert_eq!(bad.issues[2].card, "Not A Card");

        let budget = app
            .validate("premodern", valid_deck, Some(1.0), None)
            .unwrap();
        assert!(!budget.legal);
        assert_eq!(budget.issues.last().unwrap().status, "over_budget");
        assert!(budget.limits.unwrap().over_budget);
        let budget_ok = app
            .validate("premodern", valid_deck, Some(100.0), Some(10.0))
            .unwrap();
        assert!(budget_ok.legal);
        assert!(!budget_ok.limits.unwrap().over_budget);

        assert_eq!(app.check_card("premodern", "Black Lotus").unwrap()["status"], "banned");
        assert_eq!(app.check_card("premodern", "Lightning Bolt").unwrap()["status"], "legal");
        assert_eq!(app.check_card("premodern", "Shock").unwrap()["status"], "illegal");
        assert!(app.get_format_record("missing").is_err());
        assert_eq!(app.format_cards("premodern").unwrap()["count"], 5);
        assert_eq!(app.validations_summary().unwrap()["count"], 4);
        let prov = fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap();
        assert!(prov.contains("embedded:fixtures/oracle_cards.json"));
        assert!(prov.contains("embedded:fixtures/format_definitions/premodern.json"));
    }

    #[test]
    fn search_engine_query_grammar() {
        let dir = tempdir().unwrap();
        let app = App::open(dir.path()).unwrap();

        let results = app.search("bolt", "name", "asc", None).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "Lightning Bolt");

        let results = app
            .search(r#"c:r t:instant o:"deals 3 damage" f:modern"#, "name", "asc", None)
            .unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].name, "Lightning Bolt");

        let results = app.search("s:m21", "name", "asc", None).unwrap();
        assert_eq!(
            results.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
            vec!["Forest", "Island", "Llanowar Elves", "Shock"]
        );

        let results = app.search("-s:m21", "name", "asc", None).unwrap();
        assert!(results.iter().all(|c| c.set != "m21"));
        assert_eq!(results.len(), 13);

        let results = app.search("not:t:creature", "name", "asc", None).unwrap();
        assert!(!results.is_empty());
        assert!(results.iter().all(|c| !c.type_line.contains("Creature")));

        let results = app.search("r:rare", "name", "desc", Some(2)).unwrap();
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].name, "Snapcaster Mage");
        assert_eq!(results[1].name, "Fabled Passage");

        let results = app.search("mv:1", "name", "asc", None).unwrap();
        assert!(results.iter().any(|c| c.name == "Opt"));
        assert!(results.iter().all(|c| c.cmc == Some(1.0)));

        assert!(parse_query(r#"o:"unterminated"#).is_err());
        assert!(app.search(r#"o:"unterminated"#, "name", "asc", None).is_err());
        assert!(app.search_json("", "name", "asc", None).is_err());
        assert_eq!(parse_query("o:\"draw a card\"").unwrap()[0].value, "draw a card");
        assert_eq!(parse_query("-c:g not:s:m21").unwrap()[0].negate, true);
        assert_eq!(parse_query("not:t:creature").unwrap()[0].keyword, "t");
    }

    #[test]
    fn update_trigger_days_and_latest_released_set() {
        let doc: Value = serde_json::from_str(WHATSINSTANDARD_FIXTURE).unwrap();
        let sets = doc["sets"].as_array().unwrap();
        assert_eq!(
            get_latest_released_set(sets, "2026-12-22").unwrap()["name"],
            "Threshold Set"
        );
        assert_eq!(
            get_latest_released_set(sets, "2024-06-01").unwrap()["name"],
            "Ancient Set"
        );
        assert!(get_latest_released_set(sets, "2023-01-01").is_none());

        assert_eq!(days_between("2026-12-01", "2026-12-22"), Some(21));
        assert_eq!(days_between("2026-12-01", "2026-12-10"), Some(9));
        assert_eq!(UPDATE_THRESHOLD_DAYS, 14);

        let latest = json!({
            "name": "Threshold Set",
            "enterDate": {"exact": "2026-12-01T00:00:00+00:00"}
        });
        assert!(check_for_update(
            &latest,
            &json!({"updated_at": null, "latest_set": null}),
            UPDATE_THRESHOLD_DAYS,
            "2026-12-22"
        ));
        assert!(!check_for_update(
            &latest,
            &json!({"updated_at": "2026-12-20", "latest_set": "Threshold Set"}),
            UPDATE_THRESHOLD_DAYS,
            "2026-12-22"
        ));
        assert!(check_for_update(
            &latest,
            &json!({"updated_at": "2026-12-20", "latest_set": "Ancient Set"}),
            UPDATE_THRESHOLD_DAYS,
            "2026-12-22"
        ));
        assert!(!check_for_update(
            &latest,
            &json!({"updated_at": "2026-12-20", "latest_set": "Ancient Set"}),
            UPDATE_THRESHOLD_DAYS,
            "2026-12-10"
        ));
        assert!(!check_for_update(
            &json!({"enterDate": {"exact": "2026-12-01T00:00:00+00:00"}}),
            &json!({"updated_at": "2026-12-20", "latest_set": "Ancient Set"}),
            UPDATE_THRESHOLD_DAYS,
            "2026-12-22"
        ));
        assert!(!check_for_update(
            &json!({"name": "Threshold Set"}),
            &json!({"updated_at": "2026-12-20", "latest_set": "Ancient Set"}),
            UPDATE_THRESHOLD_DAYS,
            "2026-12-22"
        ));
        assert_eq!(parse_date_prefix("2026-12-22T10:00:00Z").unwrap().day, 22);
        assert!(parse_date_prefix("not-a-date").is_none());
        assert_eq!(today_utc().len(), 10);
    }

    #[test]
    fn update_check_snapshots_and_refresh_loop() {
        let dir = tempdir().unwrap();
        let mut app = App::open(dir.path()).unwrap();
        let first = app
            .update_check(
                None,
                "embedded:fixtures/whatsinstandard.json",
                "2026-12-22",
                false,
            )
            .unwrap();
        assert_eq!(first["updated"], true);
        assert_eq!(first["latest_set"], "Threshold Set");
        assert_eq!(first["reason"], "threshold_met");
        assert_eq!(first["snapshot"]["hash"].as_str().unwrap().len(), 64);
        assert_eq!(first["formats"].as_array().unwrap().len(), 3);
        assert_eq!(app.snapshots().unwrap()["count"], 1);

        let second = app
            .update_check(
                None,
                "embedded:fixtures/whatsinstandard.json",
                "2026-12-22",
                false,
            )
            .unwrap();
        assert_eq!(second["updated"], false);
        assert_eq!(second["reason"], "no_update_needed");
        assert_eq!(second["saved_latest_set"], "Threshold Set");

        let forced = app
            .update_check(
                None,
                "embedded:fixtures/whatsinstandard.json",
                "2026-12-22",
                true,
            )
            .unwrap();
        assert_eq!(forced["updated"], true);
        assert_eq!(forced["reason"], "forced");
        assert_eq!(app.snapshots().unwrap()["count"], 2);
        let detail = app.snapshot_detail(1).unwrap();
        assert_eq!(detail["kind"], "format-refresh");
        assert_eq!(detail["hash"].as_str().unwrap().len(), 64);
        assert!(app.snapshot_detail(99).is_err());

        let premodern = app.format_file("premodern").unwrap();
        assert_eq!(premodern.cards.len(), 5);

        let none = app
            .update_check(Some(r#"{"sets":[]}"#), "test:empty", "2026-12-22", false)
            .unwrap();
        assert_eq!(none["updated"], false);
        assert_eq!(none["reason"], "no_released_sets");

        let prov = fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap();
        assert!(prov.contains("embedded:fixtures/whatsinstandard.json"));
        assert!(prov.contains("test:empty"));
    }

    #[test]
    fn format_import_export_roundtrip_and_provenance() {
        let dir = tempdir().unwrap();
        let mut app = App::open(dir.path()).unwrap();
        let raw_def = r#"{"sets":["m21"],"cards":[],"banned":["Shock"]}"#;
        let def = app
            .import_format_definition(raw_def, "test:def", Some("custom"))
            .unwrap();
        assert_eq!(def.id, "custom");
        assert_eq!(def.banned, vec!["Shock".to_string()]);
        let built = app
            .build_format_from_definition(
                "custom",
                Some(MAX_USD_PRICE),
                Some(MAX_TIX_PRICE),
                Some("standard"),
                None,
                None,
            )
            .unwrap();
        assert_eq!(built.id, "custom");
        assert_eq!(built.banned, vec!["Shock".to_string()]);
        assert_eq!(
            built.cards,
            vec!["Forest".to_string(), "Llanowar Elves".to_string()]
        );
        assert_eq!(built.sets, vec!["M21".to_string()]);

        let imported_csv = app
            .import_csv_format(MOXFIELD_COLLECTION_FIXTURE, "test:csv", "collection")
            .unwrap();
        assert_eq!(imported_csv.sets, vec!["ICE".to_string(), "LEA".to_string()]);
        assert_eq!(
            imported_csv.cards,
            vec!["Brainstorm".to_string(), "Lightning Bolt".to_string()]
        );

        let exported = app.export_state().unwrap();
        assert_eq!(exported["port"], PORT_ID);
        assert!(exported["format_definitions"].as_array().unwrap().len() >= 4);
        assert!(exported["formats"].as_array().unwrap().len() >= 5);
        let exported_text = serde_json::to_string(&exported).unwrap();

        let dir2 = tempdir().unwrap();
        let mut app2 = App::open(dir2.path()).unwrap();
        let imported = app2
            .import_snapshot(&exported_text, "test:state")
            .unwrap();
        assert_eq!(imported["imported"], true);
        assert_eq!(imported["kind"], "state-snapshot");
        assert_eq!(app2.get_format_record("custom").unwrap().cards, built.cards);
        assert_eq!(
            app2.get_format_record("collection").unwrap().cards,
            vec!["Brainstorm".to_string(), "Lightning Bolt".to_string()]
        );
        assert_eq!(
            app2.get_definition_record("custom").unwrap().banned,
            vec!["Shock".to_string()]
        );

        let single = app2
            .import_snapshot(
                r#"{"kind":"format","id":"onefmt","sets":["LEA"],"cards":["Lightning Bolt"],"banned":[]}"#,
                "test:single",
            )
            .unwrap();
        assert_eq!(single["kind"], "format");
        assert_eq!(single["id"], "onefmt");
        assert_eq!(app2.format_file("onefmt").unwrap().cards, vec!["Lightning Bolt"]);

        let single_def = app2
            .import_snapshot(
                r#"{"kind":"format-definition","id":"onedef","sets":["LEA"],"banned":["Black Lotus"]}"#,
                "test:defjson",
            )
            .unwrap();
        assert_eq!(single_def["kind"], "format-definition");
        assert_eq!(
            app2.get_definition_record("onedef").unwrap().banned,
            vec!["Black Lotus".to_string()]
        );

        assert!(app2.import_snapshot("[1,2,3]", "test:bad").is_err());
        assert!(app2.import_snapshot(r#"{"kind":"nonsense"}"#, "test:bad").is_err());

        let prov = fs::read_to_string(dir2.path().join("provenance.jsonl")).unwrap();
        assert!(prov.contains("test:state"));
        assert!(prov.contains("test:single"));
        assert!(prov.contains(&sha256_hex(exported_text.as_bytes())));
        let prov1 = fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap();
        assert!(prov1.contains("test:def"));
        assert!(prov1.contains("test:csv"));
    }

    #[test]
    fn percentile_report_and_build_rarity_format() {
        let dir = tempdir().unwrap();
        let mut app = App::open(dir.path()).unwrap();
        let report = app
            .percentile_report("global", Some(TARGET_PERCENTAGE), "standard", None)
            .unwrap();
        assert_eq!(report["mode"], "global");
        assert_eq!(report["thresholds"]["usd"], 6.0);
        assert_eq!(report["thresholds"]["tix"], 0.5);
        assert_eq!(report["count"], 6);

        let rarity = app
            .percentile_report("rarity", Some(RARITY_TARGET_PERCENTAGE), "standard", None)
            .unwrap();
        assert_eq!(rarity["thresholds"]["by_rarity"]["common"]["usd"], 0.15);
        assert_eq!(rarity["count"], 6);

        let (thresholds, record) = app
            .build_rarity_format(
                "rarity_percentile",
                RARITY_TARGET_PERCENTAGE,
                "standard",
                None,
                "rules:rarity_percentile",
            )
            .unwrap();
        assert_eq!(thresholds.by_rarity["common"].usd, Some(0.15));
        assert_eq!(record.id, "rarity_percentile");
        assert_eq!(record.cards.len(), 6);
        assert!(app
            .percentile_report("bogus", None, "standard", None)
            .is_err());
    }

    #[test]
    fn ui_pages_render_core_routes_and_escape() {
        let dir = tempdir().unwrap();
        let mut app = App::open(dir.path()).unwrap();
        let mut q = HashMap::new();
        let home = app.render_page("/", &q).unwrap().unwrap();
        assert!(home.contains("<form"));
        assert!(home.contains("<title>🐴 MTG Tool</title>"));
        assert!(home.contains("<meta name=\"viewport\""));
        assert!(home.contains("<nav>"));
        assert!(home.contains("Card Search"));
        assert!(home.contains("Deck Validator"));
        assert!(home.contains("MTG Card Search"));
        assert!(home.contains("Enter Scryfall query..."));
        assert!(home.contains("aria-label=\"Scryfall query\""));
        assert!(!home.contains("Formats</a>"));
        assert!(home.contains("<main>"));
        q.insert("q".to_string(), "bolt".to_string());
        let search = app.render_page("/search", &q).unwrap().unwrap();
        assert!(search.contains("<strong>Lightning Bolt</strong> - Instant - {R}"));
        assert!(search.contains("Results (1)"));
        assert!(search.contains("<html"));
        q.insert("q".to_string(), "o:\"unterminated".to_string());
        let bad_search = app.render_page("/search", &q).unwrap().unwrap();
        assert!(bad_search.contains("Results (0)"));

        q.clear();
        let validator = app.render_page("/validator", &q).unwrap().unwrap();
        assert!(validator.contains("<select"));
        assert!(validator.contains("Select format:"));
        assert!(validator.contains("value=\"premodern.json\""));
        assert!(validator.contains("value=\"standard.json\" selected"));
        assert!(validator.contains("View allowed cards"));
        assert!(validator.contains("/format_cards/standard.json"));
        assert!(validator.contains("target=\"_blank\""));
        assert!(validator.contains("aria-label=\"Decklist\""));
        assert!(validator.contains("<textarea"));
        q.insert("format".to_string(), "premodern.json".to_string());
        let validator_pre = app.render_page("/validator", &q).unwrap().unwrap();
        assert!(validator_pre.contains("value=\"premodern.json\" selected"));
        assert!(validator_pre.contains("/format_cards/premodern.json"));

        q.clear();
        let formats = app.render_page("/formats", &q).unwrap().unwrap();
        assert!(formats.contains("Premodern"));
        let detail = app.render_page("/format/premodern", &q).unwrap().unwrap();
        assert!(detail.contains("Lightning Bolt"));
        assert!(detail.contains("Black Lotus"));
        assert!(app.render_page("/no-such-page", &q).unwrap().is_none());
        assert!(app.render_page("/format/missing", &q).unwrap().is_none());

        let deck = "4 Lightning Bolt\n1 Black Lotus\n1 Shock\n";
        let result = app.validate("premodern", deck, None, None).unwrap();
        let rendered = app
            .render_validator_page("premodern", deck, Some(&result))
            .unwrap();
        assert!(rendered.contains("Validation Results:"));
        assert!(rendered.contains("<li class=\"error\">Black Lotus - banned</li>"));
        assert!(rendered.contains("<li class=\"error\">Shock - illegal</li>"));
        assert!(rendered.contains("<p class=\"error\">❌ Your deck is invalid.</p>"));

        let good_deck = "4 Lightning Bolt\n";
        let good = app.validate("premodern", good_deck, None, None).unwrap();
        let rendered_ok = app
            .render_validator_page("premodern", good_deck, Some(&good))
            .unwrap();
        assert!(rendered_ok.contains("<li class=\"ok\"></li>"));
        assert!(rendered_ok.contains("<p class=\"ok\">✅ Your deck is valid.</p>"));
        assert!(!rendered_ok.contains("Deck is legal"));

        let empty = app.validate("premodern", "", None, None).unwrap();
        let rendered_empty = app
            .render_validator_page("premodern", "", Some(&empty))
            .unwrap();
        assert!(rendered_empty.contains("<p class=\"ok\">✅ Your deck is valid.</p>"));
        assert!(!rendered_empty.contains("Validation Results:</h2>\n<ul>"));

        assert_eq!(html_escape(r#"<a href="x">&'"#), "&lt;a href=&quot;x&quot;&gt;&amp;&#39;");
    }

    #[test]
    fn fixture_hashes_are_stable_and_hex() {
        let hashes = fixture_hashes();
        assert_eq!(hashes.len(), 7);
        for (_, hash, bytes) in &hashes {
            assert_eq!(hash.len(), 64);
            assert!(hash.chars().all(|c| c.is_ascii_hexdigit()));
            assert!(*bytes > 0);
        }
        let oracle = hashes
            .iter()
            .find(|(name, _, _)| name == "fixtures/oracle_cards.json")
            .unwrap();
        assert_eq!(oracle.1, sha256_hex(ORACLE_FIXTURE.as_bytes()));
        assert_eq!(oracle.2, ORACLE_FIXTURE.len());
    }
}
