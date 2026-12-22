//! Pure clean-room behavior core for port-p23-macaco.
//!
//! Implements the user-visible behavior of shagu/macaco's file-per-card
//! collection organiser: filename parsing and naming, duplicate handling,
//! text import/export (Macaco, ManaBox, Deckstats), filter grammar,
//! collection statistics, metadata locale/price resolution and theme rules.
//! No upstream code or data is copied; fixtures are authored synthetic samples.

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;
use std::time::UNIX_EPOCH;

pub const METADATA_SCHEMA: &str = "port-p23-macaco.metadata.v1";
pub const ATTRIBUTION: &str = "Clean-room parity port of shagu/macaco file-per-card collection organisation: user-supplied folders and fixtures only; never scrapes Scryfall or other sites and bundles no card art.";

pub const LANGUAGES: [(&str, &str); 17] = [
    ("grc", "Ancient Greek"),
    ("ar", "Arabic"),
    ("cs", "Chinese Simplified"),
    ("ct", "Chinese Traditional"),
    ("en", "English"),
    ("fr", "French"),
    ("de", "German"),
    ("he", "Hebrew"),
    ("it", "Italian"),
    ("jp", "Japanese"),
    ("kr", "Korean"),
    ("la", "Latin"),
    ("ph", "Phyrexian"),
    ("pt", "Portuguese (Brazil)"),
    ("ru", "Russian"),
    ("sa", "Sanskrit"),
    ("sp", "Spanish"),
];

pub const THEME_LIST: [&str; 5] = ["rounded", "legacy", "glass", "cupertino", "oled"];
pub const THEME_FALLBACK: &str = "rounded";

pub fn language_code(input: &str) -> String {
    for (code, name) in LANGUAGES {
        if input.eq_ignore_ascii_case(name) {
            return code.to_string();
        }
    }
    input.to_string()
}

pub fn scryfall_language(code: &str) -> &str {
    match code {
        "sp" => "es",
        "jp" => "ja",
        "kr" => "ko",
        "cs" => "zhs",
        "ct" => "zht",
        other => other,
    }
}

// ---------------------------------------------------------------------------
// Settings and themes
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Settings {
    #[serde(default)]
    pub path: String,
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default = "default_currency")]
    pub currency: String,
    #[serde(default = "default_ui_language", rename = "uiLanguage")]
    pub ui_language: String,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_dark_mode", rename = "darkMode")]
    pub dark_mode: String,
    #[serde(default = "default_true", rename = "emptyFolders")]
    pub empty_folders: bool,
}

fn default_language() -> String { "de".into() }
fn default_currency() -> String { "eur".into() }
fn default_ui_language() -> String { "en".into() }
fn default_theme() -> String { "rounded".into() }
fn default_dark_mode() -> String { "auto".into() }
fn default_true() -> bool { true }

impl Default for Settings {
    fn default() -> Self {
        Settings {
            path: String::new(),
            language: default_language(),
            currency: default_currency(),
            ui_language: default_ui_language(),
            theme: default_theme(),
            dark_mode: default_dark_mode(),
            empty_folders: true,
        }
    }
}

impl Settings {
    pub fn from_json(value: &Value) -> Settings {
        let mut s = Settings::default();
        if let Some(v) = value.as_object() {
            if let Some(x) = v.get("path").and_then(Value::as_str) { s.path = x.to_string(); }
            if let Some(x) = v.get("language").and_then(Value::as_str) { s.language = x.to_string(); }
            if let Some(x) = v.get("currency").and_then(Value::as_str) { s.currency = x.to_string(); }
            if let Some(x) = v.get("uiLanguage").and_then(Value::as_str) { s.ui_language = x.to_string(); }
            if let Some(x) = v.get("theme").and_then(Value::as_str) { s.theme = x.to_string(); }
            if let Some(x) = v.get("darkMode").and_then(Value::as_str) { s.dark_mode = x.to_string(); }
            if let Some(x) = v.get("emptyFolders").and_then(Value::as_bool) { s.empty_folders = x; }
        }
        s
    }
}

pub fn theme_label(name: &str) -> &'static str {
    match theme_key(name) {
        "rounded" => "Default",
        "legacy" => "Legacy",
        "glass" => "Glass",
        "cupertino" => "Cupertino",
        "oled" => "OLED",
        _ => "Default",
    }
}

pub fn theme_key(name: &str) -> &'static str {
    match name {
        "rounded" => "rounded",
        "legacy" => "legacy",
        "glass" => "glass",
        "cupertino" => "cupertino",
        "oled" => "oled",
        _ => THEME_FALLBACK,
    }
}

pub fn theme_scheme(name: &str) -> &'static str {
    match theme_key(name) {
        "glass" => "light",
        "oled" => "dark",
        _ => "system",
    }
}

/// Resolve a theme + darkMode choice + OS dark flag to light/dark, matching
/// macaco's `themes.resolve`: single-mode themes always win.
pub fn resolve_theme_mode(name: &str, dark_mode: &str, system_dark: bool) -> &'static str {
    let scheme = theme_scheme(name);
    if scheme != "system" { return scheme; }
    if dark_mode == "light" { return "light"; }
    if dark_mode == "dark" { return "dark"; }
    if system_dark { "dark" } else { "light" }
}

