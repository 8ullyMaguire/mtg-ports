//! P38 — clean-room single-binary parity port of deckbox/wordpress_mtg_tooltips
//! (shortcode parser/renderer, card tooltip data/JS bundle server, settings API,
//! standalone snippet server). No WordPress/PHP runtime, no network, no scraping.
//!
//! Card data comes only from the committed clean-room fixture copies and user
//! imports; every seed/import is SHA-256 hashed into `<data-dir>/provenance.jsonl`.

use anyhow::{anyhow, bail, Context, Result};
use port_core::{open_db, record_provenance, sha256_hex, VERSION};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const PORT_ID: &str = "p38-wordpress-mtg-tooltips";
pub const DEFAULT_STYLE: i64 = 0;
pub const DEFAULT_DECK_WIDTH: i64 = 510;
pub const DEFAULT_FONT_SIZE: i64 = 100;
pub const DEFAULT_LINE_HEIGHT: i64 = 140;
pub const DEFAULT_LIMIT: i64 = 100;
pub const MAX_LIMIT: i64 = 1000;

const FIXTURE_CARDS_P27: &[u8] = include_bytes!("../fixtures/cards_p27.json");
const FIXTURE_CARDS_P01: &[u8] = include_bytes!("../fixtures/cards_p01.jsonl");
const FIXTURE_SETS: &[u8] = include_bytes!("../fixtures/sets.json");
const FIXTURE_EXAMPLES: &[u8] = include_bytes!("../fixtures/examples.json");
pub const FIXTURE_EXPECTED_RENDER: &str = include_str!("../fixtures/expected_render.html");
const MIGRATION_INIT: &str = include_str!("../migrations/0001_init.sql");

const CARD_COLS: &str = "id, name, set_code, collector_number, type_line, oracle_text, mana_cost, cmc, image_uri, image_small, image_normal, image_large, origin";

pub fn fixture_hashes() -> Vec<(String, String, usize)> {
    [
        ("fixtures/cards_p27.json", FIXTURE_CARDS_P27),
        ("fixtures/cards_p01.jsonl", FIXTURE_CARDS_P01),
        ("fixtures/sets.json", FIXTURE_SETS),
        ("fixtures/examples.json", FIXTURE_EXAMPLES),
        (
            "fixtures/expected_render.html",
            FIXTURE_EXPECTED_RENDER.as_bytes(),
        ),
    ]
    .iter()
    .map(|(name, bytes)| (name.to_string(), sha256_hex(bytes), bytes.len()))
    .collect()
}

pub fn examples() -> Result<Value> {
    let doc: Value =
        serde_json::from_slice(FIXTURE_EXAMPLES).context("parse embedded fixtures/examples.json")?;
    Ok(doc.get("examples").cloned().unwrap_or_else(|| json!([])))
}

// ---------------------------------------------------------------------------
// Settings (WordPress option `deckbox_tooltip_options` behavior)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub style: i64,
    pub deck_width: i64,
    pub font_size: i64,
    pub line_height: i64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            style: DEFAULT_STYLE,
            deck_width: DEFAULT_DECK_WIDTH,
            font_size: DEFAULT_FONT_SIZE,
            line_height: DEFAULT_LINE_HEIGHT,
        }
    }
}

impl Settings {
    /// Mirrors upstream loadSettings(): empty/zero style -> 0 and zero sizing ->
    /// defaults; style options are 1 = tooltip, 2 = embedded, anything else falls
    /// back to the first style ("tooltip") in get_clean_style().
    pub fn normalize(mut self) -> Self {
        if self.style != 1 && self.style != 2 {
            self.style = DEFAULT_STYLE;
        }
        if self.deck_width <= 0 {
            self.deck_width = DEFAULT_DECK_WIDTH;
        }
        if self.font_size <= 0 {
            self.font_size = DEFAULT_FONT_SIZE;
        }
        if self.line_height <= 0 {
            self.line_height = DEFAULT_LINE_HEIGHT;
        }
        self
    }

    pub fn effective_style(&self) -> &'static str {
        if self.style == 2 {
            "embedded"
        } else {
            "tooltip"
        }
    }

    /// Mirrors upstream get_clean_style($style): explicit tooltip/embedded wins,
    /// otherwise the saved default style (falling back to tooltip).
    pub fn clean_style(&self, requested: Option<&str>) -> &'static str {
        match requested {
            Some("tooltip") => "tooltip",
            Some("embedded") => "embedded",
            _ => self.effective_style(),
        }
    }

    pub fn with_default_style(&self, style: &str) -> Settings {
        let mut out = self.clone();
        out.style = match style {
            "embedded" | "2" => 2,
            "tooltip" | "1" => 1,
            _ => DEFAULT_STYLE,
        };
        out.normalize()
    }

    pub fn option_json(&self) -> Value {
        json!({
            "tooltip": [{
                "style": self.style,
                "deck_width": self.deck_width,
                "font_size": self.font_size,
                "line_height": self.line_height
            }]
        })
    }

    pub fn json(&self) -> Value {
        json!({
            "option_name": "deckbox_tooltip_options",
            "raw": self.option_json(),
            "effective": {
                "style": self.effective_style(),
                "style_index": self.style,
                "deck_width": self.deck_width,
                "font_size": self.font_size,
                "line_height": self.line_height
            },
            "defaults": {
                "style": DEFAULT_STYLE,
                "deck_width": DEFAULT_DECK_WIDTH,
                "font_size": DEFAULT_FONT_SIZE,
                "line_height": DEFAULT_LINE_HEIGHT
            },
            "styles": ["tooltip", "embedded"]
        })
    }
}

fn parse_absint_str(raw: &str) -> i64 {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return 0;
    }
    match trimmed.parse::<i64>() {
        Ok(v) => v.abs(),
        Err(_) => 0,
    }
}

