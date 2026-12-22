//! P34 — clean-room single-binary parity port of taw/magic-preconstructed-decks
//! (precon dataset schema, plain-text decklist parser/validator, browse/search,
//! export and precon-only card pools).
//!
//! Data comes only from the embedded committed clean-room fixtures and user-supplied
//! files/imports. No Ruby runtime, no network client, no scraping, no invented deck data.
//! Every seed/import is SHA-256 hashed and appended to `<data-dir>/provenance.jsonl`.

use anyhow::{anyhow, bail, Context, Result};
use port_core::{open_db, record_provenance, sha256_hex, VERSION};
use rusqlite::types::Value as SqlValue;
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub const PORT_ID: &str = "p34-magic-preconstructed-decks";
const DEFAULT_LIMIT: i64 = 100;
const POOL_DEFAULT_LIMIT: i64 = 200;
const MAX_LIMIT: i64 = 1000;
const DECKS_FOLDER: &str = "data";

const FIXTURE_M21: &[u8] = include_bytes!("../fixtures/precons_m21.json");
const FIXTURE_EXTRA: &[u8] = include_bytes!("../fixtures/precons_extra.json");
const FIXTURE_ENCHANTRESS_TXT: &[u8] = include_bytes!("../fixtures/decklists/enchantress_rubinia.txt");
const FIXTURE_CALL_TXT: &[u8] = include_bytes!("../fixtures/decklists/call_of_the_kor.txt");
const FIXTURE_SETS: &[u8] = include_bytes!("../fixtures/sets.json");
const FIXTURE_DECK_TYPES: &[u8] = include_bytes!("../fixtures/deck_types.json");
const FIXTURE_VALID_NAMES: &[u8] = include_bytes!("../fixtures/valid_card_names.txt");
const MIGRATION_INIT: &str = include_str!("../migrations/0001_init.sql");

const DECK_COLS: &str = "id, name, formatted_name, type, category, format, set_code, set_code_upper, set_name, release_date, cards_json, sideboard_json, commander_json, extra_json, main_count, sideboard_count, commander_count, source_url, display, languages, origin, deck_sha256";

pub const EMBEDDED_DECKLISTS: &[(&str, &str, &str, &[u8])] = &[
    (
        "advanced",
        "sth",
        "Call of the Kor - Advanced Deck.txt",
        FIXTURE_CALL_TXT,
    ),
    (
        "cmd-mtgo",
        "td0",
        "Enchantress Rubinia.txt",
        FIXTURE_ENCHANTRESS_TXT,
    ),
];

pub fn fixture_hashes() -> Vec<(String, String, usize)> {
    [
        ("fixtures/precons_m21.json", FIXTURE_M21),
        ("fixtures/precons_extra.json", FIXTURE_EXTRA),
        ("fixtures/decklists/enchantress_rubinia.txt", FIXTURE_ENCHANTRESS_TXT),
        ("fixtures/decklists/call_of_the_kor.txt", FIXTURE_CALL_TXT),
        ("fixtures/sets.json", FIXTURE_SETS),
        ("fixtures/deck_types.json", FIXTURE_DECK_TYPES),
        ("fixtures/valid_card_names.txt", FIXTURE_VALID_NAMES),
    ]
    .iter()
    .map(|(name, bytes)| (name.to_string(), sha256_hex(bytes), bytes.len()))
    .collect()
}

/// Upstream-style deck name slug (lowercase, spaces/hyphens -> underscores, keep [a-z0-9_]).
pub fn format_deck_name(name: &str) -> String {
    let lowered = name.to_lowercase();
    let replaced = lowered.replace(' ', "_").replace('-', "_");
    replaced
        .chars()
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_')
        .collect()
}

fn safe_component(part: &str) -> bool {
    !part.is_empty()
        && part != "."
        && part != ".."
        && !part.contains('/')
        && !part.contains('\\')
        && !part.contains('\0')
}

// ---------------------------------------------------------------------------
// Embedded metadata: sets + deck types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct SetInfo {
    pub code: String,
    pub name: String,
    pub symbol_note: String,
}

#[derive(Debug, Clone)]
pub struct SetCatalog {
    pub sets: BTreeMap<String, SetInfo>,
    pub symbol_note: String,
}

pub fn embedded_set_catalog() -> Result<SetCatalog> {
    let doc: Value = serde_json::from_slice(FIXTURE_SETS)
        .context("parse embedded fixtures/sets.json")?;
    let mut sets = BTreeMap::new();
    let obj = doc
        .get("sets")
        .and_then(|v| v.as_object())
        .ok_or_else(|| anyhow!("fixtures/sets.json missing sets object"))?;
    for (code, name) in obj {
        let name = name
            .as_str()
            .ok_or_else(|| anyhow!("fixtures/sets.json set {code} name must be string"))?;
        sets.insert(
            code.to_lowercase(),
            SetInfo {
                code: code.to_lowercase(),
                name: name.to_string(),
                symbol_note: doc
                    .get("symbol_note")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
            },
        );
    }
    Ok(SetCatalog {
        sets,
        symbol_note: doc
            .get("symbol_note")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
    })
}

#[derive(Debug, Clone)]
pub enum SizeRule {
    Any,
    Exact(i64),
    OneOf(Vec<i64>),
}

#[derive(Debug, Clone)]
pub struct DeckType {
    pub key: String,
    pub name: String,
    pub category: Option<String>,
    pub format: Option<String>,
    pub sections: Vec<(String, SizeRule)>,
}

pub fn embedded_deck_types() -> Result<BTreeMap<String, DeckType>> {
    let doc: Value = serde_json::from_slice(FIXTURE_DECK_TYPES)
        .context("parse embedded fixtures/deck_types.json")?;
    let obj = doc
        .get("types")
        .and_then(|v| v.as_object())
        .ok_or_else(|| anyhow!("fixtures/deck_types.json missing types object"))?;
    let mut out = BTreeMap::new();
    for (key, def) in obj {
        let name = def
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or(key)
            .to_string();
        let category = def
            .get("category")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let format = def
            .get("format")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let mut sections = Vec::new();
        if let Some(map) = def.get("sections").and_then(|v| v.as_object()) {
            for (section, rule) in map {
                let r = match rule {
                    Value::String(s) if s == "any" => SizeRule::Any,
                    Value::Number(n) => SizeRule::Exact(
                        n.as_i64()
                            .ok_or_else(|| anyhow!("bad section size for {key}/{section}"))?,
                    ),
                    Value::Array(items) => {
                        let mut vals = Vec::new();
                        for item in items {
                            vals.push(
                                item.as_i64()
                                    .ok_or_else(|| anyhow!("bad section size range for {key}/{section}"))?,
                            );
                        }
                        SizeRule::OneOf(vals)
                    }
                    _ => bail!("bad section rule for {key}/{section}"),
                };
                sections.push((section.clone(), r));
            }
        }
        out.insert(
            key.clone(),
            DeckType {
                key: key.clone(),
                name,
                category,
                format,
                sections,
            },
        );
    }
    Ok(out)
}

impl DeckType {
    pub fn validate(
        &self,
        section_sizes: &BTreeMap<String, i64>,
        label: &str,
    ) -> Vec<String> {
        let mut errs = Vec::new();
        for (section, size) in section_sizes {
            if *size == 0 {
                continue; // allow extra sections if they're only tokens
            }
            if !self.sections.iter().any(|(name, _)| name == section) {
                errs.push(format!(
                    "{label} of type {} has unexpected section {section}",
                    self.name
                ));
            }
        }
        for (section, rule) in &self.sections {
            let size = if section == "Main Deck + Commander" {
                section_sizes.get("Main Deck").copied().unwrap_or(0)
                    + section_sizes.get("Commander").copied().unwrap_or(0)
            } else {
                section_sizes.get(section).copied().unwrap_or(0)
            };
            let ok = match rule {
                SizeRule::Any => true,
                SizeRule::Exact(n) => *n == size,
                SizeRule::OneOf(vals) => vals.contains(&size),
            };
            if !ok {
                let expected = match rule {
                    SizeRule::Any => "any".to_string(),
                    SizeRule::Exact(n) => n.to_string(),
                    SizeRule::OneOf(vals) => format!("{vals:?}"),
                };
                errs.push(format!(
                    "{label} of type {} section {section} has invalid size {size}, should be {expected}",
                    self.name
                ));
            }
        }
        errs
    }
}

// ---------------------------------------------------------------------------
// Plain-text decklist parser (upstream data/<type>/<set>/<Deck>.txt format)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct TextCard {
    pub name: String,
    pub count: i64,
    pub set: Option<String>,
    pub number: Option<String>,
    pub foil: bool,
    pub token: bool,
    pub etched: bool,
}

impl TextCard {
    fn key_without_count(&self) -> String {
        format!(
            "{}\u{1f}{:?}\u{1f}{:?}\u{1f}{}\u{1f}{}\u{1f}{}",
            self.name, self.set, self.number, self.foil, self.token, self.etched
        )
    }

    fn upstream_json(&self) -> Value {
        let mut obj = Map::new();
        obj.insert("name".into(), json!(self.name));
        obj.insert("count".into(), json!(self.count));
        if let Some(set) = &self.set {
            obj.insert("set".into(), json!(set));
        }
        if let Some(number) = &self.number {
            obj.insert("number".into(), json!(number));
        }
        if self.foil {
            obj.insert("foil".into(), json!(true));
        }
        if self.token {
            obj.insert("token".into(), json!(true));
        }
        if self.etched {
            obj.insert("etched".into(), json!(true));
        }
        Value::Object(obj)
    }

    pub fn canonical_json(&self, default_set: &str) -> Value {
        let set_code = self
            .set
            .as_deref()
            .unwrap_or(default_set)
            .to_lowercase();
        let number = self.number.clone().unwrap_or_else(|| "*".to_string());
        let mut obj = Map::new();
        obj.insert("name".into(), json!(self.name));
        obj.insert("set_code".into(), json!(set_code));
        obj.insert("number".into(), json!(number));
        obj.insert("count".into(), json!(self.count));
        obj.insert("foil".into(), json!(self.foil));
        if self.etched {
            obj.insert("etched".into(), json!(true));
        }
        if self.token {
            obj.insert("token".into(), json!(true));
        }
        Value::Object(obj)
    }
}