/// CSS custom properties for a theme/mode pair: flat map of `--name` -> value.
pub fn theme_tokens(name: &str, mode: &str) -> BTreeMap<String, String> {
    let key = theme_key(name);
    let palette_mode = if key == "glass" { "light" } else if key == "oled" { "dark" } else if mode == "dark" { "dark" } else { "light" };
    let (page, header, sidebar, content, panel, text_dark, text_normal, text_light, border_dark, border_normal, border_light, widget_dark, widget_normal, widget_light, hover, select, accent, notify) = if palette_mode == "dark" {
        let base = if key == "oled" {
            ("#000000", "#000000", "#000000", "#000000", "#050505",
             "#7d7d7d", "#f2f2f2", "#ffffff",
             "#000000", "#1a1a1a", "#262626",
             "#0f0f0f", "#171717", "#090909",
             "#101010", "#1a1a1a", "#0b2c49", "#4f9bff")
        } else {
            ("#373737", "#2d2d2d", "#373737", "#232323", "#373737",
             "#828282", "#e6e6e6", "#ffffff",
             "#141414", "#1e1e1e", "#282828",
             "#282828", "#323232", "#3c3c3c",
             "#2d2d2d", "#1e1e1e", "#2c3b50", "#15539e")
        };
        base
    } else if key == "glass" {
        ("#eef5ff", "#dce9f8", "#eef5ff", "#ffffff", "#eef5ff",
         "#5d6b7a", "#17222e", "#000000",
         "rgba(110,150,195,0.55)", "rgba(110,150,195,0.40)", "rgba(190,215,240,0.65)",
         "rgba(205,226,248,0.9)", "#ffffff", "#f5f5f5",
         "#e6e6e6", "#d7d7d7", "#c3d9f7", "#3584e4")
    } else {
        ("#f5f5f5", "#d7d7d7", "#f5f5f5", "#ffffff", "#f5f5f5",
         "#787878", "#141414", "#000000",
         "#b9b9b9", "#c3c3c3", "#cdcdcd",
         "#d7d7d7", "#ffffff", "#f5f5f5",
         "#e6e6e6", "#d7d7d7", "#c3d9f7", "#3584e4")
    };
    let (radius, shadow, blur) = match key {
        "oled" => ("3px", "0 6px 18px rgba(0,0,0,0.8)", "none"),
        "legacy" => ("0px", "none", "none"),
        "glass" => ("8px", "0 6px 20px rgba(41,72,110,0.18)", "blur(14px)"),
        "cupertino" => ("10px", "0 8px 24px rgba(0,0,0,0.16)", "blur(18px)"),
        _ => ("8px", "0 6px 18px rgba(0,0,0,0.18)", "none"),
    };
    let mut out = BTreeMap::new();
    for (k, v) in [
        ("--surface-page", page), ("--surface-header", header), ("--surface-sidebar", sidebar),
        ("--surface-content", content), ("--surface-panel", panel),
        ("--font-dark", text_dark), ("--font-normal", text_normal), ("--font-light", text_light),
        ("--border-dark", border_dark), ("--border-normal", border_normal), ("--border-light", border_light),
        ("--widget-dark", widget_dark), ("--widget-normal", widget_normal), ("--widget-light", widget_light),
        ("--color-hover", hover), ("--color-select", select), ("--color-accent", accent), ("--color-notify", notify),
        ("--radius", radius), ("--radius-sm", if key == "oled" { "2px" } else { "4px" }),
        ("--border-width", "1px"), ("--shadow", shadow), ("--blur", blur), ("--backdrop", page),
    ] {
        out.insert(k.to_string(), v.to_string());
    }
    out
}

// ---------------------------------------------------------------------------
// Cards, prices, naming, scanning
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Card {
    #[serde(default)]
    pub name: String,
    pub edition: String,
    pub number: String,
    pub language: String,
    #[serde(default)]
    pub foil: bool,
    #[serde(default)]
    pub collection: String,
    #[serde(default)]
    pub folder: String,
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub mtime: i64,
    #[serde(default)]
    pub fsurl: String,
    #[serde(default)]
    pub metadata: Value,
}

pub fn card_identifier(card: &Card) -> String {
    format!(
        "{}.{}.{}{}",
        card.edition,
        card.number,
        card.language,
        if card.foil { ".f" } else { "" }
    )
}

pub fn cardkingdom(prices: &[f64], foil: bool) -> f64 {
    prices.get(if foil { 1 } else { 0 }).copied().unwrap_or(0.0)
}

pub fn cardmarket(prices: &[f64], foil: bool) -> f64 {
    prices.get(if foil { 3 } else { 2 }).copied().unwrap_or(0.0)
}

/// Best price in the selected currency; falls back to the other market when
/// the preferred price is zero, matching macaco's shared/card.js.
pub fn card_price(prices: &[f64], foil: bool, currency: &str) -> f64 {
    if currency == "usd" {
        let ck = cardkingdom(prices, foil);
        if ck != 0.0 { ck } else { cardmarket(prices, foil) }
    } else {
        let cm = cardmarket(prices, foil);
        if cm != 0.0 { cm } else { cardkingdom(prices, foil) }
    }
}

pub fn price_symbol(currency: &str) -> &'static str {
    if currency == "usd" { "$" } else { "€" }
}

/// Shared price colour thresholds; null means the caller's base colour.
pub fn price_color(value: f64) -> Option<&'static str> {
    if value >= 10.0 { Some("#f22") }
    else if value >= 5.0 { Some("#f62") }
    else if value >= 1.0 { Some("#fa2") }
    else { None }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ParsedName {
    pub name: String,
    pub edition: String,
    pub number: String,
    pub language: String,
    pub foil: bool,
}

/// Parse macaco's `Name [edition.number.language(.foil)].jpg` convention.
/// Prefix is optional (empty becomes `Unknown`), `|` is shown as `/`, and a
/// fourth dot segment marks a foil copy.
pub fn parse_filename(file: &str) -> Option<ParsedName> {
    let start = file.find('[')?;
    let tail = &file[start + 1..];
    let rel_end = tail.find(']')?;
    let end = start + 1 + rel_end;
    let mut prefix = &file[..start];
    if let Some(stripped) = prefix.strip_suffix(' ') {
        prefix = stripped;
    }
    let name_raw = if prefix.is_empty() { "Unknown" } else { prefix };
    let meta = &file[start + 1..end];
    let parts: Vec<&str> = meta.split('.').collect();
    if parts.len() < 3 || parts[0].is_empty() || parts[1].is_empty() || parts[2].is_empty() {
        return None;
    }
    Some(ParsedName {
        name: name_raw.replace('|', "/"),
        edition: parts[0].to_string(),
        number: parts[1].to_string(),
        language: parts[2].to_string(),
        foil: parts.len() > 3,
    })
}

fn natural_chunks(s: &str) -> Vec<(bool, String)> {
    let mut out: Vec<(bool, String)> = Vec::new();
    let mut cur = String::new();
    let mut cur_digit = false;
    for ch in s.chars() {
        let d = ch.is_ascii_digit();
        if !cur.is_empty() && d != cur_digit {
            out.push((cur_digit, cur));
            cur = String::new();
        }
        cur_digit = d;
        cur.push(ch);
    }
    if !cur.is_empty() { out.push((cur_digit, cur)); }
    out
}

/// Numeric-aware comparison equivalent to `localeCompare(..., {numeric:true})`
/// for card collector numbers.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let ca = natural_chunks(a);
    let cb = natural_chunks(b);
    for (x, y) in ca.iter().zip(cb.iter()) {
        let ord = if x.0 && y.0 {
            let xn = x.1.trim_start_matches('0');
            let yn = y.1.trim_start_matches('0');
            let xn = if xn.is_empty() { "0" } else { xn };
            let yn = if yn.is_empty() { "0" } else { yn };
            xn.len().cmp(&yn.len()).then_with(|| xn.cmp(yn)).then_with(|| x.1.len().cmp(&y.1.len()))
        } else {
            x.1.cmp(&y.1)
        };
        if ord != Ordering::Equal { return ord; }
    }
    ca.len().cmp(&cb.len())
}

pub fn card_text_sort(a: &Card, b: &Card) -> Ordering {
    if a.edition != b.edition {
        return a.edition.cmp(&b.edition);
    }
    natural_cmp(&a.number, &b.number)
}