pub fn parse_style_setting(raw: &str) -> i64 {
    let t = raw.trim();
    match t.to_lowercase().as_str() {
        "tooltip" | "1" => 1,
        "embedded" | "2" => 2,
        "default" | "0" | "" => 0,
        _ => {
            let n = parse_absint_str(t);
            if n == 1 || n == 2 {
                n
            } else {
                0
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Cards / tooltip data
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct Card {
    pub id: i64,
    pub name: String,
    pub set_code: Option<String>,
    pub collector_number: Option<String>,
    pub type_line: String,
    pub oracle_text: String,
    pub mana_cost: String,
    pub cmc: f64,
    pub image_uri: Option<String>,
    pub image_small: Option<String>,
    pub image_normal: Option<String>,
    pub image_large: Option<String>,
    pub origin: String,
}

impl Card {
    pub fn set_upper(&self) -> Option<String> {
        self.set_code
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|s| s.to_uppercase())
    }

    pub fn deckbox_url(&self) -> String {
        deckbox_card_url(
            &self.name,
            self.set_code.as_deref(),
            self.collector_number.as_deref(),
        )
    }

    pub fn summary_json(&self) -> Value {
        let image = card_image_json(self);
        json!({
            "id": self.id,
            "name": self.name,
            "set": self.set_code,
            "set_upper": self.set_upper(),
            "collector_number": self.collector_number,
            "type_line": self.type_line,
            "oracle_text": self.oracle_text,
            "mana_cost": self.mana_cost,
            "cmc": self.cmc,
            "image_uri": self.image_uri,
            "image": image,
            "deckbox_url": self.deckbox_url(),
            "origin": self.origin
        })
    }

    pub fn export_json(&self) -> Value {
        json!({
            "name": self.name,
            "set": self.set_code,
            "set_code": self.set_code,
            "collector_number": self.collector_number,
            "type_line": self.type_line,
            "oracle_text": self.oracle_text,
            "mana_cost": self.mana_cost,
            "cmc": self.cmc,
            "image_uri": self.image_uri,
            "image_small": self.image_small,
            "image_normal": self.image_normal,
            "image_large": self.image_large,
            "origin": self.origin
        })
    }

    pub fn detail_json(&self, set_name: Option<&str>, printing_matched: bool) -> Value {
        json!({
            "found": true,
            "card": self.summary_json(),
            "set_name": set_name,
            "printing_matched": printing_matched,
            "set": self.set_code,
            "set_upper": self.set_upper(),
            "collector_number": self.collector_number,
            "type_line": self.type_line,
            "oracle_text": self.oracle_text,
            "mana_cost": self.mana_cost,
            "cmc": self.cmc,
            "image_uri": self.image_uri,
            "image": card_image_json(self),
            "deckbox_url": self.deckbox_url(),
            "origin": self.origin
        })
    }
}

fn card_image_json(card: &Card) -> Value {
    json!({
        "available": card.image_uri.is_some(),
        "uri": card.image_uri,
        "small": card.image_small,
        "normal": card.image_normal,
        "large": card.image_large,
        "source": if card.image_uri.is_some() { Some("fixture") } else { None }
    })
}

fn row_to_card(row: &rusqlite::Row<'_>) -> rusqlite::Result<Card> {
    Ok(Card {
        id: row.get(0)?,
        name: row.get(1)?,
        set_code: row.get(2)?,
        collector_number: row.get(3)?,
        type_line: row.get(4)?,
        oracle_text: row.get(5)?,
        mana_cost: row.get(6)?,
        cmc: row.get(7)?,
        image_uri: row.get(8)?,
        image_small: row.get(9)?,
        image_normal: row.get(10)?,
        image_large: row.get(11)?,
        origin: row.get(12)?,
    })
}

// ---------------------------------------------------------------------------
// Shortcode parsing / rendering (clean-room behavior reproduction)
// ---------------------------------------------------------------------------

pub const CARD_TAGS: &[&str] = &["mtg_card", "card", "c"];
pub const DECK_TAGS: &[&str] = &["mtg_deck", "deck", "d"];

fn all_tags() -> Vec<&'static str> {
    let mut tags: Vec<&'static str> = Vec::new();
    tags.extend_from_slice(CARD_TAGS);
    tags.extend_from_slice(DECK_TAGS);
    tags.sort_by_key(|t| std::cmp::Reverse(t.len()));
    tags
}

fn is_deck_tag(tag: &str) -> bool {
    DECK_TAGS.contains(&tag)
}

/// PHP esc_html/esc_attr behavior (ENT_QUOTES): &, <, >, ", ' escaped, spaces kept.
pub fn esc_html(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('\'', "&#039;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub fn esc_attr(input: &str) -> String {
    esc_html(input)
}

/// Upstream URL shape: https://deckbox.org/mtg/{name}[?set=SET[&nr=NR]]
pub fn deckbox_card_url(name: &str, set: Option<&str>, nr: Option<&str>) -> String {
    let mut url = format!("https://deckbox.org/mtg/{name}");
    if let Some(set) = set.filter(|s| !s.trim().is_empty()) {
        url.push_str("?set=");
        url.push_str(&set.trim().to_uppercase());
        if let Some(nr) = nr.filter(|n| !n.trim().is_empty()) {
            url.push_str("&nr=");
            url.push_str(nr.trim());
        }
    }
    url
}

/// Split a trailing " (SET)" / " (SET) NR" suffix using the upstream regex
/// semantics: `^(.+?)(?:\s+\(([A-Za-z0-9]+)\)(?:\s+(\d+))?)?$`.
pub fn split_card_printing(raw: &str) -> (String, Option<String>, Option<String>) {
    let s = raw.trim();
    if let Some((prefix, digits)) = split_trailing_digits(s) {
        if let Some((name, set)) = split_trailing_paren_set(prefix) {
            return (name, Some(set), Some(digits));
        }
    }
    if let Some((name, set)) = split_trailing_paren_set(s) {
        return (name, Some(set), None);
    }
    (s.to_string(), None, None)
}

fn split_trailing_digits(s: &str) -> Option<(&str, String)> {
    let trimmed = s.trim_end();
    let bytes = trimmed.as_bytes();
    let mut start = bytes.len();
    while start > 0 && bytes[start - 1].is_ascii_digit() {
        start -= 1;
    }
    if start == bytes.len() || start == 0 {
        return None;
    }
    // The digits must be separated from the preceding text by whitespace.
    if !bytes[start - 1].is_ascii_whitespace() {
        return None;
    }
    let prefix = trimmed[..start].trim_end();
    if prefix.is_empty() {
        return None;
    }
    Some((prefix, trimmed[start..].to_string()))
}

fn split_trailing_paren_set(prefix: &str) -> Option<(String, String)> {
    let trimmed = prefix.trim_end();
    let close = trimmed.len();
    if !trimmed.ends_with(')') {
        return None;
    }
    let open = trimmed[..close - 1].rfind('(')?;
    let set: String = trimmed[open + 1..close - 1].to_string();
    if set.is_empty() || !set.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    if open == 0 || !trimmed.as_bytes()[open - 1].is_ascii_whitespace() {
        return None;
    }
    let name = trimmed[..open].trim_end();
    if name.is_empty() {
        return None;
    }
    Some((name.to_string(), set.to_uppercase()))
}

fn parse_attrs(raw: &str) -> HashMap<String, String> {
    let chars: Vec<char> = raw.chars().collect();
    let mut attrs = HashMap::new();
    let mut i = 0;
    while i < chars.len() {
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        if chars[i] == '/' {
            i += 1;
            continue;
        }
        let mut name = String::new();
        while i < chars.len() && !chars[i].is_whitespace() && chars[i] != '=' {
            name.push(chars[i]);
            i += 1;
        }
        if name.is_empty() {
            i += 1;
            continue;
        }
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i < chars.len() && chars[i] == '=' {
            i += 1;
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            let mut value = String::new();
            if i < chars.len() && (chars[i] == '"' || chars[i] == '\'') {
                let quote = chars[i];
                i += 1;
                while i < chars.len() && chars[i] != quote {
                    if chars[i] == '\\' && i + 1 < chars.len() {
                        i += 1;
                    }
                    value.push(chars[i]);
                    i += 1;
                }
                if i < chars.len() && chars[i] == quote {
                    i += 1;
                }
            } else {
                while i < chars.len() && !chars[i].is_whitespace() {
                    value.push(chars[i]);
                    i += 1;
                }
            }
            attrs.insert(name, value);
        } else {
            attrs.insert(name, String::new());
        }
    }
    attrs
}

/// Locate a shortcode starting at byte offset `pos` (which must be '[').
/// Returns (tag, attrs_raw, open_end, inner_start, inner_end, close_end).
fn parse_shortcode_at(
    content: &str,
    pos: usize,
) -> Option<(&'static str, String, usize, usize, usize, usize)> {
    if !content[pos..].starts_with('[') {
        return None;
    }
    let after = &content[pos + 1..];
    let tags = all_tags();
    for tag in tags {
        if let Some(rest) = after.strip_prefix(tag) {
            let next = rest.chars().next()?;
            if !(next.is_whitespace() || next == ']' || next == '/') {
                continue;
            }
            let tag_start = pos + 1;
            let content_start = tag_start + tag.len();
            // Find the closing ']' of the opening tag, respecting quoted attrs.
            let mut i = content_start;
            let mut quote: Option<char> = None;
            let mut open_close: Option<usize> = None;
            while i < content.len() {
                let ch = content[i..].chars().next()?;
                if let Some(q) = quote {
                    if ch == q {
                        quote = None;
                    } else if ch == '\\' {
                        let n = ch.len_utf8();
                        if i + n < content.len() {
                            i += n;
                        }
                    }
                } else if ch == '"' || ch == '\'' {
                    quote = Some(ch);
                } else if ch == ']' {
                    open_close = Some(i);
                    break;
                }
                i += ch.len_utf8();
            }
            let open_close = open_close?;
            let mut attrs_raw = content[content_start..open_close].to_string();
            let trimmed = attrs_raw.trim_end();
            let self_closing = trimmed.ends_with('/');
            if self_closing {
                attrs_raw = trimmed[..trimmed.len() - 1].trim_end().to_string();
            }
            let open_end = open_close + 1;
            if self_closing {
                return Some((tag, attrs_raw, open_end, open_end, open_end, open_end));
            }
            let close_pattern = format!("[/{tag}]");
            let rel = content[open_end..].find(&close_pattern)?;
            let inner_end = open_end + rel;
            let close_end = inner_end + close_pattern.len();
            return Some((tag, attrs_raw, open_end, open_end, inner_end, close_end));
        }
    }
    None
}

fn strip_tags(input: &str) -> String {
    let mut out = String::new();
    let mut i = 0;
    let bytes = input.as_bytes();
    while i < input.len() {
        if bytes[i] == b'<' {
            if let Some(rel) = input[i..].find('>') {
                i += rel + 1;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Upstream cleanup_shortcode_content: split on each \n or \r, strip tags, trim,
/// drop empty lines.
pub fn cleanup_deck_lines(content: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for ch in content.chars() {
        if ch == '\n' || ch == '\r' {
            lines.push(std::mem::take(&mut current));
        } else {
            current.push(ch);
        }
    }
    lines.push(current);
    lines
        .into_iter()
        .map(|line| strip_tags(&line).trim().to_string())
        .filter(|line| !line.is_empty())
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeckCard {
    pub count: i64,
    pub name: String,
    pub set: Option<String>,
    pub nr: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeckCategory {
    pub name: String,
    pub cards: Vec<DeckCard>,
}

fn parse_deck_card_line(line: &str) -> Option<DeckCard> {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == 0 || i >= bytes.len() || !bytes[i].is_ascii_whitespace() {
        return None;
    }
    let count: i64 = line[..i].parse().unwrap_or(0);
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    let rest = line[i..].trim();
    if rest.is_empty() {
        return None;
    }
    let (name, set, nr) = split_card_printing(rest);
    Some(DeckCard {
        count,
        name,
        set,
        nr,
    })
}

pub fn parse_deck_structure(lines: &[String]) -> Vec<DeckCategory> {
    let mut categories: Vec<DeckCategory> = Vec::new();
    let mut current = DeckCategory {
        name: String::new(),
        cards: Vec::new(),
    };
    for line in lines {
        if let Some(card) = parse_deck_card_line(line) {
            current.cards.push(card);
        } else if !current.cards.is_empty() || !current.name.is_empty() {
            let next = DeckCategory {
                name: line.clone(),
                cards: Vec::new(),
            };
            categories.push(std::mem::replace(&mut current, next));
        } else {
            current = DeckCategory {
                name: line.clone(),
                cards: Vec::new(),
            };
        }
    }
    if !current.cards.is_empty() || !current.name.is_empty() {
        categories.push(current);
    }
    categories
}

fn render_deck_lines(categories: &[DeckCategory], style: &str) -> String {
    let mut html = String::new();
    let mut first_card: Option<String> = None;
    let mut second_column = false;
    for (index, category) in categories.iter().enumerate() {
        let mut total_count: i64 = 0;
        let mut category_body = String::new();
        for card in &category.cards {
            if first_card.is_none() {
                first_card = Some(card.name.clone());
            }
            let url = deckbox_card_url(&card.name, card.set.as_deref(), card.nr.as_deref());
            category_body.push_str(&format!(
                "{}&nbsp;<a class=\"deckbox_link\" target=\"_blank\" href=\"{}\">{}</a><br />",
                card.count,
                esc_attr(&url),
                card.name
            ));
            total_count += card.count;
        }
        if !category.cards.is_empty() {
            if index > 0 || !category.name.is_empty() {
                html.push_str(&format!(
                    "<span style=\"font-weight:bold\">{} ({})</span><br />",
                    category.name, total_count
                ));
            }
            html.push_str(&category_body);
            if index < categories.len() - 1 {
                let next_name = &categories[index + 1].name;
                if next_name.contains("Sideboard") && !second_column {
                    html.push_str("</td><td>");
                    second_column = true;
                } else if next_name.contains("Lands") && !second_column {
                    html.push_str("</td><td>");
                    second_column = true;
                } else {
                    html.push_str("<br />");
                }
            }
        }
    }
    if style == "embedded" {
        let first = first_card.unwrap_or_default();
        html.push_str(&format!(
            "<td class=\"card_box\"><img class=\"on_page\" src=\"https://deckbox.org/mtg/{}/tooltip\" /></td>",
            first
        ));
    }
    html
}

pub fn render_card_shortcode(content: &str, attrs: &HashMap<String, String>) -> String {
    let style = attrs.get("style").map(String::as_str);
    let embedded = style == Some("embedded");
    let (name, set, nr) = split_card_printing(content);
    let mut url = format!("https://deckbox.org/mtg/{name}");
    let mut tooltip_params = String::new();
    if let Some(set) = &set {
        url.push_str("?set=");
        url.push_str(set);
        tooltip_params.push_str("set=");
        tooltip_params.push_str(set);
        if let Some(nr) = &nr {
            url.push_str("&nr=");
            url.push_str(nr);
            tooltip_params.push_str("&nr=");
            tooltip_params.push_str(nr);
        }
    }
    let link_content = if embedded {
        format!(
            "<img src=\"https://deckbox.org/mtg/{}{}/tooltip\" alt=\"{}\" />",
            name,
            esc_attr(&tooltip_params),
            esc_attr(&name)
        )
    } else {
        name.clone()
    };
    format!(
        "<a class=\"deckbox_link\" target=\"_blank\" href=\"{}\">{}</a>",
        esc_attr(&url),
        link_content
    )
}

pub fn render_deck_shortcode(
    content: &str,
    attrs: &HashMap<String, String>,
    settings: &Settings,
) -> String {
    let mut response = String::new();
    if let Some(title) = attrs.get("title").filter(|t| !t.is_empty()) {
        response.push_str(&format!(
            "<h3 class=\"mtg_deck_title\">{}</h3>",
            esc_html(title)
        ));
    }
    let style = settings.clean_style(attrs.get("style").map(String::as_str));
    response.push_str(&format!(
        "<table class=\"mtg_deck mtg_deck_{}\" cellspacing=\"0\" cellpadding=\"0\" style=\"max-width:{}px;font-size:{}%;line-height:{}%\"><tr><td>",
        style, settings.deck_width, settings.font_size, settings.line_height
    ));
    let lines = cleanup_deck_lines(content);
    let categories = parse_deck_structure(&lines);
    response.push_str(&render_deck_lines(&categories, style));
    response.push_str("</td></tr></table>");
    response
}

pub fn render_shortcodes_count(content: &str, settings: &Settings) -> (String, usize) {
    let mut out = String::new();
    let mut count = 0usize;
    let mut i = 0usize;
    while i < content.len() {
        if content.as_bytes()[i] == b'[' {
            if let Some((tag, attrs_raw, inner_start, inner_end, close_end)) = parse_shortcode_at(content, i)
                .map(|(tag, attrs, _open_end, inner_start, inner_end, close_end)| {
                    (tag, attrs, inner_start, inner_end, close_end)
                })
            {
                let attrs = parse_attrs(&attrs_raw);
                let inner = &content[inner_start..inner_end];
                let rendered = if is_deck_tag(tag) {
                    render_deck_shortcode(inner, &attrs, settings)
                } else {
                    render_card_shortcode(inner, &attrs)
                };
                out.push_str(&rendered);
                count += 1;
                i = close_end;
                continue;
            }
        }
        let ch = content[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    (out, count)
}

pub fn render_shortcodes(content: &str, settings: &Settings) -> String {
    render_shortcodes_count(content, settings).0
}

pub fn render_card_raw(raw: &str, style: Option<&str>) -> String {
    let mut attrs = HashMap::new();
    if let Some(style) = style {
        attrs.insert("style".to_string(), style.to_string());
    }
    render_card_shortcode(raw, &attrs)
}

pub fn render_deck_raw(
    content: &str,
    title: Option<&str>,
    style: Option<&str>,
    settings: &Settings,
) -> String {
    let mut attrs = HashMap::new();
    if let Some(title) = title {
        attrs.insert("title".to_string(), title.to_string());
    }
    if let Some(style) = style {
        attrs.insert("style".to_string(), style.to_string());
    }
    render_deck_shortcode(content, &attrs, settings)
}

pub fn parse_shortcodes_json(content: &str) -> Value {
    let mut items: Vec<Value> = Vec::new();
    let mut i = 0usize;
    let mut count = 0usize;
    while i < content.len() {
        if content.as_bytes()[i] == b'[' {
            if let Some((tag, attrs_raw, _open_end, inner_start, inner_end, close_end)) =
                parse_shortcode_at(content, i)
            {
                let attrs = parse_attrs(&attrs_raw);
                let inner = &content[inner_start..inner_end];
                let kind = if is_deck_tag(tag) { "deck" } else { "card" };
                let parsed = if is_deck_tag(tag) {
                    let lines = cleanup_deck_lines(inner);
                    let categories = parse_deck_structure(&lines);
                    let cats: Vec<Value> = categories
                        .iter()
                        .map(|cat| {
                            json!({
                                "name": cat.name,
                                "count": cat.cards.iter().map(|c| c.count).sum::<i64>(),
                                "cards": cat.cards.iter().map(|c| json!({
                                    "count": c.count,
                                    "name": c.name,
                                    "set": c.set,
                                    "nr": c.nr
                                })).collect::<Vec<_>>()
                            })
                        })
                        .collect();
                    json!({
                        "title": attrs.get("title"),
                        "style": attrs.get("style"),
                        "categories": cats
                    })
                } else {
                    let (name, set, nr) = split_card_printing(inner);
                    json!({
                        "name": name,
                        "set": set,
                        "nr": nr,
                        "style": attrs.get("style"),
                        "embedded": attrs.get("style").map(String::as_str) == Some("embedded")
                    })
                };
                let attrs_obj: Map<String, Value> = attrs
                    .iter()
                    .map(|(k, v)| (k.clone(), Value::String(v.clone())))
                    .collect();
                items.push(json!({
                    "tag": tag,
                    "kind": kind,
                    "attrs": Value::Object(attrs_obj),
                    "content": inner,
                    "raw": &content[i..close_end],
                    "parsed": parsed
                }));
                count += 1;
                i = close_end;
                continue;
            }
        }
        let ch = content[i..].chars().next().unwrap();
        i += ch.len_utf8();
    }
    json!({"input": content, "count": count, "shortcodes": items})
}

// ---------------------------------------------------------------------------
// Prepared card / import / storage
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct PreparedCard {
    name: String,
    name_lower: String,
    set_code: Option<String>,
    set_upper: String,
    collector_number: Option<String>,
    number_norm: String,
    type_line: String,
    oracle_text: String,
    mana_cost: String,
    cmc: f64,
    image_uri: Option<String>,
    image_small: Option<String>,
    image_normal: Option<String>,
    image_large: Option<String>,
    raw_json: String,
    card_sha256: String,
}

impl PreparedCard {}

fn string_array(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn derive_type_line(value: &Value) -> String {
    if let Some(s) = value.get("type_line").and_then(|v| v.as_str()) {
        if !s.trim().is_empty() {
            return s.trim().to_string();
        }
    }
    let supers = string_array(value.get("supertypes"));
    let types = string_array(value.get("types"));
    let subs = string_array(value.get("subtypes"));
    let mut left = String::new();
    if !supers.is_empty() {
        left.push_str(&supers.join(" "));
    }
    if !types.is_empty() {
        if !left.is_empty() {
            left.push(' ');
        }
        left.push_str(&types.join(" "));
    }
    if !subs.is_empty() {
        if !left.is_empty() {
            left.push_str(" \u{2014} ");
        }
        left.push_str(&subs.join(" "));
    }
    left
}

fn opt_string(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(s)) => {
            let t = s.trim();
            if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            }
        }
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

fn parse_image_fields(value: &Value) -> (Option<String>, Option<String>, Option<String>, Option<String>) {
    let mut small = None;
    let mut normal = None;
    let mut large = None;
    let mut primary = None;
    if let Some(uris) = value.get("image_uris").and_then(|v| v.as_object()) {
        small = opt_string(uris.get("small"));
        normal = opt_string(uris.get("normal"));
        large = opt_string(uris.get("large"));
        primary = normal.clone().or(large.clone()).or(small.clone());
    }
    if let Some(uri) = opt_string(value.get("image_uri")) {
        if primary.is_none() {
            primary = Some(uri);
        }
    } else if let Some(img) = value.get("image") {
        if let Some(uri) = opt_string(Some(img)) {
            if primary.is_none() {
                primary = Some(uri);
            }
        } else if let Some(obj) = img.as_object() {
            if primary.is_none() {
                primary = opt_string(obj.get("uri"));
            }
        }
    }
    (primary, small, normal, large)
}

fn prepared_from_value(value: &Value, map_key: Option<&str>) -> std::result::Result<PreparedCard, String> {
    let obj = value
        .as_object()
        .ok_or_else(|| "entry is not a JSON object".to_string())?;
    let name = obj
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(map_key)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "missing card name".to_string())?
        .to_string();
    let set_opt = opt_string(obj.get("set").or_else(|| obj.get("set_code")));
    let set_code = set_opt.as_ref().map(|s| s.to_lowercase());
    let set_upper = set_opt
        .as_ref()
        .map(|s| s.to_uppercase())
        .unwrap_or_default();
    let collector_number = opt_string(obj.get("collector_number").or_else(|| obj.get("number")));
    let number_norm = collector_number.clone().unwrap_or_default();
    let type_line = derive_type_line(value);
    let oracle_text = opt_string(
        obj.get("oracle_text")
            .or_else(|| obj.get("text"))
            .or_else(|| obj.get("oracle")),
    )
    .unwrap_or_default();
    let mana_cost = opt_string(
        obj.get("mana_cost")
            .or_else(|| obj.get("manaCost"))
            .or_else(|| obj.get("mana")),
    )
    .unwrap_or_default();
    let cmc = match obj.get("cmc") {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
        Some(Value::String(s)) => s.trim().parse::<f64>().unwrap_or(0.0),
        _ => 0.0,
    };
    let (image_uri, image_small, image_normal, image_large) = parse_image_fields(value);
    if type_line.is_empty()
        && oracle_text.is_empty()
        && mana_cost.is_empty()
        && image_uri.is_none()
        && cmc == 0.0
    {
        return Err(format!("card {name} has no card data fields"));
    }
    let raw_json = value.to_string();
    let card_sha256 = sha256_hex(raw_json.as_bytes());
    Ok(PreparedCard {
        name_lower: name.to_lowercase(),
        name,
        set_code,
        set_upper,
        collector_number,
        number_norm,
        type_line,
        oracle_text,
        mana_cost,
        cmc,
        image_uri,
        image_small,
        image_normal,
        image_large,
        raw_json,
        card_sha256,
    })
}

fn prepared_from_p27(name: &str, value: &Value) -> std::result::Result<PreparedCard, String> {
    prepared_from_value(value, Some(name))
}

fn prepared_from_p01_line(line: &str) -> std::result::Result<PreparedCard, String> {
    let value: Value = serde_json::from_str(line).map_err(|e| format!("bad JSONL line: {e}"))?;
    let mut card = prepared_from_value(&value, None)?;
    card.raw_json = line.to_string();
    card.card_sha256 = sha256_hex(line.as_bytes());
    Ok(card)
}

fn collect_payload_value(
    value: &Value,
    map_key: Option<&str>,
    entry_label: String,
    cards: &mut Vec<PreparedCard>,
    errors: &mut Vec<String>,
) {
    match prepared_from_value(value, map_key) {
        Ok(card) => cards.push(card),
        Err(err) => errors.push(format!("{entry_label}: {err}")),
    }
}

fn parse_import_cards(raw: &str) -> Result<Vec<PreparedCard>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("bad_request: empty payload");
    }
    let mut cards: Vec<PreparedCard> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    if let Ok(doc) = serde_json::from_str::<Value>(trimmed) {
        match doc {
            Value::Array(items) => {
                for (idx, item) in items.iter().enumerate() {
                    collect_payload_value(
                        item,
                        None,
                        format!("entry {}", idx + 1),
                        &mut cards,
                        &mut errors,
                    );
                }
            }
            Value::Object(ref map) => {
                if let Some(Value::Array(items)) = map.get("cards") {
                    for (idx, item) in items.iter().enumerate() {
                        collect_payload_value(
                            item,
                            None,
                            format!("cards[{}]", idx + 1),
                            &mut cards,
                            &mut errors,
                        );
                    }
                } else if map.get("name").is_some() {
                    collect_payload_value(&doc, None, "card".to_string(), &mut cards, &mut errors);
                } else if map.is_empty() {
                    errors.push("empty object payload".to_string());
                } else {
                    for (key, val) in map {
                        collect_payload_value(
                            &val,
                            Some(&key),
                            format!("card {key}"),
                            &mut cards,
                            &mut errors,
                        );
                    }
                }
            }
            _ => errors.push("payload must be a JSON array, object or JSONL".to_string()),
        }
    } else {
        let mut seen_line = false;
        for (idx, line) in trimmed.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            seen_line = true;
            match serde_json::from_str::<Value>(line) {
                Ok(value) => collect_payload_value(
                    &value,
                    None,
                    format!("line {}", idx + 1),
                    &mut cards,
                    &mut errors,
                ),
                Err(err) => errors.push(format!("line {}: bad JSON ({err})", idx + 1)),
            }
        }
        if !seen_line {
            errors.push("empty payload".to_string());
        }
    }
    if !errors.is_empty() {
        bail!("bad_request: {}", errors.join("; "));
    }
    if cards.is_empty() {
        bail!("bad_request: no cards found in payload");
    }
    Ok(cards)
}

fn insert_prepared(conn: &Connection, card: &PreparedCard, origin: &str) -> Result<(i64, bool)> {
    let existing: Option<i64> = conn
        .query_row(
            "SELECT id FROM cards WHERE name_lower = ?1 AND set_upper = ?2 AND number_norm = ?3",
            params![card.name_lower, card.set_upper, card.number_norm],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(id) = existing {
        conn.execute(
            "UPDATE cards SET name = ?2, set_code = ?3, collector_number = ?4, type_line = ?5,
                    oracle_text = ?6, mana_cost = ?7, cmc = ?8, image_uri = ?9, image_small = ?10,
                    image_normal = ?11, image_large = ?12, raw_json = ?13, origin = ?14,
                    card_sha256 = ?15, updated_at = datetime('now')
             WHERE id = ?1",
            params![
                id,
                card.name,
                card.set_code,
                card.collector_number,
                card.type_line,
                card.oracle_text,
                card.mana_cost,
                card.cmc,
                card.image_uri,
                card.image_small,
                card.image_normal,
                card.image_large,
                card.raw_json,
                origin,
                card.card_sha256
            ],
        )?;
        Ok((id, false))
    } else {
        conn.execute(
            "INSERT INTO cards (name, name_lower, set_code, set_upper, collector_number,
                    number_norm, type_line, oracle_text, mana_cost, cmc, image_uri, image_small,
                    image_normal, image_large, raw_json, origin, card_sha256)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
            params![
                card.name,
                card.name_lower,
                card.set_code,
                card.set_upper,
                card.collector_number,
                card.number_norm,
                card.type_line,
                card.oracle_text,
                card.mana_cost,
                card.cmc,
                card.image_uri,
                card.image_small,
                card.image_normal,
                card.image_large,
                card.raw_json,
                origin,
                card.card_sha256
            ],
        )?;
        Ok((conn.last_insert_rowid(), true))
    }
}

// ---------------------------------------------------------------------------
// Application
// ---------------------------------------------------------------------------

pub struct App {
    data_dir: PathBuf,
    conn: Connection,
    pub settings: Settings,
    pub nonce: String,
}

impl App {
    pub fn open(data_dir: &Path) -> Result<App> {
        fs::create_dir_all(data_dir)
            .with_context(|| format!("create data dir {}", data_dir.display()))?;
        let _ = fs::set_permissions(data_dir, fs::Permissions::from_mode(0o700));
        let conn = open_db(data_dir, &[("0001_init", MIGRATION_INIT)])?;
        let mut app = App {
            data_dir: data_dir.to_path_buf(),
            conn,
            settings: Settings::default(),
            nonce: String::new(),
        };
        app.seed_if_needed()?;
        app.settings = app.load_settings()?;
        app.nonce = app.load_or_create_nonce()?;
        Ok(app)
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    fn meta_get(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM meta WHERE key = ?1", [key], |row| {
                row.get(0)
            })
            .optional()?)
    }

    fn meta_set(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO meta(key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    fn load_or_create_nonce(&mut self) -> Result<String> {
        if let Some(v) = self.meta_get("settings_nonce")? {
            if !v.is_empty() {
                return Ok(v);
            }
        }
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seed = format!(
            "{}:{}:{}",
            self.data_dir.display(),
            std::process::id(),
            nanos
        );
        let nonce = sha256_hex(seed.as_bytes())[..32].to_string();
        self.meta_set("settings_nonce", &nonce)?;
        Ok(nonce)
    }

    fn seed_if_needed(&mut self) -> Result<()> {
        let card_count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM cards", [], |row| row.get(0))?;
        if card_count == 0 {
            let p27_doc: Value = serde_json::from_slice(FIXTURE_CARDS_P27)
                .context("parse embedded fixtures/cards_p27.json")?;
            let p27_obj = p27_doc
                .as_object()
                .ok_or_else(|| anyhow!("fixtures/cards_p27.json must be an object map"))?;
            let mut prepared: Vec<PreparedCard> = Vec::new();
            for (name, value) in p27_obj {
                prepared.push(prepared_from_p27(name, value).map_err(|e| anyhow!(e))?);
            }
            let p01_text = std::str::from_utf8(FIXTURE_CARDS_P01)
                .context("fixtures/cards_p01.jsonl must be UTF-8")?;
            for line in p01_text.lines() {
                if line.trim().is_empty() {
                    continue;
                }
                prepared.push(prepared_from_p01_line(line).map_err(|e| anyhow!(e))?);
            }
            let tx = self.conn.transaction()?;
            for card in &prepared {
                insert_prepared(&tx, card, "embedded")?;
            }
            tx.commit()?;
            record_provenance(
                &self.data_dir,
                "seed:fixtures/cards_p27.json",
                &sha256_hex(FIXTURE_CARDS_P27),
                FIXTURE_CARDS_P27.len(),
            )?;
            record_provenance(
                &self.data_dir,
                "seed:fixtures/cards_p01.jsonl",
                &sha256_hex(FIXTURE_CARDS_P01),
                FIXTURE_CARDS_P01.len(),
            )?;
        }
        let set_count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM sets", [], |row| row.get(0))?;
        if set_count == 0 {
            let sets_doc: Value =
                serde_json::from_slice(FIXTURE_SETS).context("parse embedded fixtures/sets.json")?;
            let arr = sets_doc
                .as_array()
                .ok_or_else(|| anyhow!("fixtures/sets.json must be a JSON array"))?;
            let tx = self.conn.transaction()?;
            for set in arr {
                let code = set
                    .get("code")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| anyhow!("sets fixture entry missing code"))?
                    .to_lowercase();
                let name = set
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&code)
                    .to_string();
                let released = set
                    .get("released_at")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let card_count = set.get("card_count").and_then(|v| v.as_i64()).unwrap_or(0);
                tx.execute(
                    "INSERT OR REPLACE INTO sets(code, name, released_at, card_count, raw_json)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![code, name, released, card_count, set.to_string()],
                )?;
            }
            tx.commit()?;
            record_provenance(
                &self.data_dir,
                "seed:fixtures/sets.json",
                &sha256_hex(FIXTURE_SETS),
                FIXTURE_SETS.len(),
            )?;
        }
        Ok(())
    }

    fn load_settings(&self) -> Result<Settings> {
        let row: Option<(i64, i64, i64, i64)> = self
            .conn
            .query_row(
                "SELECT style, deck_width, font_size, line_height FROM settings WHERE id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        match row {
            Some((style, deck_width, font_size, line_height)) => Ok(Settings {
                style,
                deck_width,
                font_size,
                line_height,
            }
            .normalize()),
            None => {
                let defaults = Settings::default();
                self.write_settings(&defaults)?;
                Ok(defaults)
            }
        }
    }

    fn write_settings(&self, settings: &Settings) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings(id, style, deck_width, font_size, line_height)
             VALUES (1, ?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET style = excluded.style,
                deck_width = excluded.deck_width, font_size = excluded.font_size,
                line_height = excluded.line_height, updated_at = datetime('now')",
            params![
                settings.style,
                settings.deck_width,
                settings.font_size,
                settings.line_height
            ],
        )?;
        Ok(())
    }

    pub fn settings_json(&self) -> Value {
        self.settings.json()
    }

    pub fn update_settings(
        &mut self,
        style: Option<&str>,
        deck_width: Option<&str>,
        font_size: Option<&str>,
        line_height: Option<&str>,
    ) -> Result<Value> {
        let old = self.settings.clone();
        let mut new = old.clone();
        if let Some(style) = style {
            new.style = parse_style_setting(style);
        }
        if let Some(value) = deck_width {
            new.deck_width = parse_absint_str(value);
        }
        if let Some(value) = font_size {
            new.font_size = parse_absint_str(value);
        }
        if let Some(value) = line_height {
            new.line_height = parse_absint_str(value);
        }
        let new = new.normalize();
        let changed = new != old;
        self.write_settings(&new)?;
        self.settings = new;
        Ok(json!({
            "changed": changed,
            "saved": changed,
            "message": if changed { Some("settings saved") } else { None },
            "settings": self.settings.json()
        }))
    }

    pub fn reset_settings(&mut self) -> Result<Value> {
        let defaults = Settings::default();
        let changed = defaults != self.settings;
        self.write_settings(&defaults)?;
        self.settings = defaults;
        Ok(json!({
            "changed": changed,
            "saved": changed,
            "message": if changed { Some("settings saved") } else { None },
            "settings": self.settings.json()
        }))
    }

    pub fn verify_nonce(&self, candidate: Option<&str>) -> bool {
        candidate
            .map(|c| !c.is_empty() && c == self.nonce.as_str())
            .unwrap_or(false)
    }

    pub fn import_payload(&mut self, raw: &str, source: &str) -> Result<Value> {
        let cards = parse_import_cards(raw)?;
        let sha = sha256_hex(raw.as_bytes());
        let total_entries = cards.len();
        let mut inserted = 0i64;
        let mut updated = 0i64;
        let tx = self.conn.transaction()?;
        for card in &cards {
            let (_, is_new) = insert_prepared(&tx, card, "import")?;
            if is_new {
                inserted += 1;
            } else {
                updated += 1;
            }
        }
        tx.commit()?;
        record_provenance(&self.data_dir, source, &sha, raw.len())?;
        self.conn.execute(
            "INSERT INTO imports(source, sha256, bytes, inserted, updated, skipped)
             VALUES (?1, ?2, ?3, ?4, ?5, 0)",
            params![source, sha, raw.len() as i64, inserted, updated],
        )?;
        let total_cards: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM cards", [], |row| row.get(0))?;
        Ok(json!({
            "source": source,
            "sha256": sha,
            "bytes": raw.len(),
            "total": total_entries,
            "inserted": inserted,
            "updated": updated,
            "skipped": 0,
            "cards": total_cards
        }))
    }

    pub fn export_json(&self) -> Result<Value> {
        let mut stmt = self
            .conn
            .prepare(&format!("SELECT {CARD_COLS} FROM cards ORDER BY name_lower, set_upper, id"))?;
        let cards: Vec<Value> = stmt
            .query_map([], |row| row_to_card(row))?
            .filter_map(|r| r.ok())
            .map(|c| c.export_json())
            .collect();
        let provenance_path = self.data_dir.join("provenance.jsonl");
        let provenance_lines = fs::read_to_string(&provenance_path)
            .map(|s| s.lines().filter(|l| !l.trim().is_empty()).count())
            .unwrap_or(0);
        Ok(json!({
            "format": "mtg-ports-p38-export",
            "port": PORT_ID,
            "version": VERSION,
            "settings": self.settings.option_json(),
            "cards": cards,
            "provenance_records": provenance_lines,
            "source_policy": source_policy()
        }))
    }

    fn query_card(&self, sql: &str, params_slice: &[&dyn rusqlite::ToSql]) -> Result<Option<Card>> {
        Ok(self
            .conn
            .query_row(sql, params_slice, row_to_card)
            .optional()?)
    }

    pub fn find_card(
        &self,
        name: &str,
        set: Option<&str>,
        nr: Option<&str>,
    ) -> Result<(Option<Card>, bool)> {
        let name_lower = name.trim().to_lowercase();
        if name_lower.is_empty() {
            return Ok((None, false));
        }
        let set_clean = set.map(str::trim).filter(|s| !s.is_empty());
        let nr_clean = nr.map(str::trim).filter(|n| !n.is_empty());
        let sql_exact = format!(
            "SELECT {CARD_COLS} FROM cards WHERE name_lower = ?1 AND set_upper = ?2 AND number_norm = ?3 LIMIT 1"
        );
        let sql_name_set = format!(
            "SELECT {CARD_COLS} FROM cards WHERE name_lower = ?1 AND set_upper = ?2 ORDER BY (image_uri IS NOT NULL) DESC, id LIMIT 1"
        );
        let sql_name = format!(
            "SELECT {CARD_COLS} FROM cards WHERE name_lower = ?1 ORDER BY (image_uri IS NOT NULL) DESC, id LIMIT 1"
        );
        if let Some(set_raw) = set_clean {
            let set_upper = set_raw.to_uppercase();
            if let Some(nr_raw) = nr_clean {
                let nr_key = nr_raw.to_string();
                if let Some(card) = self.query_card(
                    &sql_exact,
                    &[&name_lower as &dyn rusqlite::ToSql, &set_upper, &nr_key],
                )? {
                    return Ok((Some(card), true));
                }
            }
            if let Some(card) = self.query_card(
                &sql_name_set,
                &[&name_lower as &dyn rusqlite::ToSql, &set_upper],
            )? {
                return Ok((Some(card), nr_clean.is_none()));
            }
            if let Some(card) = self.query_card(&sql_name, &[&name_lower as &dyn rusqlite::ToSql])? {
                return Ok((Some(card), false));
            }
            return Ok((None, false));
        }
        if let Some(card) = self.query_card(&sql_name, &[&name_lower as &dyn rusqlite::ToSql])? {
            let matched = nr_clean.is_none()
                || card
                    .collector_number
                    .as_deref()
                    .map(|n| n.eq_ignore_ascii_case(nr_clean.unwrap_or("")))
                    .unwrap_or(false);
            return Ok((Some(card), matched));
        }
        Ok((None, false))
    }

    pub fn set_name(&self, code: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT name FROM sets WHERE code = ?1",
                [code.to_lowercase()],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn card_detail_json(&self, name: &str, set: Option<&str>, nr: Option<&str>) -> Result<Value> {
        let (card, matched) = self.find_card(name, set, nr)?;
        match card {
            Some(card) => {
                let set_name = match card.set_code.as_deref() {
                    Some(code) => self.set_name(code)?,
                    None => None,
                };
                let mut value = card.detail_json(set_name.as_deref(), matched);
                if let Some(obj) = value.as_object_mut() {
                    obj.insert("requested_name".into(), json!(name));
                    obj.insert(
                        "requested_set".into(),
                        json!(set.map(|s| s.trim().to_uppercase())),
                    );
                    obj.insert("requested_nr".into(), json!(nr));
                }
                Ok(value)
            }
            None => bail!("not_found: card '{name}' is not in the local card index"),
        }
    }

    pub fn tooltip_json(
        &self,
        name: Option<&str>,
        set: Option<&str>,
        nr: Option<&str>,
        href: Option<&str>,
    ) -> Result<Value> {
        let mut lookup_name = name.map(str::trim).unwrap_or("").to_string();
        let mut lookup_set = set
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        let mut lookup_nr = nr
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(|n| n.to_string());
        if let Some(href) = href.filter(|h| !h.trim().is_empty()) {
            if lookup_name.is_empty() {
                let (hname, hset, hnr) = parse_deckbox_href(href);
                lookup_name = hname;
                if lookup_set.is_none() {
                    lookup_set = hset;
                }
                if lookup_nr.is_none() {
                    lookup_nr = hnr;
                }
            }
        }
        if lookup_name.is_empty() {
            bail!("bad_query: name or href query parameter is required");
        }
        let (card, matched) = self.find_card(&lookup_name, lookup_set.as_deref(), lookup_nr.as_deref())?;
        match card {
            Some(card) => {
                let set_name = match card.set_code.as_deref() {
                    Some(code) => self.set_name(code)?,
                    None => None,
                };
                Ok(json!({
                    "found": true,
                    "name": card.name,
                    "requested_name": lookup_name,
                    "requested_set": lookup_set.as_ref().map(|s| s.to_uppercase()),
                    "requested_nr": lookup_nr,
                    "printing_matched": matched,
                    "set": card.set_code,
                    "set_upper": card.set_upper(),
                    "set_name": set_name,
                    "collector_number": card.collector_number,
                    "type_line": card.type_line,
                    "oracle_text": card.oracle_text,
                    "mana_cost": card.mana_cost,
                    "cmc": card.cmc,
                    "image": card_image_json(&card),
                    "image_uri": card.image_uri,
                    "deckbox_url": card.deckbox_url(),
                    "lookup_url": deckbox_card_url(&lookup_name, lookup_set.as_deref(), lookup_nr.as_deref()),
                    "origin": card.origin
                }))
            }
            None => Ok(json!({
                "found": false,
                "name": lookup_name,
                "requested_name": lookup_name,
                "requested_set": lookup_set.as_ref().map(|s| s.to_uppercase()),
                "requested_nr": lookup_nr,
                "printing_matched": false,
                "set": null,
                "set_upper": null,
                "set_name": null,
                "collector_number": null,
                "type_line": null,
                "oracle_text": null,
                "mana_cost": null,
                "cmc": null,
                "image": {
                    "available": false,
                    "uri": null,
                    "small": null,
                    "normal": null,
                    "large": null,
                    "source": null
                },
                "image_uri": null,
                "deckbox_url": deckbox_card_url(&lookup_name, lookup_set.as_deref(), lookup_nr.as_deref()),
                "lookup_url": deckbox_card_url(&lookup_name, lookup_set.as_deref(), lookup_nr.as_deref()),
                "origin": null,
                "note": "not in local card fixture/index; no card data invented"
            })),
        }
    }

    pub fn tooltip_html(&self, payload: &Value) -> String {
        if payload["found"].as_bool() != Some(true) {
            let name = payload["name"].as_str().unwrap_or("");
            let deckbox_url = payload["deckbox_url"].as_str().unwrap_or("");
            return format!(
                "<div class=\"deckbox_local_tooltip\" data-found=\"false\"><div class=\"tooltip-name\">{}</div><div class=\"tooltip-note\">Not in local fixture index — no card data invented.</div><div class=\"tooltip-link\"><a href=\"{}\" target=\"_blank\" rel=\"noopener\">Deckbox page</a></div></div>",
                esc_html(name),
                esc_attr(deckbox_url)
            );
        }
        let name = payload["name"].as_str().unwrap_or("");
        let type_line = payload["type_line"].as_str().unwrap_or("");
        let mana_cost = payload["mana_cost"].as_str().unwrap_or("");
        let oracle_text = payload["oracle_text"].as_str().unwrap_or("");
        let image_uri = payload["image_uri"].as_str();
        let deckbox_url = payload["deckbox_url"].as_str().unwrap_or("");
        let mut html = String::from("<div class=\"deckbox_local_tooltip\" data-found=\"true\">");
        // Observed deckbox hover preview leads with the card image.
        if let Some(uri) = image_uri {
            html.push_str(&format!(
                "<img class=\"tooltip-image\" src=\"{}\" alt=\"{}\" />",
                esc_attr(uri),
                esc_attr(name)
            ));
        }
        html.push_str(&format!(
            "<div class=\"tooltip-name\">{}</div>",
            esc_html(name)
        ));
        if !mana_cost.is_empty() || !type_line.is_empty() {
            let type_text = [type_line, mana_cost]
                .iter()
                .filter(|s| !s.is_empty())
                .copied()
                .collect::<Vec<_>>()
                .join(" ");
            html.push_str(&format!(
                "<div class=\"tooltip-type\">{}</div>",
                esc_html(&type_text)
            ));
        }
        if !oracle_text.is_empty() {
            html.push_str(&format!(
                "<div class=\"tooltip-oracle\">{}</div>",
                esc_html(oracle_text).replace('\n', "<br />")
            ));
        }
        if image_uri.is_none() {
            html.push_str("<div class=\"tooltip-noimage\">No image in local fixture.</div>");
        }
        html.push_str(&format!(
            "<div class=\"tooltip-link\"><a href=\"{}\" target=\"_blank\" rel=\"noopener\">Deckbox page</a></div></div>",
            esc_attr(deckbox_url)
        ));
        html
    }

    pub fn search_cards(
        &self,
        q: Option<&str>,
        set: Option<&str>,
        nr: Option<&str>,
        limit: Option<i64>,
        offset: Option<i64>,
    ) -> Result<Value> {
        let limit = limit.unwrap_or(DEFAULT_LIMIT);
        let offset = offset.unwrap_or(0);
        if limit < 1 || limit > MAX_LIMIT {
            bail!("bad_query: limit must be between 1 and {MAX_LIMIT}");
        }
        if offset < 0 {
            bail!("bad_query: offset must be >= 0");
        }
        let mut clauses: Vec<String> = Vec::new();
        let mut values: Vec<rusqlite::types::Value> = Vec::new();
        if let Some(q) = q.map(str::trim).filter(|q| !q.is_empty()) {
            let escaped = q
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
                .to_lowercase();
            let pattern = format!("%{escaped}%");
            clauses.push(
                "(name_lower LIKE ? ESCAPE '\\' OR lower(type_line) LIKE ? ESCAPE '\\' OR lower(oracle_text) LIKE ? ESCAPE '\\')".to_string(),
            );
            values.push(rusqlite::types::Value::Text(pattern.clone()));
            values.push(rusqlite::types::Value::Text(pattern.clone()));
            values.push(rusqlite::types::Value::Text(pattern));
        }
        if let Some(set) = set.map(str::trim).filter(|s| !s.is_empty()) {
            clauses.push("set_upper = ?".to_string());
            values.push(rusqlite::types::Value::Text(set.to_uppercase()));
        }
        if let Some(nr) = nr.map(str::trim).filter(|n| !n.is_empty()) {
            clauses.push("number_norm = ?".to_string());
            values.push(rusqlite::types::Value::Text(nr.to_string()));
        }
        let where_sql = if clauses.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", clauses.join(" AND "))
        };
        let count_sql = format!("SELECT COUNT(*) FROM cards{where_sql}");
        let total: i64 = self.conn.query_row(
            &count_sql,
            rusqlite::params_from_iter(values.iter()),
            |row| row.get(0),
        )?;
        let select_sql = format!(
            "SELECT {CARD_COLS} FROM cards{where_sql} ORDER BY name_lower, set_upper, id LIMIT ? OFFSET ?"
        );
        let mut bind: Vec<rusqlite::types::Value> = values.clone();
        bind.push(rusqlite::types::Value::Integer(limit));
        bind.push(rusqlite::types::Value::Integer(offset));
        let mut stmt = self.conn.prepare(&select_sql)?;
        let cards: Vec<Value> = stmt
            .query_map(rusqlite::params_from_iter(bind.iter()), |row| row_to_card(row))?
            .filter_map(|r| r.ok())
            .map(|c| c.summary_json())
            .collect();
        Ok(json!({
            "q": q,
            "set": set,
            "nr": nr,
            "total": total,
            "count": cards.len(),
            "limit": limit,
            "offset": offset,
            "cards": cards
        }))
    }

    pub fn list_sets(&self) -> Result<Value> {
        let mut stmt = self
            .conn
            .prepare("SELECT code, name, released_at, card_count FROM sets ORDER BY code")?;
        let sets: Vec<Value> = stmt
            .query_map([], |row| {
                let code: String = row.get(0)?;
                let name: String = row.get(1)?;
                let released_at: String = row.get(2)?;
                let card_count: i64 = row.get(3)?;
                Ok((code, name, released_at, card_count))
            })?
            .filter_map(|r| r.ok())
            .map(|(code, name, released_at, card_count)| {
                let local: i64 = self
                    .conn
                    .query_row(
                        "SELECT COUNT(*) FROM cards WHERE set_upper = UPPER(?1)",
                        [&code],
                        |row| row.get(0),
                    )
                    .unwrap_or(0);
                json!({
                    "code": code,
                    "name": name,
                    "released_at": released_at,
                    "fixture_card_count": card_count,
                    "local_cards": local
                })
            })
            .collect();
        Ok(json!({"total": sets.len(), "sets": sets}))
    }

    pub fn render(&self, content: &str, style_override: Option<&str>) -> Result<(String, usize)> {
        let mut settings = self.settings.clone();
        if let Some(style) = style_override {
            if style != "tooltip" && style != "embedded" {
                bail!("bad_query: style must be tooltip or embedded");
            }
            settings = settings.with_default_style(style);
        }
        Ok(render_shortcodes_count(content, &settings))
    }

    pub fn render_card(&self, raw: &str, style: Option<&str>) -> Result<String> {
        if let Some(style) = style {
            if style != "tooltip" && style != "embedded" {
                bail!("bad_query: style must be tooltip or embedded");
            }
        }
        Ok(render_card_raw(raw, style))
    }

    pub fn render_deck(
        &self,
        content: &str,
        title: Option<&str>,
        style: Option<&str>,
    ) -> Result<String> {
        if let Some(style) = style {
            if style != "tooltip" && style != "embedded" {
                bail!("bad_query: style must be tooltip or embedded");
            }
        }
        Ok(render_deck_raw(content, title, style, &self.settings))
    }

    pub fn examples_json(&self) -> Result<Value> {
        let list = examples()?;
        let mut out = Vec::new();
        for ex in list.as_array().cloned().unwrap_or_default() {
            let shortcode = ex["shortcode"].as_str().unwrap_or("");
            let (html, count) = self.render(shortcode, None)?;
            out.push(json!({
                "id": ex["id"],
                "label": ex["label"],
                "kind": ex["kind"],
                "shortcode": shortcode,
                "html": html,
                "shortcode_count": count
            }));
        }
        Ok(json!({"count": out.len(), "examples": out}))
    }

    pub fn status_summary(&self) -> Result<Value> {
        let cards: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM cards", [], |row| row.get(0))?;
        let sets: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM sets", [], |row| row.get(0))?;
        let imports: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM imports", [], |row| row.get(0))?;
        let with_image: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM cards WHERE image_uri IS NOT NULL",
            [],
            |row| row.get(0),
        )?;
        let fixtures: Vec<Value> = fixture_hashes()
            .into_iter()
            .map(|(path, sha, bytes)| json!({"path": path, "sha256": sha, "bytes": bytes}))
            .collect();
        Ok(json!({
            "port": PORT_ID,
            "version": VERSION,
            "runtime": "rust-single-binary",
            "data_dir": self.data_dir.display().to_string(),
            "cards": cards,
            "cards_with_image": with_image,
            "sets": sets,
            "imports": imports,
            "settings": self.settings.json(),
            "fixtures": fixtures,
            "source_policy": source_policy(),
            "provenance_file": self.data_dir.join("provenance.jsonl").display().to_string()
        }))
    }

    pub fn health_extra(&self) -> Result<Value> {
        let cards: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM cards", [], |row| row.get(0))?;
        let sets: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM sets", [], |row| row.get(0))?;
        let imports: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM imports", [], |row| row.get(0))?;
        Ok(json!({
            "cards": cards,
            "sets": sets,
            "imports": imports,
            "settings": self.settings.json()["effective"],
            "source_policy": source_policy()
        }))
    }
}

pub fn source_policy() -> Value {
    json!({
        "php_runtime": false,
        "wordpress_runtime": false,
        "network": false,
        "scraping": false,
        "third_party_mirror": false,
        "clean_room": true,
        "external_assets": false
    })
}

fn parse_deckbox_href(href: &str) -> (String, Option<String>, Option<String>) {
    let cleaned = href.trim().replace("&amp;", "&");
    let rest = cleaned
        .strip_prefix("https://deckbox.org/mtg/")
        .or_else(|| cleaned.strip_prefix("http://deckbox.org/mtg/"))
        .or_else(|| cleaned.strip_prefix("/mtg/"))
        .unwrap_or(cleaned.as_str());
    let (path, query) = match rest.split_once('?') {
        Some((p, q)) => (p, q),
        None => (rest, ""),
    };
    let name_part = path
        .trim_end_matches("/tooltip")
        .trim_end_matches('/')
        .trim();
    let name = percent_decode(name_part);
    let mut set = None;
    let mut nr = None;
    for part in query.split('&') {
        if let Some((k, v)) = part.split_once('=') {
            match k {
                "set" if !v.is_empty() => set = Some(v.to_uppercase()),
                "nr" if !v.is_empty() => nr = Some(v.to_string()),
                _ => {}
            }
        }
    }
    (name, set, nr)
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(hi), Some(lo)) = (hi, lo) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use tempfile::tempdir;

    fn app() -> (tempfile::TempDir, App) {
        let dir = tempdir().unwrap();
        let app = App::open(dir.path()).unwrap();
        (dir, app)
    }

    #[test]
    fn p38_shortcode_card_basic_and_arena_printing() {
        let s = Settings::default();
        assert_eq!(
            render_shortcodes("[card]Lightning Bolt[/card]", &s),
            "<a class=\"deckbox_link\" target=\"_blank\" href=\"https://deckbox.org/mtg/Lightning Bolt\">Lightning Bolt</a>"
        );
        assert_eq!(
            render_shortcodes("[card]Lightning Bolt (M10) 146[/card]", &s),
            "<a class=\"deckbox_link\" target=\"_blank\" href=\"https://deckbox.org/mtg/Lightning Bolt?set=M10&amp;nr=146\">Lightning Bolt</a>"
        );
        assert_eq!(
            render_shortcodes("[card]Mountain (FIN)[/card]", &s),
            "<a class=\"deckbox_link\" target=\"_blank\" href=\"https://deckbox.org/mtg/Mountain?set=FIN\">Mountain</a>"
        );
        // Set codes are upper-cased case-insensitively and aliases all map to card.
        assert_eq!(
            render_shortcodes("[c]Mountain (fin)[/c]", &s),
            "<a class=\"deckbox_link\" target=\"_blank\" href=\"https://deckbox.org/mtg/Mountain?set=FIN\">Mountain</a>"
        );
        assert_eq!(
            render_shortcodes(
                "[mtg_card]Abrupt Decay (gk1) 57[/mtg_card]",
                &s
            ),
            "<a class=\"deckbox_link\" target=\"_blank\" href=\"https://deckbox.org/mtg/Abrupt Decay?set=GK1&amp;nr=57\">Abrupt Decay</a>"
        );
        // Embedded style matches upstream link/img HTML shape.
        assert_eq!(
            render_shortcodes("[card style=\"embedded\"]Lightning Bolt[/card]", &s),
            "<a class=\"deckbox_link\" target=\"_blank\" href=\"https://deckbox.org/mtg/Lightning Bolt\"><img src=\"https://deckbox.org/mtg/Lightning Bolt/tooltip\" alt=\"Lightning Bolt\" /></a>"
        );
        assert_eq!(
            render_shortcodes(
                "[c style=\"embedded\"]Mountain (FIN) 1[/c]",
                &s
            ),
            "<a class=\"deckbox_link\" target=\"_blank\" href=\"https://deckbox.org/mtg/Mountain?set=FIN&amp;nr=1\"><img src=\"https://deckbox.org/mtg/Mountainset=FIN&amp;nr=1/tooltip\" alt=\"Mountain\" /></a>"
        );
        // Standard card name with no printing, mixed text preserved.
        assert_eq!(
            render_shortcodes("Check out [card]Lightning Bolt[/card] in this deck!", &s),
            "Check out <a class=\"deckbox_link\" target=\"_blank\" href=\"https://deckbox.org/mtg/Lightning Bolt\">Lightning Bolt</a> in this deck!"
        );
        // Unknown tags and unterminated shortcodes stay literal.
        assert_eq!(render_shortcodes("[foo]bar[/foo]", &s), "[foo]bar[/foo]");
        assert_eq!(render_shortcodes("[card]Lightning Bolt", &s), "[card]Lightning Bolt");
    }

    #[test]
    fn p38_deck_shortcode_layout_and_categories() {
        let s = Settings::default();
        let input = "[deck title=\"My Deck's & Yours\" style=\"embedded\"]\nCreatures\n4 Lightning Bolt\n\nLands\n2 Mountain\n\nSideboard\n3 Pyroblast\n[/deck]";
        let html = render_shortcodes(input, &s);
        assert_eq!(html, FIXTURE_EXPECTED_RENDER);
        // Escaped title, column break before Lands, category counts, embedded card_box.
        assert!(html.contains("<h3 class=\"mtg_deck_title\">My Deck&#039;s &amp; Yours</h3>"));
        assert!(html.contains("Creatures (4)"));
        assert!(html.contains("Lands (2)"));
        assert!(html.contains("Sideboard (3)"));
        assert!(html.contains("</td><td>"));
        assert!(html.contains("<td class=\"card_box\"><img class=\"on_page\" src=\"https://deckbox.org/mtg/Lightning Bolt/tooltip\" /></td>"));
        assert!(!html.contains("<script>alert"));
        // Aliases [d], [mtg_deck], default tooltip style, attributes from settings.
        let d = "[d]4 Sol Ring[/d]";
        assert!(render_shortcodes(d, &s).contains("class=\"mtg_deck mtg_deck_tooltip\""));
        assert!(render_shortcodes(d, &s).contains("4&nbsp;<a class=\"deckbox_link\" target=\"_blank\" href=\"https://deckbox.org/mtg/Sol Ring\">Sol Ring</a><br />"));
        let mtg = "[mtg_deck title=\"T\"]2 Mountain[/mtg_deck]";
        let out = render_shortcodes(mtg, &s);
        assert!(out.contains("<h3 class=\"mtg_deck_title\">T</h3>"));
        assert!(out.contains("style=\"max-width:510px;font-size:100%;line-height:140%\""));
        // Category parsing matches upstream test shape (apostrophes + set codes).
        let lines = cleanup_deck_lines(
            "4 Urza's Saga\n2 Mishra's Factory\n1 Black Lotus\n\n1 Adventurer's Inn (FIN) 271\n3 Aerith Rescue Mission (FIN)",
        );
        let cats = parse_deck_structure(&lines);
        assert_eq!(cats.len(), 1);
        assert_eq!(cats[0].name, "");
        assert_eq!(cats[0].cards.len(), 5);
        assert_eq!(cats[0].cards[0].name, "Urza's Saga");
        assert_eq!(cats[0].cards[2].count, 1);
        assert_eq!(cats[0].cards[3].name, "Adventurer's Inn");
        assert_eq!(cats[0].cards[3].set.as_deref(), Some("FIN"));
        assert_eq!(cats[0].cards[3].nr.as_deref(), Some("271"));
        assert_eq!(cats[0].cards[4].name, "Aerith Rescue Mission");
        assert_eq!(cats[0].cards[4].set.as_deref(), Some("FIN"));
        assert_eq!(cats[0].cards[4].nr, None);
        // Invalid style falls back to saved default style.
        let mut s2 = s.clone();
        s2.style = 2;
        let out2 = render_shortcodes("[deck style=\"unknown\"]4 Lightning Bolt[/deck]", &s2);
        assert!(out2.contains("mtg_deck_embedded"), "{out2}");
        let out3 = render_shortcodes("[deck style=\"tooltip\"]4 Lightning Bolt[/deck]", &s2);
        assert!(out3.contains("mtg_deck_tooltip"), "{out3}");
    }

    #[test]
    fn p38_settings_defaults_sanitize_persist() {
        let (dir, mut app) = app();
        let defaults = app.settings_json();
        assert_eq!(defaults["raw"]["tooltip"][0]["style"], 0);
        assert_eq!(defaults["raw"]["tooltip"][0]["deck_width"], 510);
        assert_eq!(defaults["raw"]["tooltip"][0]["font_size"], 100);
        assert_eq!(defaults["raw"]["tooltip"][0]["line_height"], 140);
        assert_eq!(defaults["effective"]["style"], "tooltip");
        // Upstream absint() + empty fallback behavior.
        let res = app
            .update_settings(Some("embedded"), Some("600"), Some("90"), Some("120"))
            .unwrap();
        assert_eq!(res["changed"], true);
        assert_eq!(res["message"], "settings saved");
        assert_eq!(app.settings.style, 2);
        assert_eq!(app.settings.effective_style(), "embedded");
        let res2 = app
            .update_settings(Some("tooltip"), Some("-700"), Some("abc"), Some("0"))
            .unwrap();
        assert_eq!(res2["changed"], true);
        let rendered = app.render("[deck]4 Lightning Bolt[/deck]", None).unwrap().0;
        assert!(rendered.contains("max-width:700px;font-size:100%;line-height:140%"), "{rendered}");
        assert!(rendered.contains("mtg_deck_tooltip"));
        // No-change save reports saved=false and no message.
        let res3 = app
            .update_settings(Some("1"), Some("700"), Some("100"), Some("140"))
            .unwrap();
        assert_eq!(res3["changed"], false);
        assert_eq!(res3["saved"], false);
        assert!(res3["message"].is_null());
        // Unknown style value resets to 0 (effective tooltip).
        app.update_settings(Some("bogus"), None, None, None).unwrap();
        assert_eq!(app.settings.style, 0);
        app.update_settings(Some("embedded"), Some("640"), None, None).unwrap();
        drop(app);
        let app2 = App::open(dir.path()).unwrap();
        assert_eq!(app2.settings.style, 2);
        assert_eq!(app2.settings.deck_width, 640);
        assert_eq!(app2.settings.effective_style(), "embedded");
        // Nonce persists and verifies.
        assert!(app2.verify_nonce(Some(&app2.nonce)));
        assert!(!app2.verify_nonce(Some("wrong")));
    }

    #[test]
    fn p38_seed_fixtures_and_provenance() {
        let dir = tempdir().unwrap();
        let app = App::open(dir.path()).unwrap();
        assert_eq!(
            stat_mode(dir.path()) & 0o777,
            0o700,
            "data dir must be 0700"
        );
        assert_eq!(
            stat_mode(&dir.path().join("port.sqlite3")) & 0o777,
            0o600,
            "sqlite must be 0600"
        );
        let status = app.status_summary().unwrap();
        assert_eq!(status["cards"], 40);
        assert_eq!(status["sets"], 8);
        assert_eq!(status["cards_with_image"], 11);
        let prov = fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap();
        let lines: Vec<&str> = prov.lines().filter(|l| !l.trim().is_empty()).collect();
        assert_eq!(lines.len(), 3, "{prov}");
        assert!(prov.contains("seed:fixtures/cards_p27.json"));
        assert!(prov.contains("seed:fixtures/cards_p01.jsonl"));
        assert!(prov.contains("seed:fixtures/sets.json"));
        assert!(prov.contains(&sha256_hex(FIXTURE_CARDS_P27)));
        assert!(prov.contains(&sha256_hex(FIXTURE_CARDS_P01)));
        assert!(prov.contains(&sha256_hex(FIXTURE_SETS)));
        // Reopen does not duplicate rows or provenance.
        drop(app);
        let app2 = App::open(dir.path()).unwrap();
        assert_eq!(app2.status_summary().unwrap()["cards"], 40);
        let prov2 = fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap();
        assert_eq!(prov2.lines().filter(|l| !l.trim().is_empty()).count(), 3);
        // P01 card has type/oracle/image; P27 card has type/oracle and no invented image.
        let decay = app2
            .card_detail_json("Abrupt Decay", Some("GK1"), Some("57"))
            .unwrap();
        assert_eq!(decay["found"], true);
        assert_eq!(decay["printing_matched"], true);
        assert_eq!(decay["set"], "gk1");
        assert_eq!(decay["set_name"], "GRN Guild Kit");
        assert_eq!(decay["collector_number"], "57");
        assert!(decay["type_line"].as_str().unwrap().contains("Instant"));
        assert!(decay["oracle_text"].as_str().unwrap().contains("Destroy target"));
        assert!(decay["image_uri"].as_str().unwrap().starts_with("https://"));
        let bolt = app2.card_detail_json("Lightning Bolt", None, None).unwrap();
        assert_eq!(bolt["found"], true);
        assert_eq!(bolt["type_line"], "Instant");
        assert!(bolt["oracle_text"].as_str().unwrap().contains("3 damage"));
        assert!(bolt["image_uri"].is_null());
        assert_eq!(bolt["image"]["available"], false);
        // Fixture hash table is exposed.
        let fixtures = fixture_hashes();
        assert_eq!(fixtures.len(), 5);
        assert_eq!(fixtures[0].0, "fixtures/cards_p27.json");
    }

    #[test]
    fn p38_import_validation_and_export_roundtrip() {
        let (dir, mut app) = app();
        let payload = r#"[{"name":"Smoke User Card","set":"tst","collector_number":"7","type_line":"Instant","oracle_text":"Draw a card.","mana_cost":"{1}{U}","cmc":2}]"#;
        let res = app.import_payload(payload, "test:import").unwrap();
        assert_eq!(res["inserted"], 1);
        assert_eq!(res["updated"], 0);
        assert_eq!(res["cards"], 41);
        assert_eq!(res["sha256"], sha256_hex(payload.as_bytes()));
        let prov = fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap();
        assert!(prov.contains("test:import"));
        assert!(prov.contains(&sha256_hex(payload.as_bytes())));
        // Duplicate import updates rather than duplicating.
        let res2 = app
            .import_payload(&payload.replace("Draw a card.", "Draw two cards."), "test:import2")
            .unwrap();
        assert_eq!(res2["inserted"], 0);
        assert_eq!(res2["updated"], 1);
        assert_eq!(res2["cards"], 41);
        let detail = app
            .card_detail_json("Smoke User Card", Some("TST"), Some("7"))
            .unwrap();
        assert_eq!(detail["oracle_text"], "Draw two cards.");
        // P27 map shape and JSONL shape are accepted too.
        let p27map = r#"{"Fixture Map Card":{"types":["Creature"],"supertypes":[],"subtypes":["Human"],"manaCost":"{G}","cmc":1,"text":"Trample","name":"Fixture Map Card"}}"#;
        let r3 = app.import_payload(p27map, "test:map").unwrap();
        assert_eq!(r3["inserted"], 1);
        let jsonl = "{\"name\":\"Line Card\",\"set_code\":\"tst\",\"number\":\"9\",\"type_line\":\"Sorcery\",\"oracle_text\":\"Scry 1.\"}\n";
        let r4 = app.import_payload(jsonl, "test:jsonl").unwrap();
        assert_eq!(r4["inserted"], 1);
        // Malformed payload rejected with bad_request and no partial import.
        let bad = app.import_payload(r#"[{"name":"No Data"}]"#, "test:bad");
        assert!(bad.is_err());
        assert!(format!("{:#}", bad.unwrap_err()).starts_with("bad_request:"));
        let empty = app.import_payload("{}", "test:bad2");
        assert!(empty.is_err());
        let badjson = app.import_payload("[{\"name\": ]", "test:bad3");
        assert!(badjson.is_err());
        // Export includes all cards + settings, and re-import round-trips.
        let export = app.export_json().unwrap();
        assert_eq!(export["format"], "mtg-ports-p38-export");
        assert_eq!(export["cards"].as_array().unwrap().len(), 43);
        let export_text = serde_json::to_string(&export).unwrap();
        let round = app.import_payload(&export_text, "test:roundtrip").unwrap();
        assert_eq!(round["inserted"], 0);
        assert_eq!(round["updated"], 43);
        assert_eq!(round["cards"], 43);
    }

    #[test]
    fn p38_tooltip_api_data_and_fallback() {
        let (_dir, mut app) = app();
        let tip = app
            .tooltip_json(Some("Abrupt Decay"), Some("GK1"), Some("57"), None)
            .unwrap();
        assert_eq!(tip["found"], true);
        assert_eq!(tip["printing_matched"], true);
        assert_eq!(tip["name"], "Abrupt Decay");
        assert_eq!(tip["set_upper"], "GK1");
        assert_eq!(tip["collector_number"], "57");
        assert_eq!(tip["type_line"], "Instant");
        assert!(tip["oracle_text"].as_str().unwrap().contains("Destroy target"));
        assert_eq!(tip["image"]["available"], true);
        assert!(tip["image_uri"].as_str().unwrap().starts_with("https://"));
        assert_eq!(
            tip["deckbox_url"],
            "https://deckbox.org/mtg/Abrupt Decay?set=GK1&nr=57"
        );
        // Unknown printing falls back to known name and reports printing_matched=false.
        let tip2 = app
            .tooltip_json(Some("Lightning Bolt"), Some("M10"), Some("146"), None)
            .unwrap();
        assert_eq!(tip2["found"], true);
        assert_eq!(tip2["printing_matched"], false);
        assert_eq!(tip2["type_line"], "Instant");
        assert!(tip2["image_uri"].is_null());
        // href parsing from a generated deckbox link (HTML-escaped &amp; included).
        let tip3 = app
            .tooltip_json(
                None,
                None,
                None,
                Some("https://deckbox.org/mtg/Abrupt Decay?set=GK1&amp;nr=57"),
            )
            .unwrap();
        assert_eq!(tip3["found"], true);
        assert_eq!(tip3["name"], "Abrupt Decay");
        assert_eq!(tip3["printing_matched"], true);
        // Missing card returns found=false with null data (never invents details).
        let missing = app
            .tooltip_json(Some("Nonexistent Card"), None, None, None)
            .unwrap();
        assert_eq!(missing["found"], false);
        assert!(missing["type_line"].is_null());
        assert!(missing["oracle_text"].is_null());
        assert!(missing["image_uri"].is_null());
        assert_eq!(missing["image"]["available"], false);
        assert!(missing["note"].as_str().unwrap().contains("not in local card fixture"));
        let detail_err = app.card_detail_json("Nonexistent Card", None, None).unwrap_err();
        assert!(format!("{:#}", detail_err).starts_with("not_found:"));
        // Search by q/type, set, number, paging and validation.
        let q = app.search_cards(Some("damage"), None, None, None, None).unwrap();
        assert!(q["total"].as_i64().unwrap() >= 1);
        assert!(q["cards"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["name"] == "Lightning Bolt"));
        let setq = app.search_cards(None, Some("gk1"), None, None, None).unwrap();
        assert_eq!(setq["total"], 1);
        assert_eq!(setq["cards"][0]["name"], "Abrupt Decay");
        let nrq = app.search_cards(None, Some("gk1"), Some("57"), None, None).unwrap();
        assert_eq!(nrq["total"], 1);
        let limited = app.search_cards(None, None, None, Some(2), Some(1)).unwrap();
        assert_eq!(limited["count"], 2);
        assert_eq!(limited["total"], 40);
        assert!(app.search_cards(None, None, None, Some(0), None).is_err());
        assert!(app.search_cards(None, None, None, None, Some(-1)).is_err());
        // Tooltip HTML partial leads with the card image, then metadata/link;
        // missing cards keep explicit no-data notice without invented fields.
        let html = app.tooltip_html(&tip);
        assert!(html.contains("Abrupt Decay"));
        assert!(html.contains("Instant"));
        assert!(html.contains("tooltip-image"));
        let img_pos = html.find("class=\"tooltip-image\"").unwrap();
        let name_pos = html.find("class=\"tooltip-name\"").unwrap();
        assert!(img_pos < name_pos, "card preview image should lead tooltip: {html}");
        assert!(html.contains("Deckbox page") && html.contains("nr=57"));
        let missing_html = app.tooltip_html(&missing);
        assert!(missing_html.contains("data-found=\"false\""));
        assert!(missing_html.contains("Deckbox page"));
        assert!(!missing_html.contains("tooltip-image"));
        // Settings update changes the rendered deck defaults.
        app.update_settings(Some("embedded"), Some("620"), Some("95"), Some("130"))
            .unwrap();
        let rendered = app.render("[deck]4 Lightning Bolt[/deck]", None).unwrap().0;
        assert!(rendered.contains("mtg_deck_embedded"));
        assert!(rendered.contains("max-width:620px;font-size:95%;line-height:130%"));
    }

    #[test]
    fn p38_examples_fixture_and_mixed_parse() {
        let (_dir, app) = app();
        let ex = app.examples_json().unwrap();
        let list = ex["examples"].as_array().unwrap();
        assert_eq!(list.len(), 9);
        let expected = list
            .iter()
            .find(|e| e["id"] == "deck_title_escape")
            .unwrap();
        assert_eq!(expected["html"].as_str().unwrap(), FIXTURE_EXPECTED_RENDER);
        let mixed = "Intro [card]Lightning Bolt[/card] middle [c style=\"embedded\"]Mountain (FIN)[/c] end [unknown]x[/unknown]";
        let (html, count) = app.render(mixed, None).unwrap();
        assert_eq!(count, 2);
        assert!(html.starts_with("Intro <a class=\"deckbox_link\""));
        assert!(html.contains("end [unknown]x[/unknown]"));
        let parsed = parse_shortcodes_json(mixed);
        assert_eq!(parsed["count"], 2);
        assert_eq!(parsed["shortcodes"][0]["tag"], "card");
        assert_eq!(parsed["shortcodes"][0]["parsed"]["name"], "Lightning Bolt");
        assert_eq!(parsed["shortcodes"][1]["parsed"]["name"], "Mountain");
        assert_eq!(parsed["shortcodes"][1]["parsed"]["set"], "FIN");
        assert_eq!(parsed["shortcodes"][1]["parsed"]["embedded"], true);
        let deck_parsed = parse_shortcodes_json("[d]Creatures\n4 Tarmogoyf[/d]");
        assert_eq!(deck_parsed["shortcodes"][0]["kind"], "deck");
        assert_eq!(
            deck_parsed["shortcodes"][0]["parsed"]["categories"][0]["cards"][0]["name"],
            "Tarmogoyf"
        );
        assert_eq!(
            deck_parsed["shortcodes"][0]["parsed"]["categories"][0]["count"],
            4
        );
        // Card style override for CLI/API rendering.
        let embedded = app.render_card("Lightning Bolt (M10) 146", Some("embedded")).unwrap();
        assert!(embedded.contains("<img src=\"https://deckbox.org/mtg/Lightning Bolt"));
        assert!(app.render_card("Lightning Bolt", Some("bogus")).is_err());
        assert!(app.render("[deck]1 Mountain[/deck]", Some("bogus")).is_err());
        // parse shortcode fixture examples all render non-empty.
        for item in list {
            assert!(!item["html"].as_str().unwrap().is_empty());
            assert!(item["shortcode_count"].as_u64().unwrap() >= 1);
        }
    }

    fn stat_mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode()
    }
}