#[derive(Debug, Clone, Default)]
pub struct TextDeck {
    pub name: Option<String>,
    pub source: Option<String>,
    pub release_date: Option<String>,
    pub display: Option<String>,
    pub languages: Option<String>,
    pub sections: Vec<(String, Vec<TextCard>)>,
    pub name_lines: usize,
    pub source_lines: usize,
}

impl TextDeck {
    fn push_card(&mut self, section: &str, card: TextCard) {
        if let Some((_, cards)) = self.sections.iter_mut().find(|(s, _)| s == section) {
            cards.push(card);
        } else {
            self.sections.push((section.to_string(), vec![card]));
        }
    }

    pub fn section(&self, name: &str) -> &[TextCard] {
        self.sections
            .iter()
            .find(|(s, _)| s == name)
            .map(|(_, cards)| cards.as_slice())
            .unwrap_or(&[])
    }

    pub fn section_sizes(&self) -> BTreeMap<String, i64> {
        let mut out = BTreeMap::new();
        for (section, cards) in &self.sections {
            let size: i64 = cards
                .iter()
                .filter(|c| !c.token)
                .map(|c| c.count)
                .sum();
            out.insert(section.clone(), size);
        }
        out
    }

    /// Upstream `merge_duplicates`: same card sans count within a section sums counts.
    pub fn merge_duplicates(&mut self) {
        for (_, cards) in &mut self.sections {
            let mut order: Vec<String> = Vec::new();
            let mut map: HashMap<String, TextCard> = HashMap::new();
            for card in cards.iter() {
                let key = card.key_without_count();
                if let Some(existing) = map.get_mut(&key) {
                    existing.count += card.count;
                } else {
                    order.push(key.clone());
                    map.insert(key, card.clone());
                }
            }
            *cards = order
                .into_iter()
                .filter_map(|k| map.remove(&k))
                .collect();
        }
    }

    pub fn upstream_cards_json(&self, merged: bool) -> Value {
        let mut deck = self.clone();
        if merged {
            deck.merge_duplicates();
        }
        let mut map = Map::new();
        for (section, cards) in &deck.sections {
            map.insert(
                section.clone(),
                Value::Array(cards.iter().map(TextCard::upstream_json).collect()),
            );
        }
        Value::Object(map)
    }
}

fn strip_tag_ci(text: &mut String, tag: &str) -> bool {
    let lower = text.to_lowercase();
    if let Some(pos) = lower.find(tag) {
        text.replace_range(pos..pos + tag.len(), "");
        return true;
    }
    false
}

fn rtrim_chars<'a>(s: &'a str, chars: &[char]) -> &'a str {
    s.trim_end_matches(chars)
}

/// Parse one upstream plain-text decklist. `label` is used in error messages only.
pub fn parse_deck_text(text: &str, label: &str) -> Result<TextDeck> {
    let mut deck = TextDeck::default();
    let mut section = "Main Deck".to_string();
    for raw_line in text.lines() {
        let line = raw_line.trim_end();
        if line.trim().is_empty() {
            continue;
        }
        let trimmed_start = line.trim_start();
        if let Some(rest) = trimmed_start.strip_prefix("//") {
            let rest = rest.trim_start();
            let (key, value) = match rest.split_once(':') {
                Some((k, v)) => (k.trim(), v.trim()),
                None => (rest.trim(), ""),
            };
            match key.to_uppercase().as_str() {
                "DATE" => {
                    if !value.is_empty() && value != "-" {
                        deck.release_date = Some(value.to_string());
                    }
                }
                "NAME" => {
                    deck.name_lines += 1;
                    deck.name = Some(value.to_string());
                }
                "SOURCE" => {
                    deck.source_lines += 1;
                    if deck.source.is_none() {
                        deck.source = Some(value.to_string());
                    }
                }
                "DISPLAY" => {
                    deck.display = Some(match deck.display.take() {
                        Some(prev) => format!("{prev}\n{value}"),
                        None => value.to_string(),
                    });
                }
                "LANGUAGES" | "LANGUAGE" => {
                    deck.languages = Some(value.to_string());
                }
                _ => {}
            }
            continue;
        }
        let stripped = line.trim();
        if matches!(
            stripped,
            "Main Deck" | "Sideboard" | "Display Commander" | "Commander" | "Planar Deck"
                | "Scheme Deck" | "Tokens"
        ) {
            section = stripped.to_string();
            continue;
        }
        let mut card_line = line.to_string();
        let mut target = section.clone();
        if let Some(rest) = card_line.strip_prefix("COMMANDER:") {
            if rest.starts_with(' ') || rest.starts_with('\t') {
                card_line = rest.trim_start().to_string();
                target = "Commander".to_string();
            }
        }
        let split_pos = card_line.find(|c: char| c == ' ' || c == '\t');
        let (count_s, mut card_name) = match split_pos {
            Some(pos) => (&card_line[..pos], card_line[pos..].trim_start().to_string()),
            None => bail!("{label}: no card name in line {raw_line:?}"),
        };
        if count_s.is_empty() || !count_s.chars().all(|c| c.is_ascii_digit()) {
            bail!("{label}: invalid card count {count_s:?} in line {raw_line:?}");
        }
        let count: i64 = count_s
            .parse()
            .map_err(|_| anyhow!("{label}: invalid card count {count_s:?} in line {raw_line:?}"))?;
        if count <= 0 {
            bail!("{label}: invalid card count {count_s:?} in line {raw_line:?}");
        }
        // Strip trailing WotC `*` markers.
        let trimmed = rtrim_chars(&card_name, &['*']);
        let trimmed = trimmed.trim_end_matches(|c| c == ' ' || c == '\t');
        card_name = trimmed.to_string();
        let mut foil = false;
        let mut etched = false;
        let mut token = false;
        if strip_tag_ci(&mut card_name, "[foil]") {
            foil = true;
        }
        if strip_tag_ci(&mut card_name, "[etched]") {
            etched = true;
        }
        if strip_tag_ci(&mut card_name, "[token]") {
            token = true;
        }
        // Remaining [ ... ] annotations are printings: [set] or [set:number].
        let mut printings: Vec<(String, Option<String>)> = Vec::new();
        loop {
            let Some(open) = card_name.find('[') else { break };
            let Some(rel_close) = card_name[open..].find(']') else {
                break;
            };
            let close = open + rel_close;
            let inside = card_name[open + 1..close].to_string();
            let (set, number) = match inside.split_once(':') {
                Some((s, n)) => (s.to_string(), Some(n.to_string())),
                None => (inside, None),
            };
            printings.push((set, number));
            let mut start = open;
            while start > 0 {
                let prev = card_name.as_bytes()[start - 1];
                if prev == b' ' || prev == b'\t' {
                    start -= 1;
                } else {
                    break;
                }
            }
            card_name.replace_range(start..=close, "");
        }
        card_name = card_name.trim().to_string();
        if card_name.is_empty() {
            bail!("{label}: cannot parse line {raw_line:?}");
        }
        let (set, number) = match printings.len() {
            0 => (None, None),
            1 => {
                let (s, n) = printings.remove(0);
                (Some(s), n)
            }
            2 => {
                if !token {
                    bail!("{label}: two printings are only allowed for tokens in line {raw_line:?}");
                }
                if card_name.split(" // ").count() != 2 {
                    bail!(
                        "{label}: two printings require a two-faced name in line {raw_line:?}"
                    );
                }
                let set = printings
                    .iter()
                    .map(|(s, _)| s.clone())
                    .collect::<Vec<_>>()
                    .join(" // ");
                let numbers: Vec<Option<String>> =
                    printings.iter().map(|(_, n)| n.clone()).collect();
                let number = if numbers.iter().any(|n| n.is_some()) {
                    Some(
                        numbers
                            .iter()
                            .map(|n| n.clone().unwrap_or_default())
                            .collect::<Vec<_>>()
                            .join(" // "),
                    )
                } else {
                    None
                };
                (Some(set), number)
            }
            n => bail!("{label}: too many printings ({n}) in line {raw_line:?}"),
        };
        deck.push_card(
            &target,
            TextCard {
                name: card_name,
                count,
                set,
                number,
                foil,
                token,
                etched,
            },
        );
    }
    if deck.name.is_none() {
        bail!("{label}: no deck name, add a `// NAME: ...` line");
    }
    Ok(deck)
}

/// Convert a parsed plain-text deck into the canonical PreparedDeck using embedded
/// set/deck-type metadata.
pub fn text_deck_to_prepared(
    deck: &TextDeck,
    type_key: &str,
    set_code: &str,
    merge: bool,
    label: &str,
) -> Result<PreparedDeck> {
    let sets = embedded_set_catalog()?;
    let types = embedded_deck_types()?;
    let dt = types
        .get(type_key)
        .ok_or_else(|| anyhow!("bad_query: unknown deck type '{type_key}'"))?;
    let sc = set_code.to_lowercase();
    let set_info = sets
        .sets
        .get(&sc)
        .ok_or_else(|| anyhow!("bad_query: unknown set code '{set_code}'"))?;
    let mut work = deck.clone();
    if merge {
        work.merge_duplicates();
    }
    let mut cards = Vec::new();
    let mut sideboard = Vec::new();
    let mut commander = Vec::new();
    let mut extra = BTreeMap::new();
    for (section, entries) in &work.sections {
        let canonical: Vec<Value> = entries
            .iter()
            .map(|c| c.canonical_json(&sc))
            .collect();
        match section.as_str() {
            "Main Deck" => cards.extend(canonical),
            "Sideboard" => sideboard.extend(canonical),
            "Commander" | "Display Commander" => commander.extend(canonical),
            _ => {
                extra.insert(section.clone(), canonical);
            }
        }
    }
    let name = work
        .name
        .clone()
        .ok_or_else(|| anyhow!("bad_request: {label}: missing // NAME metadata"))?;
    let category = dt.category.clone();
    let format = dt.format.clone();
    Ok(PreparedDeck {
        formatted_name: format_deck_name(&name),
        set_code_upper: sc.to_uppercase(),
        main_count: sum_counts(&cards),
        sideboard_count: sum_counts(&sideboard),
        commander_count: sum_counts(&commander),
        name,
        type_: dt.name.clone(),
        category,
        format,
        set_code: sc,
        set_name: set_info.name.clone(),
        release_date: work.release_date.clone().unwrap_or_default(),
        cards,
        sideboard,
        commander,
        extra_sections: extra,
        source_url: work.source.clone(),
        display: work.display.clone(),
        languages: work.languages.clone(),
    })
}

// ---------------------------------------------------------------------------
// JSON import schema validation
// ---------------------------------------------------------------------------