/// Sort a copy and group duplicates by key preserving the sorted encounter
/// order (the same shape as textfile.grouped).
pub fn group_cards<F: Fn(&Card) -> String>(cards: &[Card], key: F) -> Vec<Vec<Card>> {
    let mut sorted = cards.to_vec();
    sorted.sort_by(card_text_sort);
    let mut groups: Vec<Vec<Card>> = Vec::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    for card in sorted {
        let id = key(&card);
        if let Some(idx) = seen.get(&id) {
            groups[*idx].push(card);
        } else {
            let idx = groups.len();
            seen.insert(id, idx);
            groups.push(vec![card]);
        }
    }
    groups
}

pub fn folder_escape(folder: &str) -> String {
    folder.replace('\\', "/").replacen(':', "\\:", 1)
}

pub fn macaco_cards_export(cards: &[Card], folder: Option<&str>) -> String {
    let mut out = String::new();
    for group in group_cards(cards, card_identifier) {
        let card = &group[0];
        let line = format!("{}x {} [{}]", group.len(), card.name, card_identifier(card));
        if let Some(folder) = folder {
            out.push_str(&format!("{}: {}\r\n", folder_escape(folder), line));
        } else {
            out.push_str(&format!("{}\r\n", line));
        }
    }
    out
}

pub fn macaco_export_map(collection: &BTreeMap<String, Vec<Card>>) -> String {
    let mut out = String::new();
    for (folder, cards) in collection {
        out.push_str(&macaco_cards_export(cards, Some(folder)));
    }
    out
}

pub fn manabox_cards_export(cards: &[Card]) -> String {
    let mut out = String::new();
    for group in group_cards(cards, |c| {
        format!("{}.{}{}", c.edition, c.number, if c.foil { ".f" } else { "" })
    }) {
        let card = &group[0];
        out.push_str(&format!(
            "{} {} ({}) {}{}\r\n",
            group.len(),
            card.name,
            card.edition.to_uppercase(),
            card.number,
            if card.foil { " F" } else { "" }
        ));
    }
    out
}

pub fn manabox_export_map(collection: &BTreeMap<String, Vec<Card>>) -> String {
    let mut out = String::new();
    for cards in collection.values() {
        out.push_str(&manabox_cards_export(cards));
    }
    out
}

pub fn deckstats_cards_export(cards: &[Card]) -> String {
    let mut out = String::new();
    for group in group_cards(cards, |c| {
        format!("{}.{}{}", c.edition, c.number, if c.foil { ".f" } else { "" })
    }) {
        let card = &group[0];
        out.push_str(&format!(
            "{} [{}#{}] {}{}\r\n",
            group.len(),
            card.edition.to_uppercase(),
            card.number,
            card.name,
            if card.foil { " *F*" } else { "" }
        ));
    }
    out
}

pub fn deckstats_export_map(collection: &BTreeMap<String, Vec<Card>>) -> String {
    let mut out = String::from("//Main\r\n");
    for cards in collection.values() {
        out.push_str(&deckstats_cards_export(cards));
    }
    out
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ImportedCard {
    pub edition: Option<String>,
    pub number: Option<String>,
    pub language: Option<String>,
    pub foil: bool,
    pub folder: String,
    pub amount: u32,
    pub name: Option<String>,
}

fn split_bracket(s: &str) -> Option<(&str, &str)> {
    let last = s.rfind(']')?;
    let first = s[..last].find('[')?;
    let mut prefix = &s[..first];
    if let Some(stripped) = prefix.strip_suffix(' ') {
        prefix = stripped;
    }
    Some((prefix, &s[first + 1..last]))
}

fn meta_parts(meta: &str) -> (Option<String>, Option<String>, Option<String>, bool) {
    let parts: Vec<&str> = meta.split('.').collect();
    let get = |i: usize| parts.get(i).filter(|x| !x.is_empty()).map(|x| x.to_string());
    (get(0), get(1), get(2), parts.len() > 3)
}

fn parse_nonneg_digits(s: &str, allow_x: bool) -> Option<u32> {
    let mut t = s.trim();
    if allow_x {
        if let Some(stripped) = t.strip_prefix('x').or_else(|| t.strip_prefix('X')) {
            t = stripped;
        }
        if let Some(stripped) = t.strip_suffix('x').or_else(|| t.strip_suffix('X')) {
            t = stripped;
        }
    }
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_digit()) { return None; }
    t.parse::<u32>().ok().filter(|n| *n > 0)
}

/// Parse one line in Macaco collection/decklist, ManaBox or Deckstats shape.
fn parse_nx_bracket(s: &str) -> Option<(u32, &str, &str)> {
    let xpos = s.find("x ").or_else(|| s.find("X "))?;
    let amount = parse_nonneg_digits(&s[..xpos], false)?;
    let (name, meta) = split_bracket(&s[xpos + 2..])?;
    Some((amount, name, meta))
}

pub fn parse_text_line(line: &str, dir: &str) -> Option<ImportedCard> {
    let escaped = line.replace("\\:", "_!COLON!_");
    let restore_name = |s: &str| s.replace("_!COLON!_", ":");

    // 1. collection line: folder: Nx Name [edition.number.language.foil?]
    if let Some(colon) = escaped.find(": ") {
        let folder_raw = &escaped[..colon];
        if !folder_raw.is_empty() {
            if let Some((amount, name, meta)) = parse_nx_bracket(&escaped[colon + 2..]) {
                let (edition, number, language, foil) = meta_parts(meta);
                return Some(ImportedCard {
                    edition,
                    number,
                    language,
                    foil,
                    folder: folder_raw.replace("_!COLON!_", ":").replace('\\', "/"),
                    amount,
                    name: Some(restore_name(name)),
                });
            }
        }
    }

    // 2. macaco decklist line: Nx Name [edition.number.language.foil?]
    if let Some((amount, name, meta)) = parse_nx_bracket(&escaped) {
        let (edition, number, language, foil) = meta_parts(meta);
        return Some(ImportedCard {
            edition,
            number,
            language,
            foil,
            folder: dir.to_string(),
            amount,
            name: Some(restore_name(name)),
        });
    }

    // 3. ManaBox: N[x] Name (SET) NUMBER [F]
    let trimmed = escaped.trim();
    if let Some((amount, rest)) = split_leading_amount(trimmed) {
        if let Some((name, edition, number, foil)) = parse_manabox_tail(rest) {
            return Some(ImportedCard {
                edition: Some(edition.to_ascii_lowercase()),
                number: Some(number),
                language: None,
                foil,
                folder: dir.to_string(),
                amount,
                name: Some(restore_name(&name)),
            });
        }
        // 4. Deckstats: N[x] [SET#NUMBER] Name [*F*| F]
        if let Some((edition, number, name_raw)) = parse_deckstats_tail(rest) {
            let mut name = restore_name(name_raw.split('#').next().unwrap_or("").trim());
            let foil = name.contains("*F*") || name.ends_with(" F");
            name = name.replace("*F*", "");
            if name.ends_with(" F") {
                name.truncate(name.len() - 2);
            }
            let name = name.trim().to_string();
            return Some(ImportedCard {
                edition: Some(edition.to_ascii_lowercase()),
                number: Some(number),
                language: None,
                foil,
                folder: dir.to_string(),
                amount,
                name: Some(name),
            });
        }
    }
    None
}