fn card_count(card: &Value) -> Option<i64> {
    card.get("count")
        .and_then(|v| v.as_i64())
        .filter(|n| *n > 0)
}

fn normalize_card(
    card: &Value,
    board: &str,
    idx: usize,
    default_set: &str,
    allow_default_set: bool,
    errs: &mut Vec<String>,
) -> Option<Value> {
    if !card.is_object() {
        errs.push(format!("{board}[{idx}]"));
        return None;
    }
    let mut missing = Vec::new();
    if !matches!(card.get("name"), Some(Value::String(_))) {
        missing.push(format!("{board}[{idx}].name"));
    }
    let set_val = card
        .get("set_code")
        .or_else(|| card.get("set"))
        .and_then(|v| v.as_str());
    if set_val.is_none() && !(allow_default_set && !default_set.is_empty()) {
        missing.push(format!("{board}[{idx}].set_code"));
    }
    if card_count(card).is_none() {
        missing.push(format!("{board}[{idx}].count"));
    }
    if !missing.is_empty() {
        errs.extend(missing);
        return None;
    }
    let mut out = card.clone();
    if let Some(obj) = out.as_object_mut() {
        // canonical field set_code (accept upstream build_jsons `set` alias)
        let set_code = card
            .get("set_code")
            .or_else(|| card.get("set"))
            .and_then(|v| v.as_str())
            .unwrap_or(default_set)
            .to_lowercase();
        obj.remove("set");
        obj.insert("set_code".to_string(), json!(set_code));
        let number = match card.get("number") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => "*".to_string(),
        };
        obj.insert("number".to_string(), json!(number));
    }
    Some(out)
}

fn normalize_board(
    value: Option<&Value>,
    board: &str,
    default_set: &str,
    allow_default_set: bool,
    errs: &mut Vec<String>,
) -> Vec<Value> {
    match value {
        Some(Value::Array(items)) => items
            .iter()
            .enumerate()
            .filter_map(|(i, c)| {
                normalize_card(c, board, i, default_set, allow_default_set, errs)
            })
            .collect(),
        Some(Value::Null) | None => Vec::new(),
        Some(_) => {
            errs.push(format!("{board}: expected array"));
            Vec::new()
        }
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
    pub extra_sections: BTreeMap<String, Vec<Value>>,
    pub main_count: i64,
    pub sideboard_count: i64,
    pub commander_count: i64,
    pub source_url: Option<String>,
    pub display: Option<String>,
    pub languages: Option<String>,
}

fn sum_counts(cards: &[Value]) -> i64 {
    cards
        .iter()
        .filter_map(|c| c.get("count").and_then(|v| v.as_i64()))
        .sum()
}

impl PreparedDeck {
    pub fn export_json(&self) -> Value {
        let mut obj = Map::new();
        obj.insert("name".into(), json!(self.name));
        obj.insert("type".into(), json!(self.type_));
        obj.insert("category".into(), json!(self.category));
        obj.insert("format".into(), json!(self.format));
        obj.insert("set_code".into(), json!(self.set_code));
        obj.insert("set_name".into(), json!(self.set_name));
        obj.insert("release_date".into(), json!(self.release_date));
        obj.insert("cards".into(), json!(self.cards));
        obj.insert("sideboard".into(), json!(self.sideboard));
        obj.insert("commander".into(), json!(self.commander));
        if let Some(s) = &self.source_url {
            obj.insert("source".into(), json!(s));
        }
        if let Some(d) = &self.display {
            obj.insert("display".into(), json!(d));
        }
        if let Some(l) = &self.languages {
            obj.insert("languages".into(), json!(l));
        }
        if !self.extra_sections.is_empty() {
            obj.insert("extra_sections".into(), json!(self.extra_sections));
        }
        Value::Object(obj)
    }

    pub fn txt_text(&self) -> Result<String> {
        build_txt_text(
            &self.name,
            self.source_url.as_deref(),
            &self.release_date,
            self.display.as_deref(),
            self.languages.as_deref(),
            &self.set_code,
            &self.commander,
            &self.cards,
            &self.sideboard,
            &self.extra_sections,
        )
    }
}

pub fn prepare_deck(deck: &Value) -> std::result::Result<PreparedDeck, Vec<String>> {
    let Some(obj) = deck.as_object() else {
        return Err(vec!["<deck>: expected object".to_string()]);
    };
    let mut errs = Vec::new();
    for key in ["name", "type", "set_code", "set_name", "release_date"] {
        if !obj.contains_key(key) {
            errs.push(key.to_string());
        }
    }
    if !obj.contains_key("cards") {
        errs.push("cards".to_string());
    }
    for key in ["name", "type", "set_code", "set_name", "release_date"] {
        if let Some(v) = obj.get(key) {
            if v.as_str().is_none() {
                errs.push(format!("{key}: expected string"));
            }
        }
    }
    let set_code = obj
        .get("set_code")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if let Some(t) = obj.get("type").and_then(|v| v.as_str()) {
        if !safe_component(t) {
            errs.push("type: invalid path component".to_string());
        }
    }
    if !set_code.is_empty() && !safe_component(&set_code) {
        errs.push("set_code: invalid path component".to_string());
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
    let mut cards = Vec::new();
    let mut sideboard = Vec::new();
    let mut commander = Vec::new();
    let mut extra_sections: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    match obj.get("cards") {
        Some(Value::Array(_)) => {
            cards = normalize_board(obj.get("cards"), "cards", &set_code, false, &mut errs);
            sideboard = normalize_board(obj.get("sideboard"), "sideboard", &set_code, false, &mut errs);
            commander = normalize_board(obj.get("commander"), "commander", &set_code, false, &mut errs);
        }
        Some(Value::Object(sections)) => {
            for (section, value) in sections {
                let lower = section.to_lowercase();
                let board_label = format!("cards.{section}");
                let list = normalize_board(Some(value), &board_label, &set_code, true, &mut errs);
                match lower.as_str() {
                    "main deck" => cards.extend(list),
                    "sideboard" => sideboard.extend(list),
                    "commander" | "display commander" => commander.extend(list),
                    _ => {
                        extra_sections.insert(section.clone(), list);
                    }
                }
            }
        }
        _ => {
            errs.push("cards: expected array or section object".to_string());
        }
    }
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
    let source_url = obj
        .get("source")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let display = obj
        .get("display")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let languages = obj
        .get("languages")
        .and_then(|v| v.as_str())
        .map(str::to_string);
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
        extra_sections,
        source_url,
        display,
        languages,
    })
}

#[derive(Debug, Clone)]
pub struct ConvertedDeck {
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
            Ok(prepared) => valid.push(ConvertedDeck { prepared }),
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

// ---------------------------------------------------------------------------
// Plain-text export (M32 precon decklists)
// ---------------------------------------------------------------------------

fn card_annotation(card: &Value, deck_set: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    let sc = card
        .get("set_code")
        .and_then(|v| v.as_str())
        .unwrap_or(deck_set)
        .to_lowercase();
    let number = card
        .get("number")
        .and_then(|v| v.as_str())
        .unwrap_or("*");
    let differs = !sc.eq_ignore_ascii_case(deck_set) || number != "*";
    if differs {
        parts.push(format!("[{sc}:{number}]"));
    }
    if card.get("foil").and_then(|v| v.as_bool()).unwrap_or(false) {
        parts.push("[foil]".into());
    }
    if card.get("etched").and_then(|v| v.as_bool()).unwrap_or(false) {
        parts.push("[etched]".into());
    }
    if card.get("token").and_then(|v| v.as_bool()).unwrap_or(false) {
        parts.push("[token]".into());
    }
    parts.join(" ")
}

fn txt_card_line(card: &Value, deck_set: &str) -> String {
    let count = card.get("count").and_then(|v| v.as_i64()).unwrap_or(1);
    let name = card.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let ann = card_annotation(card, deck_set);
    if ann.is_empty() {
        format!("{count} {name}")
    } else {
        format!("{count} {name} {ann}")
    }
}

#[allow(clippy::too_many_arguments)]
fn build_txt_text(
    name: &str,
    source: Option<&str>,
    release_date: &str,
    display: Option<&str>,
    languages: Option<&str>,
    deck_set: &str,
    commander: &[Value],
    cards: &[Value],
    sideboard: &[Value],
    extra_sections: &BTreeMap<String, Vec<Value>>,
) -> Result<String> {
    let mut lines: Vec<String> = Vec::new();
    lines.push(format!("// NAME: {name}"));
    if let Some(src) = source.filter(|s| !s.is_empty()) {
        lines.push(format!("// SOURCE: {src}"));
    }
    if !release_date.is_empty() {
        lines.push(format!("// DATE: {release_date}"));
    }
    if let Some(display) = display.filter(|s| !s.is_empty()) {
        for line in display.lines() {
            lines.push(format!("// DISPLAY: {line}"));
        }
    }
    if let Some(langs) = languages.filter(|s| !s.is_empty()) {
        lines.push(format!("// LANGUAGES: {langs}"));
    }
    for card in commander {
        lines.push(format!("COMMANDER: {}", txt_card_line(card, deck_set)));
    }
    for card in cards {
        lines.push(txt_card_line(card, deck_set));
    }
    if !sideboard.is_empty() {
        lines.push(String::new());
        lines.push("Sideboard".to_string());
        for card in sideboard {
            lines.push(txt_card_line(card, deck_set));
        }
    }
    for (section, list) in extra_sections {
        if list.is_empty() {
            continue;
        }
        lines.push(String::new());
        lines.push(section.clone());
        for card in list {
            lines.push(txt_card_line(card, deck_set));
        }
    }
    Ok(lines.join("\n") + "\n")
}

// ---------------------------------------------------------------------------
// Validation scripts parity (validate_card_names, validate_metadata, build_jsons)
// ---------------------------------------------------------------------------

pub struct BuildSource {
    pub type_key: String,
    pub set_code: String,
    pub filename: String,
    pub label: String,
    pub text: String,
}

fn name_from_file(filename: &str) -> String {
    let stem = filename.strip_suffix(".txt").unwrap_or(filename);
    let chars: Vec<char> = stem.chars().collect();
    let mut out = String::new();
    for (i, c) in chars.iter().enumerate() {
        if *c == '-' && chars.get(i + 1) == Some(&' ') && (i == 0 || chars[i - 1] != ' ') {
            out.push(':');
            out.push(' ');
            // skip the '-' only; next loop iteration emits the space? avoid duplicate:
            // push space and mark by replacing next space handling through index skip is awkward.
        } else {
            out.push(*c);
        }
    }
    // Fix any ":  " produced by retaining the space after '-' -> normalize to ": "
    out.replace(":  ", ": ")
}

fn normalize_title(title: &str) -> String {
    title
        .chars()
        .filter(|c| !matches!(c, ':' | '!' | ',' | '\''))
        .collect()
}

fn decklist_filename_from_title(name: &str) -> String {
    name.replace(": ", "- ").replace('/', "-")
}

fn file_path_component_from_name(name: &str) -> String {
    decklist_filename_from_title(name)
}

/// Levenshtein distance for did-you-mean suggestions.
fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = if ca == cb { 0 } else { 1 };
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

fn unknown_card_message(card_name: &str, dictionary: &[String]) -> String {
    let mut suggestions: Vec<(usize, &String)> = dictionary
        .iter()
        .map(|c| (levenshtein(c, card_name), c))
        .filter(|(d, _)| *d <= 4)
        .collect();
    suggestions.sort_by_key(|(d, c)| (*d, c.to_string()));
    suggestions.truncate(3);
    if suggestions.is_empty() {
        format!("Unknown card: {card_name:?}")
    } else {
        let joined = suggestions
            .iter()
            .map(|(_, c)| format!("{c:?}"))
            .collect::<Vec<_>>()
            .join(" or ");
        format!("Unknown card: {card_name:?}, did you mean {joined}?")
    }
}

pub fn embedded_decklist_sources() -> Vec<BuildSource> {
    EMBEDDED_DECKLISTS
        .iter()
        .map(|(type_key, set_code, filename, bytes)| BuildSource {
            type_key: type_key.to_string(),
            set_code: set_code.to_string(),
            filename: filename.to_string(),
            label: format!("{type_key}/{set_code}/{filename}"),
            text: String::from_utf8_lossy(bytes).to_string(),
        })
        .collect()
}

/// Read a user-supplied local directory tree `<root>/<type>/<set>/<file>.txt`.
/// Never follows network URLs or scrapes anything.
pub fn load_decklist_dir(root: &Path) -> Result<Vec<BuildSource>> {
    let mut out = Vec::new();
    let type_dirs = fs::read_dir(root)
        .with_context(|| format!("read decklist dir {}", root.display()))?;
    for te in type_dirs {
        let te = te?;
        if !te.file_type()?.is_dir() {
            continue;
        }
        let type_key = te.file_name().to_string_lossy().to_string();
        for se in fs::read_dir(te.path())? {
            let se = se?;
            if !se.file_type()?.is_dir() {
                continue;
            }
            let set_code = se.file_name().to_string_lossy().trim_end_matches('_').to_string();
            for fe in fs::read_dir(se.path())? {
                let fe = fe?;
                let path = fe.path();
                if !fe.file_type()?.is_file()
                    || path.extension().and_then(|e| e.to_str()) != Some("txt")
                {
                    continue;
                }
                let filename = fe.file_name().to_string_lossy().to_string();
                let text = fs::read_to_string(&path)
                    .with_context(|| format!("read {}", path.display()))?;
                out.push(BuildSource {
                    type_key: type_key.clone(),
                    set_code: set_code.clone(),
                    label: format!("{type_key}/{set_code}/{filename}"),
                    filename,
                    text,
                });
            }
        }
    }
    out.sort_by(|a, b| a.label.cmp(&b.label));
    Ok(out)
}

pub fn validate_card_names_files(sources: &[BuildSource]) -> Result<Value> {
    let valid_text = std::str::from_utf8(FIXTURE_VALID_NAMES)?;
    let dictionary: Vec<String> = valid_text
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    let valid: HashSet<String> = dictionary.iter().cloned().collect();
    let mut errors: Vec<String> = Vec::new();
    let mut checked_cards = 0i64;
    for source in sources {
        let deck = match parse_deck_text(&source.text, &source.label) {
            Ok(d) => d,
            Err(e) => {
                errors.push(format!("{e:#}"));
                continue;
            }
        };
        let demo = source.label.contains("/demo/");
        for (section, cards) in &deck.sections {
            if !demo {
                let mut tally: HashMap<String, i64> = HashMap::new();
                let mut order: Vec<String> = Vec::new();
                for c in cards {
                    let key = c.key_without_count();
                    if !tally.contains_key(&key) {
                        order.push(key.clone());
                    }
                    *tally.entry(key).or_insert(0) += 1;
                }
                for key in order {
                    if tally[&key] > 1 {
                        errors.push(format!(
                            "{}: {section}: contains {key:?} multiple times",
                            source.label
                        ));
                    }
                }
            }
            for c in cards {
                checked_cards += 1;
                if c.token {
                    continue;
                }
                for face in c.name.split(" // ") {
                    if !valid.contains(face) {
                        errors.push(format!(
                            "{}: {section}: {}",
                            source.label,
                            unknown_card_message(face, &dictionary)
                        ));
                    }
                }
            }
        }
    }
    Ok(json!({
        "ok": errors.is_empty(),
        "errors": errors,
        "checked_decks": sources.len(),
        "checked_cards": checked_cards,
        "valid_names": dictionary.len(),
        "script": "validate_card_names",
        "valid_card_names_fixture": "fixtures/valid_card_names.txt",
    }))
}

pub fn validate_metadata_files(sources: &[BuildSource]) -> Result<Value> {
    let mut errors: Vec<String> = Vec::new();
    for source in sources {
        let set_code = source.set_code.to_lowercase();
        let title_from_path = name_from_file(&source.filename);
        let stem = source
            .filename
            .strip_suffix(".txt")
            .unwrap_or(&source.filename);
        let mut title_from_file: Option<String> = None;
        let mut source_count = 0usize;
        for raw in source.text.lines() {
            let line = raw.trim_end();
            if !line.starts_with("//") {
                continue;
            }
            let rest = line[2..].trim_start();
            if let Some(v) = rest.strip_prefix("NAME:") {
                if title_from_file.is_some() {
                    errors.push(format!("{}: Multiple titles in file", source.label));
                }
                title_from_file = Some(v.trim().to_string());
            } else if let Some(v) = rest.strip_prefix("SOURCE:") {
                if !v.trim().is_empty() {
                    source_count += 1;
                }
            }
        }
        if source_count == 0 {
            errors.push(format!("{}: no source provided", source.label));
        }
        let Some(title) = title_from_file else {
            errors.push(format!(
                "{}: no deck name, add a `// NAME: ...` line",
                source.label
            ));
            continue;
        };
        let title_slash = title.replace('/', "-");
        if title_slash != title_from_path && title_slash != stem {
            if normalize_title(&title_slash) == normalize_title(&title_from_path) {
                errors.push(format!(
                    "{}: titles mismatch {title_from_path:?} ~= {title:?} (special characters only)",
                    source.label
                ));
            } else {
                errors.push(format!(
                    "{}: titles mismatch {title_from_path:?} ~= {title:?}",
                    source.label
                ));
            }
        }
        if title.chars().any(|c| c.is_uppercase())
            && title == title.to_uppercase()
            && !matches!(set_code.as_str(), "sld" | "msh")
        {
            errors.push(format!("{}: All capital title", source.label));
        }
    }
    Ok(json!({
        "ok": errors.is_empty(),
        "errors": errors,
        "checked_decks": sources.len(),
        "script": "validate_metadata",
    }))
}

pub fn build_jsons_from_sources(sources: &[BuildSource]) -> Result<Value> {
    let sets = embedded_set_catalog()?;
    let types = embedded_deck_types()?;
    let mut decks: Vec<Value> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    let warnings: Vec<String> = Vec::new();
    for source in sources {
        let mut deck = match parse_deck_text(&source.text, &source.label) {
            Ok(d) => d,
            Err(e) => {
                errors.push(format!("{e:#}"));
                continue;
            }
        };
        let name = deck.name.clone().unwrap_or_default();
        let title_slash = name.replace('/', "-");
        let stem = source
            .filename
            .strip_suffix(".txt")
            .unwrap_or(&source.filename);
        if title_slash != stem && title_slash != name_from_file(&source.filename) {
            errors.push(format!(
                "{}: titles mismatch {:?} ~= {name:?}",
                source.label,
                name_from_file(&source.filename)
            ));
        }
        if name.contains('™') || name.contains('®') || name.contains("Secret Lair x") {
            errors.push(format!("Name {name} contains broken characters or phrases"));
        }
        let set_code = source.set_code.to_lowercase();
        let Some(set_info) = sets.sets.get(&set_code) else {
            errors.push(format!("Unknown set {set_code}, skipping"));
            continue;
        };
        let Some(dt) = types.get(&source.type_key) else {
            errors.push(format!(
                "Unknown deck type {} with contents {:?}, skipping",
                source.type_key,
                deck.section_sizes()
            ));
            continue;
        };
        for e in dt.validate(&deck.section_sizes(), &source.label) {
            errors.push(e);
        }
        deck.merge_duplicates();
        let mut obj = Map::new();
        obj.insert("name".into(), json!(name));
        obj.insert("type".into(), json!(dt.name));
        obj.insert("category".into(), json!(dt.category));
        obj.insert("format".into(), json!(dt.format));
        obj.insert("set_name".into(), json!(set_info.name));
        obj.insert("set_code".into(), json!(set_code));
        if let Some(date) = &deck.release_date {
            obj.insert("release_date".into(), json!(date));
        }
        obj.insert("cards".into(), deck.upstream_cards_json(false));
        if let Some(src) = &deck.source {
            obj.insert("source".into(), json!(src));
        }
        if let Some(display) = &deck.display {
            obj.insert("display".into(), json!(display));
        }
        if let Some(langs) = &deck.languages {
            obj.insert("languages".into(), json!(langs));
        }
        decks.push(Value::Object(obj));
    }
    decks.sort_by(|a, b| {
        let ka = (
            a.get("set_code").and_then(|v| v.as_str()).unwrap_or(""),
            a.get("name").and_then(|v| v.as_str()).unwrap_or(""),
        );
        let kb = (
            b.get("set_code").and_then(|v| v.as_str()).unwrap_or(""),
            b.get("name").and_then(|v| v.as_str()).unwrap_or(""),
        );
        ka.cmp(&kb)
    });
    if !warnings.is_empty() {
        let _ = &warnings;
    }
    Ok(json!({
        "ok": errors.is_empty(),
        "decks": decks,
        "errors": errors,
        "warnings": warnings,
        "checked_decks": sources.len(),
        "script": "build_jsons",
    }))
}

// ---------------------------------------------------------------------------
// SQLite records + app
// ---------------------------------------------------------------------------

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
    pub extra_sections: BTreeMap<String, Vec<Value>>,
    pub main_count: i64,
    pub sideboard_count: i64,
    pub commander_count: i64,
    pub source_url: Option<String>,
    pub display: Option<String>,
    pub languages: Option<String>,
    pub origin: String,
    pub deck_sha256: String,
}