fn split_leading_amount(s: &str) -> Option<(u32, &str)> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() { i += 1; }
    if i == 0 { return None; }
    let amount: u32 = s[..i].parse().ok().filter(|n| *n > 0)?;
    let mut rest = &s[i..];
    if rest.starts_with('x') || rest.starts_with('X') { rest = &rest[1..]; }
    if !rest.starts_with(char::is_whitespace) { return None; }
    rest = rest.trim_start();
    if rest.is_empty() { return None; }
    Some((amount, rest))
}

fn parse_manabox_tail(rest: &str) -> Option<(String, String, String, bool)> {
    // Name (SET) NUMBER [F] — find the last "(SET)" group such that the
    // remainder is one token plus optional F at end.
    let mut search_from = 0usize;
    while let Some(rel) = rest[search_from..].find('(') {
        let open = search_from + rel;
        let Some(close_rel) = rest[open + 1..].find(')') else { break; };
        let close = open + 1 + close_rel;
        let set = &rest[open + 1..close];
        if !set.is_empty() && set.chars().all(|c| c.is_ascii_alphanumeric()) {
            let after = rest[close + 1..].trim();
            let mut tokens: Vec<&str> = after.split_whitespace().collect();
            let mut foil = false;
            if tokens.len() == 2 && (tokens[1].eq_ignore_ascii_case("F")) {
                foil = true;
                tokens.pop();
            }
            if tokens.len() == 1 && !tokens[0].is_empty() {
                let name = rest[..open].trim();
                if !name.is_empty() {
                    return Some((name.to_string(), set.to_string(), tokens[0].to_string(), foil));
                }
            }
        }
        search_from = open + 1;
    }
    None
}

fn parse_deckstats_tail(rest: &str) -> Option<(String, String, String)> {
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('[')?;
    let close = rest.find(']')?;
    let inside = &rest[..close];
    let hash = inside.find('#')?;
    let set = &inside[..hash];
    let number = &inside[hash + 1..];
    if set.is_empty() || !set.chars().all(|c| c.is_ascii_alphanumeric()) { return None; }
    if number.is_empty() || number.chars().any(|c| c.is_whitespace() || c == ']') { return None; }
    let after = &rest[close + 1..];
    if !after.starts_with(char::is_whitespace) { return None; }
    let name = after.trim();
    if name.is_empty() { return None; }
    Some((set.to_string(), number.to_string(), name.to_string()))
}

/// Parse an entire macaco/Deckstats/ManaBox text file into imported cards.
pub fn import_text(contents: &str, folder: &str) -> Vec<ImportedCard> {
    let mut cards = Vec::new();
    let mut section = String::new();
    for line in contents.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let trimmed = line.trim();
        if trimmed.starts_with("//") {
            section = trimmed[2..].trim().to_ascii_lowercase();
            continue;
        }
        let sub = match section.as_str() {
            "sideboard" => Some("Sideboard"),
            "maybeboard" => Some("Maybeboard"),
            _ => None,
        };
        let dir = match sub {
            Some(sub) => {
                if folder == "." { sub.to_string() } else { format!("{folder}/{sub}") }
            }
            None => folder.to_string(),
        };
        if let Some(card) = parse_text_line(line, &dir) {
            for _ in 0..card.amount {
                let mut one = card.clone();
                one.amount = 1;
                cards.push(one);
            }
        }
    }
    cards
}

pub fn relative_folder(base: &Path, dir: &Path) -> String {
    let rel = dir.strip_prefix(base).unwrap_or(dir);
    let s = rel.to_string_lossy().replace('\\', "/");
    if s.is_empty() { ".".to_string() } else { s }
}

/// Recursively scan a collection folder, skipping hidden entries and files
/// that do not match the bracketed identifier pattern.
pub fn scan_collection(root: &Path) -> Result<BTreeMap<String, Vec<Card>>> {
    if !root.is_dir() {
        bail!("collection folder does not exist or is not a directory: {}", root.display());
    }
    let mut out: BTreeMap<String, Vec<Card>> = BTreeMap::new();
    scan_dir(root, root, &mut out)?;
    Ok(out)
}

fn scan_dir(base: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<Card>>) -> Result<()> {
    let folder = relative_folder(base, dir);
    out.entry(folder.clone()).or_default();
    let mut entries: Vec<_> = fs::read_dir(dir)
        .with_context(|| format!("read dir {}", dir.display()))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.len() > 1 && name.starts_with('.') { continue; }
        let path = entry.path();
        let stat = fs::metadata(&path).with_context(|| format!("stat {}", path.display()))?;
        if stat.is_dir() {
            scan_dir(base, &path, out)?;
            continue;
        }
        let Some(parsed) = parse_filename(&name) else { continue; };
        let mtime = stat.modified().ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        out.entry(folder.clone()).or_default().push(Card {
            name: parsed.name,
            edition: parsed.edition,
            number: parsed.number,
            language: parsed.language,
            foil: parsed.foil,
            collection: base.display().to_string(),
            folder: folder.clone(),
            file: name,
            mtime,
            fsurl: path.display().to_string(),
            metadata: json!({}),
        });
    }
    Ok(())
}

pub fn collection_cards(collection: &BTreeMap<String, Vec<Card>>) -> Vec<Card> {
    collection.values().flatten().cloned().collect()
}

/// First owned card per lowercase `edition.number` printing.
pub fn collection_printings(collection: &BTreeMap<String, Vec<Card>>) -> BTreeMap<String, Card> {
    let mut owned = BTreeMap::new();
    for cards in collection.values() {
        for card in cards {
            let key = format!("{}.{}", card.edition.to_lowercase(), card.number.to_lowercase());
            owned.entry(key).or_insert_with(|| card.clone());
        }
    }
    owned
}

pub fn owned_counts(collection: &BTreeMap<String, Vec<Card>>) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for key in collection_printings(collection).keys() {
        let edition = key.split('.').next().unwrap_or("").to_string();
        *counts.entry(edition).or_insert(0usize) += 1;
    }
    counts
}

pub fn variant_list(collection: &BTreeMap<String, Vec<Card>>, edition: &str, number: &str) -> Vec<Value> {
    let mut out = Vec::new();
    for cards in collection.values() {
        for card in cards {
            if card.edition.eq_ignore_ascii_case(edition) && card.number.eq_ignore_ascii_case(number) {
                out.push(json!({
                    "path": card.fsurl,
                    "mtime": card.mtime,
                    "language": card.language,
                    "foil": card.foil
                }));
            }
        }
    }
    out
}

pub fn next_card_filename(
    collection_root: &Path,
    folder: &str,
    card: &Card,
    current_fsurl: Option<&str>,
) -> Result<(String, String)> {
    let id = card_identifier(card);
    let dir = collection_root.join(folder);
    for count in 1..=100_000u32 {
        let filename = format!("[{}]({}).jpg", id, count);
        let full = dir.join(&filename);
        let full_str = full.display().to_string();
        if !full.exists() || current_fsurl == Some(full_str.as_str()) {
            return Ok((filename, full_str));
        }
    }
    bail!("could not allocate unique filename for [{id}] in {}", dir.display());
}

pub fn is_jpeg(bytes: &[u8]) -> bool {
    bytes.len() >= 3 && bytes[0] == 0xff && bytes[1] == 0xd8 && bytes[2] == 0xff
}

pub fn parse_cache_name(name: &str) -> Option<(&str, String, String)> {
    let (kind, rest) = if let Some(r) = name.strip_prefix("full_[") {
        ("full", r)
    } else if let Some(r) = name.strip_prefix("preview_[") {
        ("preview", r)
    } else {
        return None;
    };
    let inner = rest.strip_suffix("].jpg")?;
    if inner.is_empty() { return None; }
    let edition = inner.split('.').next().unwrap_or("").to_string();
    Some((kind, inner.to_string(), edition))
}

pub fn valid_cache_name_for_delete(name: &str) -> bool {
    if let Some(rest) = name.strip_prefix("full_[").or_else(|| name.strip_prefix("preview_[")) {
        if let Some(inner) = rest.strip_suffix("].jpg") {
            return !inner.is_empty() && !inner.contains(']');
        }
    }
    false
}

pub fn cache_paths(data_dir: &Path, card: &Card) -> (String, String) {
    let id = card_identifier(card);
    let dir = data_dir.join("images");
    (
        dir.join(format!("full_[{}].jpg", id)).display().to_string(),
        dir.join(format!("preview_[{}].jpg", id)).display().to_string(),
    )
}

pub fn scryfall_image_url(card: &Card, preview: bool, force_english: bool) -> String {
    let mut language = if force_english { "en".to_string() } else { card.language.clone() };
    language = scryfall_language(&language).to_string();
    let size = if preview { "small" } else { "border_crop" };
    format!(
        "https://api.scryfall.com/cards/{}/{}/{}?format=image&version={}",
        card.edition, card.number, language, size
    )
}

// ---------------------------------------------------------------------------
// Filter grammar
// ---------------------------------------------------------------------------

pub const FILTER_TAGS: [&str; 7] = ["cmc", "rarity", "type", "edition", "color", "sort", "order"];

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct FilterState {
    pub tags: BTreeMap<String, Vec<String>>,
    pub order_keys: Vec<String>,
    pub query: String,
}