fn parse_json_array(raw: &str) -> Vec<Value> {
    serde_json::from_str::<Vec<Value>>(raw).unwrap_or_default()
}

fn parse_extra_sections(raw: &str) -> BTreeMap<String, Vec<Value>> {
    serde_json::from_str::<BTreeMap<String, Vec<Value>>>(raw).unwrap_or_default()
}

impl DeckRecord {
    fn from_row(row: &rusqlite::Row) -> rusqlite::Result<Self> {
        let cards_json: String = row.get(10)?;
        let sideboard_json: String = row.get(11)?;
        let commander_json: String = row.get(12)?;
        let extra_json: String = row.get(13)?;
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
            extra_sections: parse_extra_sections(&extra_json),
            main_count: row.get(14)?,
            sideboard_count: row.get(15)?,
            commander_count: row.get(16)?,
            source_url: row.get(17)?,
            display: row.get(18)?,
            languages: row.get(19)?,
            origin: row.get(20)?,
            deck_sha256: row.get(21)?,
        })
    }

    pub fn export_json(&self) -> Value {
        PreparedDeck {
            name: self.name.clone(),
            formatted_name: self.formatted_name.clone(),
            type_: self.type_.clone(),
            category: self.category.clone(),
            format: self.format.clone(),
            set_code: self.set_code.clone(),
            set_code_upper: self.set_code_upper.clone(),
            set_name: self.set_name.clone(),
            release_date: self.release_date.clone(),
            cards: self.cards.clone(),
            sideboard: self.sideboard.clone(),
            commander: self.commander.clone(),
            extra_sections: self.extra_sections.clone(),
            main_count: self.main_count,
            sideboard_count: self.sideboard_count,
            commander_count: self.commander_count,
            source_url: self.source_url.clone(),
            display: self.display.clone(),
            languages: self.languages.clone(),
        }
        .export_json()
    }

    pub fn txt_path(&self) -> String {
        let type_key = embedded_deck_types()
            .ok()
            .and_then(|types| {
                types
                    .values()
                    .find(|t| t.name == self.type_)
                    .map(|t| t.key.clone())
            })
            .unwrap_or_else(|| format_deck_name(&self.type_).replace('_', "-"));
        format!(
            "{}/{}/{}/{}.txt",
            DECKS_FOLDER,
            type_key,
            self.set_code,
            file_path_component_from_name(&self.name)
        )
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
            "txt_path": self.txt_path(),
            "origin": self.origin,
            "source": self.source_url,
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
            "extra_sections": self.extra_sections,
            "main_count": self.main_count,
            "sideboard_count": self.sideboard_count,
            "commander_count": self.commander_count,
            "txt_path": self.txt_path(),
            "source": self.source_url,
            "display": self.display,
            "languages": self.languages,
            "origin": self.origin,
            "deck_sha256": self.deck_sha256,
        })
    }

    pub fn txt_text(&self) -> Result<String> {
        build_txt_text(
            &self.name,
            self.source_url.as_deref(),
            &self.release_date,
            self.display.as_deref(),
            self.languages.as_deref(),
            &self.set_code,
            &self.commander,
            &self.cards,
            &self.sideboard,
            &self.extra_sections,
        )
    }
}