impl FilterState {
    pub fn from_text(text: &str) -> FilterState {
        let mut state = FilterState::default();
        let mut value = text.to_string();
        for tag in FILTER_TAGS {
            let needle = format!("{tag}=");
            let lower = value.to_ascii_lowercase();
            let mut found: Option<(usize, usize, String)> = None;
            let bytes = lower.as_bytes();
            let mut search = 0;
            while let Some(rel) = lower[search..].find(&needle) {
                let pos = search + rel;
                let boundary = pos == 0 || !bytes[pos - 1].is_ascii_alphanumeric() && bytes[pos - 1] != b'_';
                if boundary {
                    let start_val = pos + needle.len();
                    let mut end = start_val;
                    while end < value.len() && !value.as_bytes()[end].is_ascii_whitespace() { end += 1; }
                    if end > start_val {
                        found = Some((pos, end, value[start_val..end].to_string()));
                        break;
                    }
                }
                search = pos + 1;
            }
            if let Some((start, end, matched)) = found {
                let entries: Vec<String> = matched.split(',').map(|s| s.to_string()).collect();
                state.tags.insert(tag.to_string(), entries);
                state.order_keys.push(tag.to_string());
                value.replace_range(start..end, "");
            }
        }
        let text_rest = value.trim().to_string();
        state.query = text_rest.to_lowercase();
        if !text_rest.is_empty() {
            state.tags.insert("text".to_string(), vec![text_rest]);
            state.order_keys.push("text".to_string());
        }
        state
    }

    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for tag in &self.order_keys {
            if tag == "text" { continue; }
            if let Some(entries) = self.tags.get(tag) {
                if !entries.is_empty() {
                    out.push_str(&format!("{}={} ", tag, entries.join(",")));
                }
            }
        }
        if let Some(entries) = self.tags.get("text") {
            if let Some(text) = entries.first() {
                out.push_str(text);
            }
        }
        out.trim().to_string()
    }

    fn metadata_cmc(card: &Card) -> Option<f64> {
        card.metadata.get("cmc").and_then(Value::as_f64)
    }

    fn metadata_rarity(card: &Card) -> Option<&str> {
        card.metadata.get("rarity").and_then(Value::as_str)
    }

    fn metadata_types(card: &Card) -> Vec<String> {
        card.metadata.get("types").and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(|s| s.to_string()).collect())
            .unwrap_or_default()
    }

    fn metadata_colors(card: &Card) -> Vec<String> {
        card.metadata.get("color").and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(|s| s.to_string()).collect())
            .unwrap_or_default()
    }

    fn metadata_name(card: &Card) -> Option<&str> {
        card.metadata.get("name").and_then(Value::as_str)
    }

    pub fn check(&self, card: &Card) -> bool {
        for (attribute, values) in &self.tags {
            if attribute == "text" { continue; }
            let ok = match attribute.as_str() {
                "cmc" => {
                    let Some(cmc) = Self::metadata_cmc(card) else { return false; };
                    values.iter().any(|entry| {
                        if let Some(rest) = entry.strip_prefix('+') {
                            rest.parse::<f64>().map(|n| cmc >= n).unwrap_or(false)
                        } else if entry.contains('+') {
                            entry.replace('+', "").parse::<f64>().map(|n| cmc >= n).unwrap_or(false)
                        } else if entry.contains('-') {
                            entry.replace('-', "").parse::<f64>().map(|n| cmc <= n).unwrap_or(false)
                        } else {
                            entry.parse::<f64>().map(|n| cmc == n).unwrap_or(false)
                        }
                    })
                }
                "rarity" => {
                    let rarity = Self::metadata_rarity(card);
                    values.iter().any(|e| Some(e.as_str()) == rarity)
                }
                "type" => {
                    let types = Self::metadata_types(card);
                    values.iter().any(|e| types.iter().any(|t| t.eq_ignore_ascii_case(e)))
                }
                "edition" => values.iter().any(|e| card.edition == e.to_lowercase()),
                "color" => {
                    let colors = Self::metadata_colors(card);
                    let mut multicolor_enforced = false;
                    let mut atleast_one = false;
                    let mut mismatch = false;
                    for entry in values {
                        if entry == "m" {
                            if colors.len() > 1 {
                                multicolor_enforced = true;
                                atleast_one = true;
                            } else {
                                return false;
                            }
                        } else if entry == "c" {
                            if colors.is_empty() { atleast_one = true; }
                        } else if colors.iter().any(|c| c == &entry.to_uppercase()) {
                            atleast_one = true;
                        } else {
                            mismatch = true;
                        }
                    }
                    if multicolor_enforced && mismatch { return false; }
                    atleast_one
                }
                "sort" | "order" => true,
                _ => true,
            };
            if !ok { return false; }
        }
        if self.query.is_empty() { return true; }
        self.haystack(card).contains(&self.query)
    }

    pub fn haystack(&self, card: &Card) -> String {
        let mut parts: Vec<String> = vec![card.name.clone()];
        if let Some(locales) = card.metadata.get("locales").and_then(Value::as_object) {
            for (_, locale) in locales {
                for field in ["name", "text", "type"] {
                    if let Some(v) = locale.get(field).and_then(Value::as_str) {
                        parts.push(v.to_string());
                    }
                }
            }
        }
        parts.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n").to_lowercase()
    }

    fn top_attr<'a>(card: &'a Card, attr: &str) -> Option<Value> {
        match attr {
            "name" => Some(Value::String(card.name.clone())),
            "edition" => Some(Value::String(card.edition.clone())),
            "number" => Some(Value::String(card.number.clone())),
            "language" => Some(Value::String(card.language.clone())),
            "foil" => Some(Value::Bool(card.foil)),
            "folder" => Some(Value::String(card.folder.clone())),
            "file" => Some(Value::String(card.file.clone())),
            "mtime" => Some(json!(card.mtime)),
            "fsurl" => Some(Value::String(card.fsurl.clone())),
            _ => card.metadata.get(attr).cloned(),
        }
    }

    fn cmp_values(a: &Value, b: &Value) -> Option<Ordering> {
        match (a, b) {
            (Value::Number(x), Value::Number(y)) => x.as_f64().partial_cmp(&y.as_f64()),
            (Value::String(x), Value::String(y)) => Some(x.cmp(y)),
            (Value::Bool(x), Value::Bool(y)) => Some(x.cmp(y)),
            _ => None,
        }
    }

    pub fn sort_cards(&self, cards: &mut [Card]) {
        let attributes = self.tags.get("sort").cloned().unwrap_or_default();
        let attribute = attributes.first().cloned().unwrap_or_else(|| "name".to_string());
        let asc = self.tags.get("order").map(|o| o.iter().any(|x| x == "asc")).unwrap_or(false);
        let order: i32 = if asc { -1 } else { 1 };
        cards.sort_by(|a, b| {
            if attribute == "rarity" {
                let idx = |r: Option<&str>| -> i32 {
                    let arr = ["common", "uncommon", "rare", "special", "mythic"];
                    r.and_then(|x| arr.iter().position(|v| *v == x)).map(|p| p as i32 + 1).unwrap_or(0)
                };
                let av = idx(Self::metadata_rarity(a));
                let bv = idx(Self::metadata_rarity(b));
                if av != bv {
                    return if av < bv { if order < 0 { Ordering::Less } else { Ordering::Greater } } else if order < 0 { Ordering::Greater } else { Ordering::Less };
                }
            } else {
                let av = Self::top_attr(a, &attribute).unwrap_or(json!(0));
                let bv = Self::top_attr(b, &attribute).unwrap_or(json!(0));
                if av != bv {
                    let ord = Self::cmp_values(&av, &bv).unwrap_or(Ordering::Equal);
                    if ord != Ordering::Equal {
                        return if order < 0 { ord } else { ord.reverse() };
                    }
                }
            }
            let an = Self::metadata_name(a).unwrap_or("");
            let bn = Self::metadata_name(b).unwrap_or("");
            if !an.is_empty() && !bn.is_empty() && an != bn {
                return if order < 0 { an.cmp(bn) } else { bn.cmp(an) };
            }
            Ordering::Equal
        });
    }

    pub fn view(&self, cards: &[Card]) -> Vec<Card> {
        if self.to_text().is_empty() {
            return cards.to_vec();
        }
        let mut result: Vec<Card> = cards.iter().filter(|c| self.check(c)).cloned().collect();
        self.sort_cards(&mut result);
        result
    }
}

// ---------------------------------------------------------------------------
// Statistics
// ---------------------------------------------------------------------------

pub fn stats_icon(cards: &[Card]) -> String {
    let icons = ["BG", "BR", "GU", "GW", "RG", "RW", "UB", "UR", "WB", "WU"];
    let mut colors: Vec<(String, usize)> = Vec::new();
    for card in cards {
        if let Some(arr) = card.metadata.get("color").and_then(Value::as_array) {
            for color in arr.iter().filter_map(Value::as_str) {
                if let Some(entry) = colors.iter_mut().find(|(c, _)| c == color) {
                    entry.1 += 1;
                } else {
                    colors.push((color.to_string(), 1));
                }
            }
        }
    }
    let total = cards.len();
    let identity: Vec<String> = colors.into_iter()
        .filter(|(_, count)| total > 0 && (*count as f64) / (total as f64) >= 0.10)
        .map(|(c, _)| c)
        .collect();
    let identity_str = identity.join(",").to_uppercase();
    if identity.len() == 1 {
        identity_str
    } else if identity.len() == 2 {
        for icon in icons {
            let mut chars = icon.chars();
            let (a, b) = (chars.next().unwrap(), chars.next().unwrap());
            if identity_str.contains(a) && identity_str.contains(b) {
                return icon.to_string();
            }
        }
        identity_str
    } else if identity.len() > 2 {
        "M".to_string()
    } else {
        "C".to_string()
    }
}

pub fn stats_read(cards: &[Card], folder: &str) -> Value {
    let mut types: BTreeMap<String, usize> = BTreeMap::new();
    let mut price_num = 0usize;
    let mut price_sum = 0.0f64;
    let mut price_min = 0.0f64;
    let mut price_max = 0.0f64;
    let mut mana_num = 0usize;
    let mut mana_sum = 0.0f64;
    let mut mana_min = 0.0f64;
    let mut mana_max = 0.0f64;
    let mut mana_values: BTreeMap<String, usize> = BTreeMap::new();
    let mut count = 0usize;
    for card in cards {
        if let Some(arr) = card.metadata.get("types").and_then(Value::as_array) {
            for t in arr.iter().filter_map(Value::as_str) {
                *types.entry(t.to_string()).or_insert(0) += 1;
            }
        }
        if let Some(p) = card.metadata.get("price").and_then(Value::as_f64) {
            if p != 0.0 {
                price_num += 1;
                price_sum += p;
                price_min = if price_min == 0.0 { p } else { price_min.min(p) };
                price_max = price_max.max(p);
            }
        }
        if let Some(cmc) = card.metadata.get("cmc").and_then(Value::as_f64) {
            if cmc > 0.0 {
                mana_num += 1;
                mana_sum += cmc;
                mana_min = if mana_min == 0.0 { cmc } else { mana_min.min(cmc) };
                mana_max = mana_max.max(cmc);
                *mana_values.entry(format_cmc(cmc)).or_insert(0) += 1;
            }
        }
        count += 1;
    }
    json!({
        "icon": stats_icon(cards),
        "title": if folder == "." { "Collection".to_string() } else { folder.to_string() },
        "types": types,
        "price": {
            "num": price_num,
            "sum": price_sum,
            "min": price_min,
            "max": price_max,
            "avg": if price_num > 0 { price_sum / price_num as f64 } else { 0.0 }
        },
        "mana": {
            "num": mana_num,
            "sum": mana_sum,
            "min": mana_min,
            "max": mana_max,
            "avg": if mana_num > 0 { mana_sum / mana_num as f64 } else { 0.0 },
            "values": mana_values
        },
        "folders": 0,
        "cards": count
    })
}