fn insert_prepared(tx: &Transaction, p: &PreparedDeck, origin: &str) -> Result<(i64, bool)> {
    let cards_json = serde_json::to_string(&p.cards)?;
    let sideboard_json = serde_json::to_string(&p.sideboard)?;
    let commander_json = serde_json::to_string(&p.commander)?;
    let extra_json = if p.extra_sections.is_empty() {
        "{}".to_string()
    } else {
        serde_json::to_string(&p.extra_sections)?
    };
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
             release_date=?6, cards_json=?7, sideboard_json=?8, commander_json=?9, extra_json=?10,
             main_count=?11, sideboard_count=?12, commander_count=?13, source_url=?14,
             display=?15, languages=?16, origin=?17, deck_sha256=?18,
             updated_at=datetime('now') WHERE id=?19",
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
                extra_json,
                p.main_count,
                p.sideboard_count,
                p.commander_count,
                p.source_url,
                p.display,
                p.languages,
                origin,
                deck_sha,
                id,
            ],
        )?;
        (id, false)
    } else {
        tx.execute(
            "INSERT INTO decks(name, formatted_name, type, category, format, set_code,
             set_code_upper, set_name, release_date, cards_json, sideboard_json,
             commander_json, extra_json, main_count, sideboard_count, commander_count,
             source_url, display, languages, origin, deck_sha256)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
                     ?16, ?17, ?18, ?19, ?20, ?21)",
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
                extra_json,
                p.main_count,
                p.sideboard_count,
                p.commander_count,
                p.source_url,
                p.display,
                p.languages,
                origin,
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
            let sc = card
                .get("set_code")
                .and_then(|v| v.as_str())
                .unwrap_or(&p.set_code);
            let number = card
                .get("number")
                .and_then(|v| v.as_str())
                .unwrap_or("*");
            let count = card
                .get("count")
                .and_then(|v| v.as_i64())
                .unwrap_or(1);
            let foil = card.get("foil").and_then(|v| v.as_bool()).unwrap_or(false);
            let etched = card.get("etched").and_then(|v| v.as_bool()).unwrap_or(false);
            let token = card.get("token").and_then(|v| v.as_bool()).unwrap_or(false);
            let annotated = !sc.eq_ignore_ascii_case(&p.set_code);
            tx.execute(
                "INSERT INTO deck_cards(deck_id, board, position, card_name, set_code, number,
                 count, foil, etched, token, annotated)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    id,
                    board,
                    pos as i64,
                    card_name,
                    sc.to_lowercase(),
                    number,
                    count,
                    foil as i64,
                    etched as i64,
                    token as i64,
                    annotated as i64,
                ],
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
        app.seed_sets()?;
        Ok(app)
    }

    fn meta_get(&self, key: &str) -> Option<String> {
        self.conn
            .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
            .optional()
            .ok()
            .flatten()
    }

    fn seed_sets(&mut self) -> Result<()> {
        let catalog = embedded_set_catalog()?;
        let tx = self.conn.transaction()?;
        for set in catalog.sets.values() {
            tx.execute(
                "INSERT INTO sets(code, name, symbol_available, symbol_note)
                 VALUES (?1, ?2, 0, ?3)
                 ON CONFLICT(code) DO UPDATE SET name = excluded.name,
                 symbol_available = 0, symbol_note = excluded.symbol_note",
                params![set.code, set.name, set.symbol_note],
            )?;
        }
        tx.commit()?;
        Ok(())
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
        let annotations: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM deck_cards WHERE annotated = 1",
            [],
            |r| r.get(0),
        )?;
        let set_count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM sets", [], |r| r.get(0))?;
        let fixtures: Vec<Value> = fixture_hashes()
            .into_iter()
            .map(|(path, sha, bytes)| json!({"path": path, "sha256": sha, "bytes": bytes}))
            .collect();
        let types: Vec<Value> = embedded_deck_types()?
            .values()
            .map(|t| {
                json!({
                    "key": t.key,
                    "name": t.name,
                    "category": t.category,
                    "format": t.format,
                })
            })
            .collect();
        Ok(json!({
            "port": PORT_ID,
            "version": VERSION,
            "data_dir": self.data_dir.display().to_string(),
            "decks": decks,
            "deck_cards": deck_cards,
            "distinct_cards": distinct_cards,
            "annotations": annotations,
            "sets_count": set_count,
            "imports": imports,
            "fixtures": fixtures,
            "deck_types": types,
            "decklist_format": "data/<type>/<set>/<Deck>.txt",
            "source_policy": {
                "scraping": false,
                "network": false,
                "third_party_mirror": false,
                "ruby_runtime": false,
                "runtime": "rust-single-binary",
                "data_sources": ["committed clean-room fixtures", "user-supplied files/imports"],
                "unlicensed_upstream_datasets": "blocked: full taw dataset (3173 decklists) and 8ullyMaguire decks_v2.json (1694 decks) are not redistributed",
            },
            "provenance": "fixtures + imports hashed in provenance.jsonl",
        }))
    }

    pub fn health_extra(&self) -> Result<Value> {
        let decks: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM decks", [], |r| r.get(0))?;
        let cards: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM deck_cards", [], |r| r.get(0))?;
        let distinct_cards: i64 = self.conn.query_row(
            "SELECT COUNT(DISTINCT card_name) FROM deck_cards",
            [],
            |r| r.get(0),
        )?;
        let sets: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM sets", [], |r| r.get(0))?;
        let annotations: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM deck_cards WHERE annotated = 1",
            [],
            |r| r.get(0),
        )?;
        Ok(json!({
            "decks": decks,
            "cards": cards,
            "distinct_cards": distinct_cards,
            "sets": sets,
            "annotations": annotations,
            "api": "/api",
        }))
    }

    pub fn sets_list(&self) -> Result<Value> {
        let mut stmt = self.conn.prepare(
            "SELECT s.code, s.name, s.symbol_available, s.symbol_note,
             (SELECT COUNT(*) FROM deck_cards dc WHERE LOWER(dc.set_code) = LOWER(s.code)),
             (SELECT COALESCE(SUM(dc.count), 0) FROM deck_cards dc WHERE LOWER(dc.set_code) = LOWER(s.code)),
             (SELECT COUNT(*) FROM deck_cards dc WHERE dc.annotated = 1 AND LOWER(dc.set_code) = LOWER(s.code))
             FROM sets s ORDER BY s.code",
        )?;
        let rows = stmt.query_map([], |row| {
            let available: i64 = row.get(2)?;
            let note: String = row.get(3)?;
            Ok(json!({
                "code": row.get::<_, String>(0)?,
                "name": row.get::<_, String>(1)?,
                "symbol": {
                    "available": available != 0,
                    "asset": null,
                    "note": note,
                },
                "cards": row.get::<_, i64>(4)?,
                "card_copies": row.get::<_, i64>(5)?,
                "annotations": row.get::<_, i64>(6)?,
            }))
        })?;
        let mut sets = Vec::new();
        for row in rows {
            sets.push(row?);
        }
        let catalog = embedded_set_catalog()?;
        Ok(json!({
            "count": sets.len(),
            "symbol_source": {
                "available": false,
                "asset": null,
                "note": catalog.symbol_note,
            },
            "sets": sets,
        }))
    }

    pub fn set_detail(&self, code: &str) -> Result<Value> {
        let code = code.trim().to_lowercase();
        if code.is_empty() {
            bail!("bad_query: set code is required");
        }
        let list = self.sets_list()?;
        let found = list["sets"]
            .as_array()
            .and_then(|arr| {
                arr.iter()
                    .find(|s| s["code"].as_str() == Some(code.as_str()))
                    .cloned()
            })
            .ok_or_else(|| anyhow!("not_found: set '{code}' not found"))?;
        let annotations = self.annotations(Some(&code))?;
        Ok(json!({
            "set": found,
            "symbol_source": list["symbol_source"],
            "annotations": annotations["annotations"],
        }))
    }

    pub fn annotations(&self, set: Option<&str>) -> Result<Value> {
        let mut where_parts: Vec<String> = vec!["dc.annotated = 1".to_string()];
        let mut sql_params: Vec<SqlValue> = Vec::new();
        if let Some(code) = set.map(str::trim).filter(|s| !s.is_empty()) {
            where_parts.push("LOWER(dc.set_code) = LOWER(?)".to_string());
            sql_params.push(SqlValue::Text(code.to_string()));
        }
        let clause = format!(" WHERE {}", where_parts.join(" AND "));
        let total: i64 = self.conn.query_row(
            &format!("SELECT COUNT(*) FROM deck_cards dc{clause}"),
            rusqlite::params_from_iter(sql_params.iter()),
            |r| r.get(0),
        )?;
        let sql = format!(
            "SELECT dc.deck_id, d.name, dc.board, dc.card_name, dc.set_code, dc.number, dc.count,
                    dc.foil, dc.etched, dc.token
             FROM deck_cards dc JOIN decks d ON d.id = dc.deck_id{clause}
             ORDER BY d.name COLLATE NOCASE, dc.board, dc.position LIMIT 500"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(
            rusqlite::params_from_iter(sql_params.iter()),
            |row| {
                Ok(json!({
                    "deck_id": row.get::<_, i64>(0)?,
                    "deck_name": row.get::<_, String>(1)?,
                    "board": row.get::<_, String>(2)?,
                    "name": row.get::<_, String>(3)?,
                    "set_code": row.get::<_, String>(4)?,
                    "number": row.get::<_, String>(5)?,
                    "count": row.get::<_, i64>(6)?,
                    "foil": row.get::<_, i64>(7)? != 0,
                    "etched": row.get::<_, i64>(8)? != 0,
                    "token": row.get::<_, i64>(9)? != 0,
                }))
            },
        )?;
        let mut annotations = Vec::new();
        for row in rows {
            annotations.push(row?);
        }
        Ok(json!({
            "set": set,
            "total": total,
            "count": annotations.len(),
            "annotations": annotations,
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

    pub fn deck_txt(&self, selector: &str) -> Result<(String, String)> {
        let record = self.find_deck(selector)?;
        let text = record.txt_text()?;
        let filename = decklist_filename_from_title(&record.name);
        Ok((filename, text))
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
                "(LOWER(name) LIKE ? OR LOWER(formatted_name) LIKE ? OR LOWER(set_name) LIKE ? OR LOWER(set_code) LIKE ? OR LOWER(type) LIKE ?)"
                    .to_string(),
            );
            for _ in 0..5 {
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
        let limit = limit.unwrap_or(POOL_DEFAULT_LIMIT);
        if !(0..=MAX_LIMIT).contains(&limit) {
            bail!("bad_query: limit must be between 0 and {MAX_LIMIT}");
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
        let base = format!("FROM deck_cards dc JOIN decks d ON d.id = dc.deck_id{clause}");
        let total: i64 = self.conn.query_row(
            &format!("SELECT COUNT(*) {base}"),
            rusqlite::params_from_iter(sql_params.iter()),
            |r| r.get(0),
        )?;
        let sql = format!(
            "SELECT dc.deck_id, d.name, d.formatted_name, dc.board, dc.card_name,
                    dc.set_code, dc.number, dc.count, dc.foil, dc.etched, dc.token, dc.annotated
             {base}
             ORDER BY dc.card_name COLLATE NOCASE, dc.set_code, dc.number, dc.deck_id, dc.board
             LIMIT ?"
        );
        sql_params.push(SqlValue::Integer(limit));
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
                    "foil": row.get::<_, i64>(8)? != 0,
                    "etched": row.get::<_, i64>(9)? != 0,
                    "token": row.get::<_, i64>(10)? != 0,
                    "annotated": row.get::<_, i64>(11)? != 0,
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

    pub fn export_all_txt(&self) -> Result<Value> {
        let sql = format!("SELECT {DECK_COLS} FROM decks ORDER BY id");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], DeckRecord::from_row)?;
        let mut files = Vec::new();
        for row in rows {
            let record = row?;
            let content = record.txt_text()?;
            files.push(json!({
                "id": record.id,
                "name": record.name,
                "path": record.txt_path(),
                "content": content,
                "sha256": sha256_hex(content.as_bytes()),
            }));
        }
        Ok(json!({
            "format": "txt",
            "count": files.len(),
            "decks_folder": DECKS_FOLDER,
            "files": files,
        }))
    }

    pub fn parse_decklist(
        &self,
        raw: &str,
        type_key: &str,
        set_code: &str,
    ) -> Result<Value> {
        let deck = parse_deck_text(raw, "request:decklist")
            .map_err(|e| anyhow!("bad_request: {e:#}"))?;
        let prepared = text_deck_to_prepared(&deck, type_key, set_code, false, "request:decklist")
            .map_err(|e| {
                let msg = format!("{e:#}");
                if msg.starts_with("bad_query:") || msg.starts_with("bad_request:") {
                    anyhow!("{msg}")
                } else {
                    anyhow!("bad_request: {msg}")
                }
            })?;
        let mut value = prepared.export_json();
        if let Some(obj) = value.as_object_mut() {
            obj.insert(
                "sections".into(),
                json!({
                    "parsed": deck
                        .sections
                        .iter()
                        .map(|(name, cards)| {
                            (
                                name.clone(),
                                Value::Array(cards.iter().map(TextCard::upstream_json).collect()),
                            )
                        })
                        .collect::<BTreeMap<_, _>>()
                }),
            );
        }
        Ok(value)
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
    fn p34_seed_fixtures_schema_and_provenance() {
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
            assert!(
                names.contains(&expected.to_string()),
                "missing {expected}"
            );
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
        assert_eq!(hare.origin, "embedded:fixtures/precons_m21.json");
        let exported = hare.export_json();
        let fixture = fixture_deck("m21", "Hare Raising");
        for key in [
            "name",
            "type",
            "category",
            "format",
            "set_code",
            "set_name",
            "release_date",
            "cards",
            "sideboard",
            "commander",
        ] {
            if fixture[key].is_null() {
                assert_eq!(exported[key], json!([]), "mismatch on {key}");
            } else {
                assert_eq!(exported[key], fixture[key], "mismatch on {key}");
            }
        }
        let call = app.find_deck("Call of the Kor - Advanced Deck").unwrap();
        assert_eq!(
            call.source_url.as_deref(),
            Some("https://www.mtggoldfish.com/deck/5783379")
        );
        assert!(app.find_deck("Enchantress Rubinia").unwrap().commander.len() == 1);

        let prov = fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap();
        for (_name, sha, _bytes) in fixture_hashes() {
            assert!(prov.contains(&sha), "missing fixture provenance {sha}");
        }
        let lines_before = prov.lines().count();
        let _app2 = App::open(dir.path()).unwrap();
        let prov2 = fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap();
        assert_eq!(
            lines_before,
            prov2.lines().count(),
            "provenance must not duplicate on reopen"
        );
        assert_eq!(
            fs::metadata(dir.path().join("port.sqlite3"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(dir.path()).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }

    #[test]
    fn p34_deck_fields_sideboard_commander_and_text_parse() {
        let (_dir, app) = temp_app();
        let cmd = app.find_deck("Enchantress Rubinia").unwrap();
        assert_eq!(cmd.format.as_deref(), Some("commander"));
        assert_eq!(cmd.category.as_deref(), Some("deck"));
        assert_eq!(cmd.set_code, "td0");
        assert_eq!(cmd.set_name, "Magic Online Theme Decks");
        assert_eq!(cmd.release_date, "2009-08-26");
        assert_eq!(cmd.commander.len(), 1);
        assert_eq!(cmd.commander[0]["name"], "Rubinia Soulsinger");
        assert_eq!(cmd.main_count, 99);
        assert_eq!(cmd.sideboard_count, 0);
        let call = app.find_deck("Call of the Kor - Advanced Deck").unwrap();
        assert_eq!(call.main_count, 60);
        assert_eq!(call.sideboard.len(), 10);
        assert_eq!(call.sideboard_count, 15);
        assert_eq!(call.set_name, "Stronghold");
        assert_eq!(call.format.as_deref(), Some("standard"));
        assert_eq!(call.category.as_deref(), Some("guide"));
        let source = "https://www.mtggoldfish.com/deck/5783379";
        assert_eq!(call.source_url.as_deref(), Some(source));
        // Parse the plain-text fixture and compare core card fields to the JSON fixture.
        let parsed = parse_deck_text(
            std::str::from_utf8(FIXTURE_CALL_TXT).unwrap(),
            "call.txt",
        )
        .unwrap();
        assert_eq!(parsed.name.as_deref(), Some("Call of the Kor - Advanced Deck"));
        assert_eq!(parsed.release_date.as_deref(), Some("1998-03-02"));
        let main = parsed.section("Main Deck");
        assert_eq!(main.len(), 14);
        assert_eq!(main.iter().map(|c| c.count).sum::<i64>(), 60);
        let plains = main.iter().find(|c| c.name == "Plains").unwrap();
        assert_eq!(plains.set.as_deref(), Some("tmp"));
        assert_eq!(plains.number.as_deref(), Some("*"));
        let side = parsed.section("Sideboard");
        assert_eq!(side.len(), 10);
        assert_eq!(side.iter().map(|c| c.count).sum::<i64>(), 15);
        assert_eq!(side[0].name, "Angelic Renewal");
        let ench = parse_deck_text(
            std::str::from_utf8(FIXTURE_ENCHANTRESS_TXT).unwrap(),
            "ench.txt",
        )
        .unwrap();
        let cmd_cards = ench.section("Commander");
        assert_eq!(cmd_cards.len(), 1);
        assert_eq!(cmd_cards[0].name, "Rubinia Soulsinger");

        // Synthetic parser coverage: flags, set-only annotation, numeric number,
        // duplicate merge, COMMANDER prefix, tokens and two-faced token printings.
        let text = "// NAME: Parser Probe\n// SOURCE: local:test\n// DATE: 2024-01-02\n\
COMMANDER: 1 Leader [lea:3]\n\
2 Soldier [lea:4] [foil]\n\
2 Soldier [lea:4] [foil]\n\
1 Basic Land [M21]\n\
1 Helper [token]\n\nSideboard\n\
1 Token A // Token B [tla:1] [tla:2] [token]\n";
        let probe = parse_deck_text(text, "probe.txt").unwrap();
        assert_eq!(probe.name.as_deref(), Some("Parser Probe"));
        assert_eq!(probe.source.as_deref(), Some("local:test"));
        let leader = &probe.section("Commander")[0];
        assert_eq!(leader.set.as_deref(), Some("lea"));
        assert_eq!(leader.number.as_deref(), Some("3"));
        let soldier = probe.section("Main Deck").iter().find(|c| c.name == "Soldier").unwrap();
        assert!(soldier.foil);
        assert_eq!(soldier.set.as_deref(), Some("lea"));
        assert_eq!(soldier.number.as_deref(), Some("4"));
        let land = probe.section("Main Deck").iter().find(|c| c.name == "Basic Land").unwrap();
        assert_eq!(land.set.as_deref(), Some("M21"));
        assert_eq!(land.number, None);
        let helper = probe.section("Main Deck").iter().find(|c| c.name == "Helper").unwrap();
        assert!(helper.token);
        let tok = &probe.section("Sideboard")[0];
        assert!(tok.token);
        assert_eq!(tok.set.as_deref(), Some("tla // tla"));
        assert_eq!(tok.number.as_deref(), Some("1 // 2"));
        let mut merged = probe.clone();
        merged.merge_duplicates();
        let soldiers: Vec<&TextCard> = merged
            .section("Main Deck")
            .iter()
            .filter(|c| c.name == "Soldier")
            .collect();
        assert_eq!(soldiers.len(), 1);
        assert_eq!(soldiers[0].count, 4);

        // Parse error shapes.
        assert!(parse_deck_text("1 Card\n", "no-name.txt").is_err());
        assert!(parse_deck_text("// NAME: X\n0 Card\n", "zero.txt").is_err());
        assert!(parse_deck_text("// NAME: X\n1 Card [a] [b]\n", "two.txt").is_err());
    }

    #[test]
    fn p34_set_annotations_and_symbol_metadata() {
        let (_dir, app) = temp_app();
        let sets = app.sets_list().unwrap();
        assert_eq!(sets["count"], 10);
        assert_eq!(sets["symbol_source"]["available"], false);
        assert!(sets["symbol_source"]["asset"].is_null());
        assert!(sets["symbol_source"]["note"].as_str().unwrap().contains("No set symbol"));
        let blb = sets["sets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["code"] == "blb")
            .unwrap();
        assert_eq!(blb["name"], "Bloomburrow");
        assert_eq!(blb["symbol"]["available"], false);
        assert!(blb["symbol"]["asset"].is_null());
        assert_eq!(app.set_detail("BLB").unwrap()["set"]["code"], "blb");
        assert!(app.set_detail("zzz").is_err());
        let ann = app.annotations(None).unwrap();
        assert!(ann["total"].as_i64().unwrap() >= 15, "{ann}");
        let tmp = app.annotations(Some("tmp")).unwrap();
        assert_eq!(tmp["total"], 1);
        assert_eq!(tmp["annotations"][0]["name"], "Plains");
        assert_eq!(tmp["annotations"][0]["set_code"], "tmp");
        assert_eq!(tmp["annotations"][0]["number"], "*");
        let m21 = app.annotations(Some("lci")).unwrap();
        assert!(m21["total"].as_i64().unwrap() >= 1);
        let detail = app.set_detail("blb").unwrap();
        assert_eq!(detail["set"]["annotations"], 0);
        // Pool exposes annotation metadata.
        let pool = app.pool(Some("Plains"), Some("Call of the Kor - Advanced Deck"), None, None).unwrap();
        assert_eq!(pool["count"], 1);
        assert_eq!(pool["cards"][0]["annotated"], true);
        assert_eq!(pool["cards"][0]["set_code"], "tmp");
    }

    #[test]
    fn p34_validation_scripts_and_build_jsons() {
        let sources = embedded_decklist_sources();
        let names = validate_card_names_files(&sources).unwrap();
        assert_eq!(names["ok"], true, "{names}");
        assert_eq!(names["checked_decks"], 2);
        assert_eq!(names["valid_names"], 173);
        assert_eq!(names["errors"], json!([]));

        let meta = validate_metadata_files(&sources).unwrap();
        assert_eq!(meta["ok"], true, "{meta}");
        assert_eq!(meta["errors"], json!([]));

        let built = build_jsons_from_sources(&sources).unwrap();
        assert_eq!(built["ok"], true, "{built}");
        let decks = built["decks"].as_array().unwrap();
        assert_eq!(decks.len(), 2);
        assert_eq!(decks[0]["name"], "Call of the Kor - Advanced Deck");
        assert_eq!(decks[0]["type"], "Advanced Deck");
        assert_eq!(decks[0]["category"], "guide");
        assert_eq!(decks[0]["format"], "standard");
        assert_eq!(decks[0]["set_code"], "sth");
        assert_eq!(decks[0]["set_name"], "Stronghold");
        assert_eq!(decks[0]["release_date"], "1998-03-02");
        assert_eq!(
            decks[0]["source"],
            "https://www.mtggoldfish.com/deck/5783379"
        );
        let call_cards = decks[0]["cards"].as_object().unwrap();
        assert_eq!(call_cards["Main Deck"].as_array().unwrap().len(), 14);
        assert_eq!(call_cards["Sideboard"].as_array().unwrap().len(), 10);
        let plains = call_cards["Main Deck"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == "Plains")
            .unwrap();
        assert_eq!(plains["set"], "tmp");
        assert_eq!(plains["number"], "*");
        assert!(plains.get("count").is_some());
        assert_eq!(decks[1]["name"], "Enchantress Rubinia");
        assert_eq!(decks[1]["set_code"], "td0");
        assert_eq!(decks[1]["format"], "commander");
        let ench_cards = decks[1]["cards"].as_object().unwrap();
        assert_eq!(ench_cards["Commander"].as_array().unwrap()[0]["name"], "Rubinia Soulsinger");
        let ench_main = ench_cards["Main Deck"].as_array().unwrap();
        assert_eq!(ench_main.len(), 76);
        let ench_main_sum: i64 = ench_main
            .iter()
            .map(|c| c["count"].as_i64().unwrap())
            .sum();
        assert_eq!(ench_main_sum, 99);

        // Unknown card name + did-you-mean suggestion on a user-supplied decklist.
        let bad_names = vec![
            BuildSource {
                type_key: "advanced".into(),
                set_code: "sth".into(),
                filename: "Bad Names.txt".into(),
                label: "advanced/sth/Bad Names.txt".into(),
                text: "// NAME: Bad Names\n// SOURCE: local:test\n60 Disenchnt\n".into(),
            },
            BuildSource {
                type_key: "advanced".into(),
                set_code: "sth".into(),
                filename: "Bad Meta.txt".into(),
                label: "advanced/sth/Bad Meta.txt".into(),
                text: "// DATE: 1998-03-02\n60 Disenchant\n".into(),
            },
        ];
        let res = validate_card_names_files(&bad_names).unwrap();
        assert_eq!(res["ok"], false);
        let errs = res["errors"].as_array().unwrap();
        assert!(errs.iter().any(|e| e.as_str().unwrap().contains("Unknown card")));
        assert!(errs.iter().any(|e| e.as_str().unwrap().contains("did you mean")));
        let meta_bad = validate_metadata_files(&bad_names).unwrap();
        assert_eq!(meta_bad["ok"], false);
        let meta_errs = meta_bad["errors"].as_array().unwrap();
        assert!(meta_errs.iter().any(|e| e.as_str().unwrap().contains("no source provided")));
        assert!(meta_errs.iter().any(|e| e.as_str().unwrap().contains("no deck name")));
        // Internet-free local directory loader + build over temp tree.
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("advanced/sth")).unwrap();
        fs::write(
            dir.path().join("advanced/sth/Call of the Kor - Advanced Deck.txt"),
            FIXTURE_CALL_TXT,
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("cmd-mtgo/td0")).unwrap();
        fs::write(
            dir.path().join("cmd-mtgo/td0/Enchantress Rubinia.txt"),
            FIXTURE_ENCHANTRESS_TXT,
        )
        .unwrap();
        let loaded = load_decklist_dir(dir.path()).unwrap();
        assert_eq!(loaded.len(), 2);
        let built2 = build_jsons_from_sources(&loaded).unwrap();
        assert_eq!(built2["ok"], true, "{built2}");
        assert_eq!(built2["decks"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn p34_export_precon_decklists_exact() {
        let (dir, mut app) = temp_app();
        let (filename, txt) = app.deck_txt("Call of the Kor - Advanced Deck").unwrap();
        assert_eq!(filename, "Call of the Kor - Advanced Deck");
        assert_eq!(txt.as_bytes(), FIXTURE_CALL_TXT);
        assert_eq!(
            sha256_hex(txt.as_bytes()),
            "68b3299e9be4885b960c4c88020f9a17e3e60230abcdf1739a94a9e091ea0564"
        );
        let (_, ench) = app.deck_txt("Enchantress Rubinia").unwrap();
        assert_eq!(ench.as_bytes(), FIXTURE_ENCHANTRESS_TXT);
        assert!(ench.starts_with("// NAME: Enchantress Rubinia\n"));
        assert!(ench.contains("COMMANDER: 1 Rubinia Soulsinger\n"));
        assert!(ench.contains("3 Plains [td0:A142]\n"));
        let all = app.export_all_txt().unwrap();
        assert_eq!(all["count"], 6);
        let call_file = all["files"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["name"] == "Call of the Kor - Advanced Deck")
            .unwrap();
        assert_eq!(
            call_file["path"],
            "data/advanced/sth/Call of the Kor - Advanced Deck.txt"
        );
        assert_eq!(call_file["content"].as_str().unwrap().as_bytes(), FIXTURE_CALL_TXT);
        assert_eq!(
            call_file["sha256"],
            "68b3299e9be4885b960c4c88020f9a17e3e60230abcdf1739a94a9e091ea0564"
        );
        // Export files to disk like CLI export-all does.
        let out = dir.path().join("txttree");
        for file in all["files"].as_array().unwrap() {
            let dest = out.join(file["path"].as_str().unwrap());
            fs::create_dir_all(dest.parent().unwrap()).unwrap();
            fs::write(dest, file["content"].as_str().unwrap()).unwrap();
        }
        assert_eq!(
            fs::read(out.join("data/advanced/sth/Call of the Kor - Advanced Deck.txt")).unwrap(),
            FIXTURE_CALL_TXT
        );
        // JSON export + roundtrip.
        let exported = app.deck_export_json("Call of the Kor - Advanced Deck").unwrap();
        let fixture = fixture_deck("extra", "Call of the Kor - Advanced Deck");
        for key in [
            "name",
            "type",
            "category",
            "format",
            "set_code",
            "set_name",
            "release_date",
            "cards",
            "sideboard",
            "commander",
        ] {
            assert_eq!(exported[key], fixture[key], "mismatch on {key}");
        }
        assert_eq!(exported["source"], fixture["source"]);
        let all_json = app.export_all_json().unwrap();
        assert_eq!(all_json.as_array().unwrap().len(), 6);
        let raw = serde_json::to_string(&all_json).unwrap();
        let res = app.import_payload(&raw, "test:roundtrip").unwrap();
        assert_eq!(res["total"], 6);
        assert_eq!(res["imported"], 6);
        assert_eq!(res["inserted"], 0);
        assert_eq!(res["updated"], 6);
        assert_eq!(res["skipped"], 0);
        assert_eq!(res["provenance_recorded"], true);
        assert_eq!(app.export_all_json().unwrap(), all_json);
        // Export of a text-parsed decklist imports and re-exports identically.
        let parsed = app
            .parse_decklist(
                std::str::from_utf8(FIXTURE_CALL_TXT).unwrap(),
                "advanced",
                "sth",
            )
            .unwrap();
        assert_eq!(parsed["name"], "Call of the Kor - Advanced Deck");
        assert_eq!(parsed["sideboard"].as_array().unwrap().len(), 10);
        let parsed_raw = serde_json::to_string(&json!([parsed])).unwrap();
        let imp = app.import_payload(&parsed_raw, "test:parsed-text").unwrap();
        assert_eq!(imp["imported"], 1);
        assert_eq!(imp["updated"], 1);
    }

    #[test]
    fn p34_browse_filters_pagination_and_pool() {
        let (_dir, app) = temp_app();
        let all = app.list_decks(&ListQuery::default()).unwrap();
        assert_eq!(all["total"], 6);
        let hare = app
            .list_decks(&ListQuery {
                q: Some("hare".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(hare["total"], 1);
        assert_eq!(hare["decks"][0]["name"], "Hare Raising");
        let starters = app
            .list_decks(&ListQuery {
                type_: Some("starter kit".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(starters["total"], 3);
        let set = app
            .list_decks(&ListQuery {
                set: Some("blb".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(set["total"], 1);
        let fmt = app
            .list_decks(&ListQuery {
                format: Some("commander".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(fmt["total"], 1);
        assert_eq!(fmt["decks"][0]["name"], "Enchantress Rubinia");
        let cat = app
            .list_decks(&ListQuery {
                category: Some("guide".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(cat["total"], 1);
        let none = app
            .list_decks(&ListQuery {
                q: Some("zzzz-no-match".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(none["total"], 0);
        assert_eq!(none["count"], 0);
        let page = app
            .list_decks(&ListQuery {
                limit: Some(2),
                offset: Some(1),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(page["total"], 6);
        assert_eq!(page["count"], 2);
        assert_eq!(page["decks"][0]["id"], 2);
        assert!(app
            .list_decks(&ListQuery {
                limit: Some(-1),
                ..Default::default()
            })
            .is_err());
        assert!(app
            .list_decks(&ListQuery {
                limit: Some(1001),
                ..Default::default()
            })
            .is_err());
        assert!(app
            .list_decks(&ListQuery {
                offset: Some(-1),
                ..Default::default()
            })
            .is_err());
        let err = app.find_deck("does not exist").unwrap_err();
        assert!(format!("{err:#}").starts_with("not_found:"), "{err:#}");

        let pool_all = app.pool(None, None, None, None).unwrap();
        assert_eq!(pool_all["precon_only"], true);
        assert!(pool_all["total"].as_i64().unwrap() >= 190, "{pool_all}");
        let plains = app.pool(Some("plains"), None, None, None).unwrap();
        assert!(plains["count"].as_i64().unwrap() >= 4, "{plains}");
        for card in plains["cards"].as_array().unwrap() {
            assert!(card["name"].as_str().unwrap().to_lowercase().contains("plains"));
        }
        let rubinia = app.pool(Some("Rubinia"), None, Some("commander"), None).unwrap();
        assert_eq!(rubinia["count"], 1);
        assert_eq!(rubinia["cards"][0]["name"], "Rubinia Soulsinger");
        assert_eq!(rubinia["cards"][0]["board"], "commander");
        let by_deck = app
            .pool(Some("Forest"), Some("Enchantress Rubinia"), Some("main"), None)
            .unwrap();
        assert_eq!(by_deck["count"], 1);
        assert_eq!(by_deck["cards"][0]["count"], 10);
        let side = app
            .pool(
                None,
                Some("Call of the Kor - Advanced Deck"),
                Some("sideboard"),
                None,
            )
            .unwrap();
        assert_eq!(side["count"], 10);
        assert!(app.pool(None, None, Some("board"), None).is_err());
        assert!(app.pool(None, Some("No Such Deck"), None, None).is_err());
        let limited = app.pool(Some("Plains"), None, None, Some(1)).unwrap();
        assert_eq!(limited["count"], 1);
        assert!(limited["total"].as_i64().unwrap() >= 4);
    }

    #[test]
    fn p34_import_validation_and_status_policy() {
        let (dir, mut app) = temp_app();
        let doc = fixture_doc("extra");
        let bad = json!([
            {"type": "Advanced Deck", "set_code": "sth", "set_name": "Stronghold", "release_date": "1998-03-02", "cards": [], "sideboard": []},
            {"name": "Bad Card", "type": "Advanced Deck", "set_code": "sth", "set_name": "Stronghold", "release_date": "1998-03-02", "cards": [{"name": "X", "count": 1}], "sideboard": []},
            {"name": "No Date", "type": "Advanced Deck", "set_code": "sth", "set_name": "Stronghold", "cards": [], "sideboard": []},
        ]);
        let raw = serde_json::to_string(&bad).unwrap();
        let res = app.import_payload(&raw, "test:import").unwrap();
        assert_eq!(res["total"], 3);
        assert_eq!(res["imported"], 0);
        assert_eq!(res["skipped"], 3);
        let errors = res["errors"].as_array().unwrap();
        assert_eq!(errors.len(), 3);
        assert_eq!(errors[0]["errors"], json!(["name"]));
        assert_eq!(
            errors[1]["errors"],
            json!(["cards[0].set_code"])
        );
        assert_eq!(errors[2]["errors"], json!(["release_date"]));
        let prov = fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap();
        assert!(prov.contains("import:test:import"));
        assert!(prov.contains(&sha256_hex(raw.as_bytes())));
        assert!(app.import_payload("{\"foo\": 1}", "test:bad").is_err());
        assert!(app.import_payload("not json", "test:bad").is_err());
        let err = app.import_payload("{\"foo\": 1}", "test:bad").unwrap_err();
        assert!(format!("{err:#}").starts_with("bad_request:"), "{err:#}");

        // Upstream build_jsons section-object shape import (cards + `set` alias).
        let built_shape = json!({
            "name": "Shape Probe",
            "type": "Advanced Deck",
            "category": "guide",
            "format": "standard",
            "set_code": "sth",
            "set_name": "Stronghold",
            "release_date": "1998-03-02",
            "cards": {
                "Main Deck": [{"name": "Disenchant", "count": 4, "set": "tmp", "number": "*"}],
                "Sideboard": [{"name": "Armageddon", "count": 1}]
            },
            "source": "local:test"
        });
        let raw2 = serde_json::to_string(&json!({"decks": [built_shape]})).unwrap();
        let res2 = app.import_payload(&raw2, "test:shape").unwrap();
        assert_eq!(res2["imported"], 1);
        let shape = app.find_deck("Shape Probe").unwrap();
        assert_eq!(shape.cards[0]["set_code"], "tmp");
        assert_eq!(shape.cards[0]["number"], "*");
        assert_eq!(shape.sideboard[0]["set_code"], "sth");
        assert_eq!(shape.sideboard[0]["number"], "*");
        assert_eq!(shape.source_url.as_deref(), Some("local:test"));
        let _ = doc;

        let status = app.status_summary().unwrap();
        assert_eq!(status["port"], PORT_ID);
        assert_eq!(status["version"], VERSION);
        assert_eq!(status["decks"], 7);
        assert_eq!(status["sets_count"], 10);
        assert_eq!(status["source_policy"]["scraping"], false);
        assert_eq!(status["source_policy"]["network"], false);
        assert_eq!(status["source_policy"]["third_party_mirror"], false);
        assert_eq!(status["source_policy"]["ruby_runtime"], false);
        assert_eq!(status["source_policy"]["runtime"], "rust-single-binary");
        assert_eq!(status["fixtures"].as_array().unwrap().len(), 7);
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
        assert_eq!(status["deck_types"].as_array().unwrap().len(), 4);
        let health = app.health_extra().unwrap();
        assert_eq!(health["decks"], 7);
        assert!(health["cards"].as_i64().unwrap() >= 190);
        assert_eq!(health["sets"], 10);
        assert_eq!(health["api"], "/api");
        assert_eq!(dir.path().join("port.sqlite3").exists(), true);
    }
}