fn format_cmc(cmc: f64) -> String {
    if (cmc.fract()).abs() < 1e-9 { format!("{}", cmc as i64) } else { format!("{cmc}") }
}

// ---------------------------------------------------------------------------
// Metadata: locale resolution, prices, search, sets
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct LocalePointer {
    #[serde(default)]
    pub name: Option<i64>,
    #[serde(default)]
    pub text: Option<i64>,
    #[serde(default, rename = "type")]
    pub type_line: Option<i64>,
    #[serde(default)]
    pub flavor: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct LocaleText {
    #[serde(default)]
    pub name: Vec<String>,
    #[serde(default)]
    pub text: Vec<String>,
    #[serde(default, rename = "type")]
    pub type_line: Vec<String>,
    #[serde(default)]
    pub flavor: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
pub struct CardMeta {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub color: Vec<String>,
    #[serde(default)]
    pub types: Vec<String>,
    #[serde(default)]
    pub identity: Vec<String>,
    #[serde(default)]
    pub cmc: f64,
    #[serde(default)]
    pub mana: String,
    #[serde(default)]
    pub rarity: String,
    #[serde(default)]
    pub prices: Vec<f64>,
    #[serde(default)]
    pub text: String,
    #[serde(default, rename = "type")]
    pub type_line: String,
    #[serde(default)]
    pub flavor: String,
    #[serde(default)]
    pub power: Option<String>,
    #[serde(default)]
    pub toughness: Option<String>,
    #[serde(default)]
    pub locales: BTreeMap<String, LocalePointer>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct MetadataDoc {
    #[serde(default)]
    pub schema: String,
    #[serde(default)]
    pub attribution: String,
    #[serde(default)]
    pub sets: BTreeMap<String, String>,
    #[serde(default)]
    pub locales: BTreeMap<String, BTreeMap<String, LocaleText>>,
    #[serde(default)]
    pub data: BTreeMap<String, BTreeMap<String, CardMeta>>,
}

pub fn parse_metadata_doc(raw: &str) -> Result<MetadataDoc> {
    let value: Value = serde_json::from_str(raw).map_err(|e| anyhow!("invalid metadata JSON: {e}"))?;
    parse_metadata_value(&value)
}

pub fn parse_metadata_value(value: &Value) -> Result<MetadataDoc> {
    let obj = value.as_object().ok_or_else(|| anyhow!("metadata JSON must be an object"))?;
    let is_wrapper = obj.contains_key("data")
        || obj.contains_key("schema")
        || obj.contains_key("locales")
        || obj.contains_key("sets")
        || obj.contains_key("attribution");
    let (data_val, locales_val, sets_val, schema, attribution) = if is_wrapper {
        let data = obj.get("data").ok_or_else(|| anyhow!("metadata import requires a non-empty `data` object"))?;
        (
            data,
            obj.get("locales").cloned().unwrap_or_else(|| json!({})),
            obj.get("sets").cloned().unwrap_or_else(|| json!({})),
            obj.get("schema").and_then(Value::as_str).unwrap_or("").to_string(),
            obj.get("attribution").and_then(Value::as_str).unwrap_or("").to_string(),
        )
    } else {
        (value, json!({}), json!({}), String::new(), String::new())
    };
    let data_obj = data_val.as_object().ok_or_else(|| anyhow!("metadata `data` must be an object keyed by set code"))?;
    if data_obj.is_empty() {
        bail!("metadata import requires a non-empty `data` object");
    }
    let mut data: BTreeMap<String, BTreeMap<String, CardMeta>> = BTreeMap::new();
    for (edition, numbers_val) in data_obj {
        if edition.trim().is_empty() {
            bail!("metadata edition code must not be empty");
        }
        let numbers_obj = numbers_val.as_object().ok_or_else(|| anyhow!("metadata set `{edition}` must be an object keyed by collector number"))?;
        if numbers_obj.is_empty() {
            bail!("metadata set `{edition}` has no printings");
        }
        let mut printings = BTreeMap::new();
        for (number, card_val) in numbers_obj {
            if number.trim().is_empty() {
                bail!("metadata collector number in `{edition}` must not be empty");
            }
            let card_obj = card_val.as_object().ok_or_else(|| anyhow!("metadata card {edition} {number} must be an object"))?;
            let name = card_obj.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string();
            if name.is_empty() {
                bail!("metadata card {edition} {number} is missing a non-empty `name`");
            }
            let meta: CardMeta = serde_json::from_value(card_val.clone())
                .with_context(|| format!("invalid metadata card {edition} {number}"))?;
            printings.insert(number.clone(), meta);
        }
        data.insert(edition.clone(), printings);
    }
    let locales: BTreeMap<String, BTreeMap<String, LocaleText>> = if locales_val.is_null() {
        BTreeMap::new()
    } else {
        serde_json::from_value(locales_val.clone()).context("invalid metadata `locales` object")?
    };
    let sets: BTreeMap<String, String> = if sets_val.is_null() {
        BTreeMap::new()
    } else {
        serde_json::from_value(sets_val.clone()).context("invalid metadata `sets` object")?
    };
    Ok(MetadataDoc { schema, attribution, sets, locales, data })
}

impl MetadataDoc {
    pub fn total_cards(&self) -> usize {
        self.data.values().map(|m| m.len()).sum()
    }

    pub fn query(&self, card: &mut Card, currency: &str) -> Value {
        card.edition = card.edition.to_lowercase();
        card.number = card.number.to_lowercase();
        card.language = language_code(&card.language);
        let edition = if card.edition.is_empty() { "Unknown".to_string() } else { card.edition.to_uppercase() };
        let number = if card.number.is_empty() { "Unknown".to_string() } else { card.number.to_uppercase() };
        let Some(meta) = self.data.get(&edition).and_then(|m| m.get(&number)) else {
            return json!({});
        };
        let mut resolved = Map::new();
        let locale_doc = self.locales.get(&meta.name);
        for (lang_long, ptrs) in &meta.locales {
            let short = language_code(lang_long);
            let Some(source) = locale_doc.and_then(|d| d.get(lang_long)) else { continue; };
            let mut entry = Map::new();
            for (field, pointer, arr) in [
                ("name", ptrs.name, &source.name),
                ("text", ptrs.text, &source.text),
                ("type", ptrs.type_line, &source.type_line),
                ("flavor", ptrs.flavor, &source.flavor),
            ] {
                if let Some(idx) = pointer {
                    if idx >= 0 {
                        if let Some(val) = arr.get(idx as usize) {
                            if !val.is_empty() {
                                entry.insert(field.to_string(), Value::String(val.clone()));
                            }
                        }
                    }
                }
            }
            if !entry.is_empty() {
                resolved.insert(short, Value::Object(entry));
            }
        }
        if let Some(loc) = resolved.get(&card.language).and_then(|v| v.get("name")).and_then(Value::as_str) {
            card.name = loc.to_string();
        } else if !meta.name.is_empty() {
            card.name = meta.name.clone();
        }
        let mut obj = Map::new();
        obj.insert("name".into(), json!(meta.name));
        obj.insert("artist".into(), json!(meta.artist));
        obj.insert("color".into(), json!(meta.color));
        obj.insert("types".into(), json!(meta.types));
        obj.insert("identity".into(), json!(meta.identity));
        obj.insert("cmc".into(), json!(meta.cmc));
        obj.insert("mana".into(), json!(meta.mana));
        obj.insert("rarity".into(), json!(meta.rarity));
        obj.insert("prices".into(), json!(meta.prices));
        obj.insert("text".into(), json!(meta.text));
        obj.insert("type".into(), json!(meta.type_line));
        obj.insert("flavor".into(), json!(meta.flavor));
        if let Some(p) = &meta.power { obj.insert("power".into(), json!(p)); }
        if let Some(t) = &meta.toughness { obj.insert("toughness".into(), json!(t)); }
        obj.insert("locales".into(), Value::Object(resolved));
        obj.insert("price".into(), json!(card_price(&meta.prices, card.foil, currency)));
        Value::Object(obj)
    }

    pub fn sets_list(&self) -> Vec<Value> {
        let mut editions: Vec<&String> = self.data.keys().collect();
        editions.sort();
        editions.into_iter().map(|edition| {
            let name = self.sets.get(edition).cloned().unwrap_or_else(|| edition.clone());
            json!({
                "edition": edition,
                "name": name,
                "count": self.data.get(edition).map(|m| m.len()).unwrap_or(0)
            })
        }).collect()
    }

    pub fn set_cards(&self, edition: &str) -> Vec<Value> {
        let key = edition.to_uppercase();
        let Some(entries) = self.data.get(&key) else { return Vec::new(); };
        let mut numbers: Vec<&String> = entries.keys().collect();
        numbers.sort_by(|a, b| natural_cmp(a, b));
        numbers.into_iter().filter_map(|number| {
            let meta = entries.get(number)?;
            Some(json!({
                "edition": key,
                "number": number,
                "name": meta.name,
                "rarity": meta.rarity,
                "cmc": meta.cmc,
                "color": meta.color,
                "types": meta.types,
                "prices": meta.prices
            }))
        }).collect()
    }

    pub fn edition_numbers(&self, edition: &str) -> Vec<String> {
        let key = edition.to_uppercase();
        let Some(entries) = self.data.get(&key) else { return Vec::new(); };
        let mut numbers: Vec<String> = entries.keys().cloned().collect();
        numbers.sort_by(|a, b| natural_cmp(a, b));
        numbers
    }

    fn haystack_for(&self, meta: &CardMeta) -> String {
        let mut parts = vec![meta.name.clone()];
        if let Some(locale_doc) = self.locales.get(&meta.name) {
            for (lang_long, ptrs) in &meta.locales {
                let Some(source) = locale_doc.get(lang_long) else { continue; };
                for (pointer, arr) in [
                    (ptrs.name, &source.name),
                    (ptrs.text, &source.text),
                    (ptrs.type_line, &source.type_line),
                ] {
                    if let Some(idx) = pointer {
                        if idx >= 0 {
                            if let Some(v) = arr.get(idx as usize) {
                                if !v.is_empty() { parts.push(v.clone()); }
                            }
                        }
                    }
                }
            }
        }
        parts.join("\n").to_lowercase()
    }

    pub fn search(&self, query: &str, limit: usize) -> Vec<Value> {
        let needle = query.to_lowercase();
        if needle.is_empty() { return Vec::new(); }
        let matching_sets: Vec<String> = self.sets.iter()
            .filter(|(_, name)| name.to_lowercase().contains(&needle))
            .map(|(edition, _)| edition.clone())
            .collect();
        let mut results = Vec::new();
        for (edition, entries) in &self.data {
            for (number, meta) in entries {
                if results.len() >= limit { return results; }
                let set_match = matching_sets.iter().any(|e| e == edition);
                if !set_match && !self.haystack_for(meta).contains(&needle) { continue; }
                results.push(json!({
                    "edition": edition,
                    "number": number,
                    "name": meta.name,
                    "rarity": meta.rarity,
                    "cmc": meta.cmc,
                    "color": meta.color,
                    "types": meta.types,
                    "prices": meta.prices
                }));
            }
        }
        results
    }
}

// ---------------------------------------------------------------------------
// Base64 helper (no external dependency)
// ---------------------------------------------------------------------------

pub fn b64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 { out.push(TABLE[((n >> 6) & 63) as usize] as char); } else { out.push('='); }
        if chunk.len() > 2 { out.push(TABLE[(n & 63) as usize] as char); } else { out.push('='); }
    }
    out
}

pub fn b64_decode(input: &str) -> std::result::Result<Vec<u8>, String> {
    let cleaned: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if cleaned.len() % 4 != 0 { return Err("base64 length must be a multiple of 4".into()); }
    let val = |c: u8| -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };
    let mut out = Vec::new();
    for chunk in cleaned.chunks(4) {
        let pad = chunk.iter().filter(|&&c| c == b'=').count();
        if pad > 2 { return Err("invalid base64 padding".into()); }
        let mut n = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            let v = if c == b'=' {
                if i < 4 - pad { return Err("invalid base64 padding".into()); }
                0
            } else {
                val(c).ok_or_else(|| "invalid base64 character".to_string())?
            };
            n = (n << 6) | v as u32;
        }
        out.push(((n >> 16) & 0xff) as u8);
        if pad < 2 { out.push(((n >> 8) & 0xff) as u8); }
        if pad < 1 { out.push((n & 0xff) as u8); }
    }
    Ok(out)
}

/// SHA-256 helper re-exported for deterministic fixture/report metadata.
pub fn sha256_hex(bytes: &[u8]) -> String {
    port_core::sha256_hex(bytes)
}
