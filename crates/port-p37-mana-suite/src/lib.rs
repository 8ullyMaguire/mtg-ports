//! P37 — clean-room combined `mana` + `mtg-font` + `react-mana` parity port.
//!
//! Pure domain logic: embedded symbol catalog parsing/validation, mana cost
//! parsing, `<Mana>`-compatible HTML rendering, CSS class generation, original
//! clean-room SVG glyph generation, SQLite snapshot storage and provenance.
//! No upstream font binaries, artwork, JavaScript or npm packages are used.

use anyhow::{anyhow, bail, Context, Result};
use port_core::{open_db, record_provenance, sha256_hex};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

pub const PORT_ID: &str = "p37-mana-suite";
pub const CATALOG_SCHEMA: &str = "port-p37-mana-suite.catalog.v1";
pub const EXPORT_SCHEMA: &str = "port-p37-mana-suite.export.v1";
pub const ATTRIBUTION: &str = "Clean-room behavior port of andrewgioia/mana (MIT CSS; SIL OFL 1.1 font; WotC-owned symbol artwork), AlexandreArpin/mtg-font (MIT) and Saeris/react-mana (MIT). Only interface metadata is derived from upstream; every SVG glyph is an original local geometric asset and no upstream font/artwork is copied.";
pub const MIGRATION_SQL: &str = include_str!("../migrations/0001_init.sql");
pub const FIXTURE_SYMBOLS: &str = include_str!("../fixtures/symbols.json");
pub const FIXTURE_SYMBOLS_SHA256: &str =
    "befd3f89ea614b7dc215135399981992b4842387944014d57a642b657f123c88";
pub const REACT_SIZES: [&str; 5] = ["2x", "3x", "4x", "5x", "6x"];
pub const REACT_LOYALTY_SYMBOLS: [&str; 4] =
    ["loyalty-up", "loyalty-down", "loyalty-zero", "loyalty-start"];

// ---------------------------------------------------------------------------
// Catalog
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SymbolEntry {
    pub source: String,
    pub class: String,
    pub label: String,
    pub category: String,
    pub content: String,
    pub codepoint: String,
}

#[derive(Clone, Debug, Default)]
pub struct Catalog {
    pub sources: Vec<Value>,
    pub mana: Vec<SymbolEntry>,
    pub mtg_font: Vec<SymbolEntry>,
    pub react_groups: Vec<(String, Vec<(String, String)>)>,
    pub mana_helpers: Value,
    pub mtg_helpers: Value,
    pub note: String,
}

fn nonempty_str<'a>(obj: &'a Value, key: &str, ctx: &str) -> Result<&'a str> {
    obj.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("bad_catalog: {ctx} missing non-empty '{key}'"))
}

fn parse_entries(doc: &Value, key: &str, default_source: &str) -> Result<Vec<SymbolEntry>> {
    let arr = doc
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("bad_catalog: missing array '{key}'"))?;
    if arr.is_empty() {
        bail!("bad_catalog: '{key}' must not be empty");
    }
    let mut out = Vec::with_capacity(arr.len());
    let mut seen = std::collections::BTreeSet::new();
    for (i, item) in arr.iter().enumerate() {
        let ctx = format!("{key}[{i}]");
        let class = nonempty_str(item, "class", &ctx)?;
        let content = nonempty_str(item, "content", &ctx)?;
        let entry = SymbolEntry {
            source: item
                .get("source")
                .and_then(Value::as_str)
                .unwrap_or(default_source)
                .to_string(),
            class: class.to_string(),
            label: nonempty_str(item, "label", &ctx)?.to_string(),
            category: nonempty_str(item, "category", &ctx)?.to_string(),
            content: content.to_string(),
            codepoint: nonempty_str(item, "codepoint", &ctx)?.to_string(),
        };
        if entry.source != default_source {
            bail!(
                "bad_catalog: {ctx} source '{}' does not match '{default_source}'",
                entry.source
            );
        }
        if !seen.insert(entry.class.clone()) {
            bail!("bad_catalog: duplicate {default_source} class '{}'", entry.class);
        }
        out.push(entry);
    }
    Ok(out)
}

pub fn parse_catalog(raw: &str) -> Result<Catalog> {
    let doc: Value =
        serde_json::from_str(raw).map_err(|e| anyhow!("bad_catalog: invalid JSON: {e}"))?;
    if doc.get("schema").and_then(Value::as_str) != Some(CATALOG_SCHEMA) {
        bail!("bad_catalog: schema must be '{CATALOG_SCHEMA}'");
    }
    let sources = doc
        .get("sources")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(|| anyhow!("bad_catalog: missing array 'sources'"))?;
    if sources.len() != 3 {
        bail!("bad_catalog: expected 3 source entries, got {}", sources.len());
    }
    let mana = parse_entries(&doc, "mana_symbols", "mana")?;
    let mtg_font = parse_entries(&doc, "mtg_font_symbols", "mtg-font")?;
    let react_obj = doc
        .get("react_symbols")
        .and_then(Value::as_object)
        .ok_or_else(|| anyhow!("bad_catalog: missing object 'react_symbols'"))?;
    if react_obj.is_empty() {
        bail!("bad_catalog: 'react_symbols' must not be empty");
    }
    let mut react_groups = Vec::new();
    let mut seen_react = std::collections::BTreeSet::new();
    for (group, mapping) in react_obj {
        let map = mapping
            .as_object()
            .ok_or_else(|| anyhow!("bad_catalog: react_symbols group '{group}' must be an object"))?;
        let mut entries = Vec::new();
        for (class, label) in map {
            let label = label
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    anyhow!("bad_catalog: react_symbols[{group}].{class} must be a non-empty string")
                })?;
            if class.trim().is_empty() {
                bail!("bad_catalog: react_symbols[{group}] has empty class");
            }
            if !seen_react.insert(class.clone()) {
                bail!("bad_catalog: duplicate react-mana symbol '{class}'");
            }
            entries.push((class.clone(), label.to_string()));
        }
        entries.sort();
        react_groups.push((group.clone(), entries));
    }
    react_groups.sort_by(|a, b| a.0.cmp(&b.0));
    let mana_helpers = doc
        .get("mana_helpers")
        .cloned()
        .ok_or_else(|| anyhow!("bad_catalog: missing object 'mana_helpers'"))?;
    let mtg_helpers = doc
        .get("mtg_helpers")
        .cloned()
        .ok_or_else(|| anyhow!("bad_catalog: missing object 'mtg_helpers'"))?;
    if !mana_helpers.is_object() || !mtg_helpers.is_object() {
        bail!("bad_catalog: helpers must be objects");
    }
    Ok(Catalog {
        sources,
        mana,
        mtg_font,
        react_groups,
        mana_helpers,
        mtg_helpers,
        note: doc
            .get("note")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
    })
}

impl Catalog {
    pub fn embedded() -> Result<Catalog> {
        parse_catalog(FIXTURE_SYMBOLS)
    }

    pub fn mana_classes(&self) -> std::collections::BTreeSet<&str> {
        self.mana.iter().map(|e| e.class.as_str()).collect()
    }

    pub fn mana_contains(&self, class: &str) -> bool {
        self.mana.iter().any(|e| e.class == class)
    }

    pub fn mtg_font_classes(&self) -> std::collections::BTreeSet<&str> {
        self.mtg_font.iter().map(|e| e.class.as_str()).collect()
    }

    pub fn source_entries(&self, source: &str) -> Option<&[SymbolEntry]> {
        match source {
            "mana" => Some(&self.mana),
            "mtg-font" => Some(&self.mtg_font),
            _ => None,
        }
    }

    pub fn find(&self, source: &str, class: &str) -> Option<&SymbolEntry> {
        self.source_entries(source)?
            .iter()
            .find(|e| e.class == class)
    }

    pub fn react_label(&self, class: &str) -> Option<&str> {
        self.react_groups
            .iter()
            .flat_map(|(_, entries)| entries.iter())
            .find(|(c, _)| c == class)
            .map(|(_, label)| label.as_str())
    }

    pub fn react_is_loyalty(&self, class: &str) -> bool {
        self.react_groups
            .iter()
            .any(|(group, entries)| {
                group == "Loyalty Symbols" && entries.iter().any(|(c, _)| c == class)
            })
    }

    pub fn react_flat_icons(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for (_, entries) in &self.react_groups {
            for (class, label) in entries {
                out.insert(class.clone(), label.clone());
            }
        }
        out
    }

    pub fn react_symbol_count(&self) -> usize {
        self.react_groups.iter().map(|(_, e)| e.len()).sum()
    }
}

pub fn fixture_hashes() -> Vec<(&'static str, String, usize)> {
    vec![
        (
            "fixtures/symbols.json",
            sha256_hex(FIXTURE_SYMBOLS.as_bytes()),
            FIXTURE_SYMBOLS.len(),
        ),
        (
            "migrations/0001_init.sql",
            sha256_hex(MIGRATION_SQL.as_bytes()),
            MIGRATION_SQL.len(),
        ),
    ]
}

// ---------------------------------------------------------------------------
// HTML rendering — react-mana `<Mana>` contract
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct ManaProps {
    pub symbol: String,
    pub size: String,
    pub cost: bool,
    pub shadow: bool,
    pub half: bool,
    pub fixed: bool,
    pub loyalty: Option<f64>,
    pub class_name: Option<String>,
}

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// Parse a loyalty prop/query value: only finite integers in 0..=20 add a
/// `ms-loyalty-N` class (react-mana guards `typeof loyalty === number` and the
/// 0..20 range; NaN/Infinity/non-numeric/out-of-range are ignored).
pub fn parse_loyalty(raw: &str) -> Option<f64> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    let value: f64 = t.parse().ok()?;
    if value.is_finite() && value.fract() == 0.0 && (0.0..=20.0).contains(&value) {
        Some(value)
    } else {
        None
    }
}

/// Render the exact `<i class="ms ...">` markup produced by the upstream
/// react-mana `Mana` component (classnames order, title/alt labels for valid
/// symbols, `aria-hidden`, size/cost/shadow/half/fixed/loyalty handling).
pub fn render_mana(props: &ManaProps, catalog: &Catalog) -> String {
    let icon_label = catalog.react_label(&props.symbol);
    let mut classes: Vec<String> = Vec::new();
    if let Some(custom) = props
        .class_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        classes.push(custom.to_string());
    }
    classes.push("ms".to_string());
    if icon_label.is_some() {
        classes.push(format!("ms-{}", props.symbol));
    }
    if REACT_SIZES.contains(&props.size.as_str()) {
        classes.push(format!("ms-{}", props.size));
    }
    if props.cost || props.shadow || props.half {
        classes.push("ms-cost".to_string());
    }
    if props.shadow {
        classes.push("ms-shadow".to_string());
    }
    if props.half {
        classes.push("ms-half".to_string());
    }
    if props.fixed {
        classes.push("ms-fw".to_string());
    }
    if catalog.react_is_loyalty(&props.symbol) {
        if let Some(value) = props.loyalty {
            if value.is_finite()
                && value.fract() == 0.0
                && value >= 0.0
                && value <= 20.0
            {
                classes.push(format!("ms-loyalty-{}", value as i64));
            }
        }
    }

    let mut out = String::from("<i");
    if let Some(label) = icon_label {
        let escaped = escape_html(label);
        out.push_str(&format!(" title=\"{escaped}\" alt=\"{escaped}\""));
    }
    out.push_str(&format!(
        " class=\"{}\" aria-hidden=\"true\"></i>",
        escape_html(&classes.join(" "))
    ));
    out
}

// ---------------------------------------------------------------------------
// Mana cost parser (M22 `{W}{U}` symbol strings)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CostToken {
    pub raw: String,
    pub class: String,
    pub label: String,
    pub category: String,
}

fn letter_component(part: &str) -> Option<&'static str> {
    match part.to_ascii_uppercase().as_str() {
        "W" => Some("w"),
        "U" => Some("u"),
        "B" => Some("b"),
        "R" => Some("r"),
        "G" => Some("g"),
        "C" => Some("c"),
        "S" => Some("s"),
        "P" => Some("p"),
        "2" => Some("2"),
        _ => None,
    }
}

fn resolve_cost_token(token: &str, catalog: &Catalog) -> Result<String> {
    let t = token.trim();
    if t.is_empty() {
        bail!("bad_query: empty mana symbol in cost");
    }
    let upper = t.to_ascii_uppercase();
    let single = match upper.as_str() {
        "W" => Some("w"),
        "U" => Some("u"),
        "B" => Some("b"),
        "R" => Some("r"),
        "G" => Some("g"),
        "C" => Some("c"),
        "S" => Some("s"),
        "P" => Some("p"),
        "X" => Some("x"),
        "Y" => Some("y"),
        "Z" => Some("z"),
        "E" => Some("e"),
        "T" => Some("tap"),
        "Q" => Some("untap"),
        "INFINITY" | "∞" => Some("infinity"),
        "1/2" | "½" => Some("1-2"),
        "TOXIC" | "POISON" => Some("ability-toxic"),
        _ => None,
    };
    if let Some(class) = single {
        return Ok(class.to_string());
    }
    if upper.chars().all(|c| c.is_ascii_digit()) {
        if catalog.mana_contains(t) {
            return Ok(t.to_string());
        }
        bail!("bad_query: unsupported generic mana symbol {{{t}}}");
    }

    if t.contains('/') {
        let parts: Vec<&str> = t.split('/').collect();
        if parts.len() < 2 || parts.len() > 3 {
            bail!("bad_query: malformed hybrid/phyrexian mana symbol {{{t}}}");
        }
        let mut mapped = Vec::new();
        for part in &parts {
            let comp = letter_component(part)
                .ok_or_else(|| anyhow!("bad_query: unknown cost symbol {{{t}}}"))?;
            mapped.push(comp);
        }
        if mapped.len() == 3 {
            // e.g. {W/U/P}: find the two-colour hybrid then append phyrexian.
            if let Some(pos) = mapped.iter().position(|c| *c == "p") {
                let mut colours: Vec<&str> =
                    mapped.iter().enumerate().filter(|(i, _)| *i != pos).map(|(_, c)| *c).collect();
                let a_b = format!("{}{}", colours[0], colours[1]);
                let b_a = format!("{}{}", colours[1], colours[0]);
                let pair = if catalog.mana_contains(&a_b) {
                    Some(a_b)
                } else if catalog.mana_contains(&b_a) {
                    Some(b_a)
                } else {
                    None
                };
                if let Some(pair) = pair {
                    colours.clear();
                    let candidate = format!("{pair}p");
                    if catalog.mana_contains(&candidate) {
                        return Ok(candidate);
                    }
                }
            }
            bail!("bad_query: unknown cost symbol {{{t}}}");
        }
        let joined = format!("{}{}", mapped[0], mapped[1]);
        if catalog.mana_contains(&joined) {
            return Ok(joined);
        }
        let reversed = format!("{}{}", mapped[1], mapped[0]);
        if catalog.mana_contains(&reversed) {
            return Ok(reversed);
        }
        bail!("bad_query: unknown cost symbol {{{t}}}");
    }

    let lower = t.to_ascii_lowercase();
    if catalog.mana_contains(&lower) {
        return Ok(lower);
    }
    bail!("bad_query: unknown cost symbol {{{t}}}")
}

/// Parse a M22 mana cost string such as `{W}{U}`, `{2/W}`, `{W/U/P}`, `{X}`.
/// Every token must be a braced symbol; unterminated/empty/unknown tokens are
/// refused with `bad_query`.
pub fn parse_cost(input: &str, catalog: &Catalog) -> Result<Vec<CostToken>> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        bail!("bad_query: empty mana cost");
    }
    let mut tokens = Vec::new();
    let mut rest = trimmed;
    while !rest.is_empty() {
        if rest.starts_with(char::is_whitespace) {
            rest = rest.trim_start();
            continue;
        }
        if !rest.starts_with('{') {
            bail!(
                "bad_query: expected '{{' in mana cost at '{}'",
                rest.chars().take(12).collect::<String>()
            );
        }
        let close = rest
            .find('}')
            .ok_or_else(|| anyhow!("bad_query: unterminated brace in mana cost"))?;
        if close == 0 {
            bail!("bad_query: empty mana symbol in cost");
        }
        let inner = &rest[1..close];
        if inner.contains('{') {
            bail!("bad_query: nested brace in mana cost");
        }
        let raw = format!("{{{inner}}}");
        let class = resolve_cost_token(inner, catalog)?;
        let entry = catalog
            .find("mana", &class)
            .ok_or_else(|| anyhow!("bad_query: cost symbol class '{class}' missing from catalog"))?;
        tokens.push(CostToken {
            raw,
            class,
            label: entry.label.clone(),
            category: entry.category.clone(),
        });
        rest = &rest[close + 1..];
    }
    if tokens.is_empty() {
        bail!("bad_query: empty mana cost");
    }
    Ok(tokens)
}

pub fn render_cost(input: &str, catalog: &Catalog) -> Result<String> {
    let tokens = parse_cost(input, catalog)?;
    let mut out = String::new();
    for token in tokens {
        out.push_str(&render_mana(
            &ManaProps {
                symbol: token.class,
                cost: true,
                ..Default::default()
            },
            catalog,
        ));
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// CSS generation — class/codepoint parity, clean-room authored rules
// ---------------------------------------------------------------------------

pub fn mana_css(catalog: &Catalog) -> String {
    let mut out = String::new();
    out.push_str(
        "/*! port-p37-mana-suite — clean-room mana CSS generated from embedded interface metadata.\n * Class names/codepoints match andrewgioia/mana 1.18.0 (MIT CSS); no upstream font or artwork is bundled.\n */\n",
    );
    out.push_str(".ms { display: inline-block; font-style: normal; font-weight: normal; line-height: 1; text-rendering: auto; -webkit-font-smoothing: antialiased; -moz-osx-font-smoothing: grayscale; }\n");
    out.push_str(".ms::before { display: inline-block; }\n");
    for entry in &catalog.mana {
        out.push_str(&format!(
            ".ms-{}::before {{ content: \"{}\"; }}\n",
            entry.class, entry.content
        ));
    }
    out.push_str(".ms-cost { background-color: #beb9b2; border-radius: 1em; color: #111; font-size: 0.95em; width: 1.3em; height: 1.3em; line-height: 1.35em; text-align: center; }\n");
    for (classes, colour) in [
        (["w", "wp"].as_slice(), "#f0f2c0"),
        (["u", "up"].as_slice(), "#b5cde3"),
        (["b", "bp"].as_slice(), "#aca29a"),
        (["r", "rp"].as_slice(), "#db8664"),
        (["g", "gp"].as_slice(), "#93b483"),
    ] {
        let sels: Vec<String> = classes
            .iter()
            .map(|c| format!(".ms-cost.ms-{c}"))
            .collect();
        out.push_str(&format!("{} {{ background-color: {colour}; }}\n", sels.join(", ")));
    }
    out.push_str(".ms-cost.ms-wu, .ms-cost.ms-wb, .ms-cost.ms-ub, .ms-cost.ms-ur, .ms-cost.ms-br, .ms-cost.ms-bg, .ms-cost.ms-rw, .ms-cost.ms-rg, .ms-cost.ms-gw, .ms-cost.ms-gu, .ms-cost.ms-2w, .ms-cost.ms-2u, .ms-cost.ms-2b, .ms-cost.ms-2r, .ms-cost.ms-2g, .ms-cost.ms-cw, .ms-cost.ms-cu, .ms-cost.ms-cb, .ms-cost.ms-cr, .ms-cost.ms-cg, .ms-cost.ms-wup, .ms-cost.ms-wbp, .ms-cost.ms-ubp, .ms-cost.ms-urp, .ms-cost.ms-brp, .ms-cost.ms-bgp, .ms-cost.ms-rwp, .ms-cost.ms-rgp, .ms-cost.ms-gwp, .ms-cost.ms-gup { background: linear-gradient(135deg, #cfc9c2 0%, #cfc9c2 50%, #b5cde3 50%, #b5cde3 100%); position: relative; width: 1.3em; height: 1.3em; }\n");
    out.push_str(".ms-cost.ms-shadow { box-shadow: -0.06em 0.07em 0 #111, 0 0.06em 0 #111; }\n");
    out.push_str(".ms-half { width: 0.675em; margin-left: 0.675em; overflow: hidden; border-radius: 0 1em 1em 0; }\n");
    out.push_str(".ms-half::before { margin-left: -0.65em; }\n");
    out.push_str(".ms-fw { width: 1em; text-align: center; }\n");
    for (class, size) in [
        ("2x", "1.75em"),
        ("3x", "2.25em"),
        ("4x", "3em"),
        ("5x", "3.75em"),
        ("6x", "4.5em"),
    ] {
        out.push_str(&format!(".ms-{class} {{ font-size: {size}; }}\n"));
    }
    out.push_str(".ms-split { position: relative; width: 1.3em; height: 1.3em; }\n");
    out.push_str(".ms-split::before, .ms-split::after { font-size: 0.55em !important; position: absolute; }\n");
    out.push_str(".ms-duo { color: #fff; }\n");
    out.push_str(".ms-100 { width: 2.4em; }\n");
    out.push_str(".ms-1000000 { width: 3.6em; }\n");

    for n in 0..=20 {
        out.push_str(&format!(".ms-loyalty-{n}::after {{ content: \"{n}\"; }}\n"));
    }
    out.push_str(".ms-loyalty-25::after { content: \"25\"; }\n");
    out.push_str(".ms-loyalty-x::after { content: \"X\"; }\n");
    for n in 1..=20 {
        out.push_str(&format!(
            ".ms-loyalty-up.ms-loyalty-{n}::after {{ content: \"+{n}\"; }}\n"
        ));
        out.push_str(&format!(
            ".ms-loyalty-down.ms-loyalty-{n}::after {{ content: \"-{n}\"; }}\n"
        ));
        out.push_str(&format!(
            ".ms-loyalty-start.ms-loyalty-{n}::after {{ content: \"{n}\"; }}\n"
        ));
    }
    out.push_str(".ms-loyalty-zero::after { content: \"0\"; }\n");
    out.push_str(".ms-loyalty-up.ms-loyalty-25::after { content: \"+25\"; }\n");
    out.push_str(".ms-loyalty-down.ms-loyalty-25::after { content: \"-25\"; }\n");
    out.push_str(".ms-loyalty-start.ms-loyalty-25::after { content: \"25\"; }\n");
    out.push_str(".ms-loyalty-up.ms-loyalty-x::after { content: \"+X\"; }\n");
    out.push_str(".ms-loyalty-down.ms-loyalty-x::after { content: \"-X\"; }\n");
    out.push_str(".ms-loyalty-start.ms-loyalty-x::after { content: \"X\"; }\n");
    for (n, roman) in [
        (1, "I"),
        (2, "II"),
        (3, "III"),
        (4, "IV"),
        (5, "V"),
        (6, "VI"),
    ] {
        out.push_str(&format!(".ms-saga-{n}::after {{ content: \"{roman}\"; }}\n"));
    }
    for n in 0..=20 {
        out.push_str(&format!(".ms-defense-{n}::after {{ content: \"{n}\"; }}\n"));
    }
    out.push_str(".ms-defense-25::after { content: \"25\"; }\n");
    out.push_str(".ms-defense-x::after { content: \"X\"; }\n");
    out
}

pub fn mtg_font_css(catalog: &Catalog) -> String {
    let mut out = String::new();
    out.push_str(
        "/*! port-p37-mana-suite — clean-room mtg-font CSS generated from embedded interface metadata.\n * Class names/codepoints match AlexandreArpin/mtg-font 0.1.0 (MIT); no upstream font files are bundled.\n */\n",
    );
    out.push_str(".mi, .mi:before { display: inline-block; font-style: normal; font-weight: normal; line-height: 1; font-size: inherit; text-rendering: auto; -webkit-font-smoothing: antialiased; -moz-osx-font-smoothing: grayscale; }\n");
    out.push_str(".mi-lg { font-size: 1.33333333em; line-height: 0.75em; vertical-align: -15%; }\n");
    for (class, size) in [("2x", "2em"), ("3x", "3em"), ("4x", "4em"), ("5x", "5em")] {
        out.push_str(&format!(".mi-{class} {{ font-size: {size}; }}\n"));
    }
    out.push_str(".mi-fw { width: 1.28571429em; text-align: center; }\n");
    out.push_str(".mi-rotate-90 { transform: rotate(90deg); }\n");
    out.push_str(".mi-rotate-180 { transform: rotate(180deg); }\n");
    out.push_str(".mi-rotate-270 { transform: rotate(270deg); }\n");
    out.push_str(".mi-flip-horizontal { transform: scale(-1, 1); }\n");
    out.push_str(".mi-flip-vertical { transform: scale(1, -1); }\n");
    for entry in &catalog.mtg_font {
        out.push_str(&format!(
            ".mi-{}:before {{ content: \"{}\"; }}\n",
            entry.class, entry.content
        ));
    }
    out.push_str(".mi-mana, .mi-mana-w, .mi-mana-u, .mi-mana-b, .mi-mana-r, .mi-mana-g { width: 1em; height: 0; padding-bottom: 1em; text-align: center; color: rgb(13,15,15); background: rgb(202,197,192); border-radius: 100%; }\n");
    for (suffix, colour) in [
        ("w", "rgb(248,246,216)"),
        ("u", "rgb(193,215,233)"),
        ("b", "rgb(186,177,171)"),
        ("r", "rgb(228,153,119)"),
        ("g", "rgb(163,192,149)"),
    ] {
        out.push_str(&format!(
            ".mi-mana-{suffix}, .mi-{suffix}.mi-mana, .mi-split .mi-{suffix} {{ background: {colour} !important; }}\n"
        ));
    }
    out.push_str(".mi-mana.mi-shadow, .mi-mana-w.mi-shadow, .mi-mana-u.mi-shadow, .mi-mana-b.mi-shadow, .mi-mana-r.mi-shadow, .mi-mana-g.mi-shadow { box-shadow: -0.02em 0.04em 0.02em #000; }\n");
    out.push_str(".mi-split { display: inline-block; transform: rotate(45deg); }\n");
    out.push_str(".mi-split .mi { background: rgb(202,197,192); border-radius: 100% / 50%; }\n");
    out.push_str(".mi-split .mi:nth-child(1) { border-top-right-radius: 0; border-bottom-right-radius: 0; }\n");
    out.push_str(".mi-split .mi:nth-child(2) { border-top-left-radius: 0; border-bottom-left-radius: 0; }\n");
    out.push_str(".mi-split .mi:before { display: inline-block; position: relative; font-size: 0.44em; margin: 0.08em; transform: rotate(-45deg); }\n");
    out.push_str(".mi-shadow { box-shadow: -0.02em 0.04em 0.02em #000; }\n");
    out
}

// ---------------------------------------------------------------------------
// Original clean-room SVG glyph generation
// ---------------------------------------------------------------------------

fn xml_escape(s: &str) -> String {
    escape_html(s)
}

fn glyph_text(class: &str) -> String {
    let special = match class {
        "tap" => Some("T"),
        "untap" => Some("Q"),
        "chaos" => Some("CH"),
        "infinity" => Some("INF"),
        "1-2" => Some("1/2"),
        "100" => Some("100"),
        "1000000" => Some("1M"),
        "energy" => Some("E"),
        "phyrexian" => Some("P"),
        "planeswalk" => Some("PW"),
        "tombstone" => Some("TS"),
        "multiple" => Some("M"),
        _ => None,
    };
    if let Some(t) = special {
        return t.to_string();
    }
    let chars: Vec<char> = class.chars().collect();
    if chars.len() == 1 {
        return chars[0].to_ascii_uppercase().to_string();
    }
    let hybrid_pairs = [
        "wu", "wb", "ub", "ur", "br", "bg", "rg", "rw", "gw", "gu", "2w", "2u", "2b", "2r", "2g",
        "cw", "cu", "cb", "cr", "cg", "wp", "up", "bp", "rp", "gp",
    ];
    if hybrid_pairs.contains(&class) {
        return format!(
            "{}/{}",
            chars[0].to_ascii_uppercase(),
            chars[1].to_ascii_uppercase()
        );
    }
    if let Some(first) = class.strip_suffix('p') {
        if hybrid_pairs.contains(&first) {
            return format!(
                "{}/{}/P",
                first.chars().next().unwrap_or('?').to_ascii_uppercase(),
                first.chars().nth(1).unwrap_or('?').to_ascii_uppercase()
            );
        }
    }
    let token = class.rsplit('-').next().unwrap_or(class);
    let text: String = token
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(2)
        .collect::<String>()
        .to_ascii_uppercase();
    if text.is_empty() {
        "?".to_string()
    } else {
        text
    }
}

fn glyph_fill(class: &str, source: &str) -> &'static str {
    let first = class.chars().next().unwrap_or('?').to_ascii_lowercase();
    match first {
        'w' if class == "w" || class.starts_with('w') => "#f8f6d8",
        'u' => "#c1d7e9",
        'b' => "#b9b1aa",
        'r' => "#e49977",
        'g' => "#a3c095",
        'c' => "#cfc9c2",
        's' => "#e9f2f7",
        '2' => "#d8d2c8",
        _ if source == "mtg-font" => "#d9c4a3",
        _ => "#e2d8c6",
    }
}

/// Generate an original local geometric SVG for any catalog symbol. The artwork
/// is deterministically derived from the clean-room class metadata only; no
/// upstream glyph path or font outline is copied.
pub fn glyph_svg(catalog: &Catalog, source: &str, class: &str) -> Option<String> {
    let entry = catalog.find(source, class)?;
    let label = xml_escape(&entry.label);
    let text = xml_escape(&glyph_text(class));
    let fill = glyph_fill(class, source);
    let shape = if source == "mtg-font" {
        format!(
            "<rect x=\"6\" y=\"6\" width=\"52\" height=\"52\" rx=\"10\" fill=\"{fill}\" stroke=\"#111\" stroke-width=\"3\"/>"
        )
    } else if entry.category == "Card Types" || class == "instant" || class == "sorcery" {
        format!(
            "<path d=\"M32 4 L60 32 L32 60 L4 32 Z\" fill=\"{fill}\" stroke=\"#111\" stroke-width=\"3\"/>"
        )
    } else {
        format!(
            "<circle cx=\"32\" cy=\"32\" r=\"27\" fill=\"{fill}\" stroke=\"#111\" stroke-width=\"3\"/>"
        )
    };
    let font_size = if text.chars().count() > 2 {
        15
    } else if text.chars().count() == 2 {
        19
    } else {
        24
    };
    Some(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 64 64\" data-origin=\"clean-room-p37\" data-source=\"{source}\" data-symbol=\"{class}\" role=\"img\" aria-label=\"{label}\">\n  <title>{label}</title>\n  {shape}\n  <text x=\"32\" y=\"40\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"{font_size}\" font-weight=\"700\" fill=\"#111\">{text}</text>\n</svg>\n"
    ))
}

// ---------------------------------------------------------------------------
// SQLite storage, snapshots, provenance
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct SnapshotRow {
    pub id: i64,
    pub version: String,
    pub source: String,
    pub sha256: String,
    pub mana_count: i64,
    pub mtg_font_count: i64,
    pub react_count: i64,
    pub raw_json: String,
    pub imported_at: String,
}

const SNAPSHOT_COLS: &str =
    "id, version, source, sha256, mana_count, mtg_font_count, react_count, raw_json, imported_at";

fn snapshot_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SnapshotRow> {
    Ok(SnapshotRow {
        id: row.get(0)?,
        version: row.get(1)?,
        source: row.get(2)?,
        sha256: row.get(3)?,
        mana_count: row.get(4)?,
        mtg_font_count: row.get(5)?,
        react_count: row.get(6)?,
        raw_json: row.get(7)?,
        imported_at: row.get(8)?,
    })
}

pub fn snapshot_summary(row: &SnapshotRow) -> Value {
    json!({
        "object": "catalog_snapshot",
        "id": row.id,
        "version": row.version,
        "source": row.source,
        "sha256": row.sha256,
        "mana_symbols": row.mana_count,
        "mtg_font_symbols": row.mtg_font_count,
        "react_symbols": row.react_count,
        "raw_bytes": row.raw_json.len(),
        "imported_at": row.imported_at
    })
}

pub fn active_snapshot_row(conn: &Connection) -> Result<Option<SnapshotRow>> {
    Ok(conn
        .query_row(
            &format!("SELECT {SNAPSHOT_COLS} FROM catalog_snapshots ORDER BY id DESC LIMIT 1"),
            [],
            snapshot_from_row,
        )
        .optional()?)
}

pub fn snapshot_row_by_id(conn: &Connection, id: i64) -> Result<Option<SnapshotRow>> {
    Ok(conn
        .query_row(
            &format!("SELECT {SNAPSHOT_COLS} FROM catalog_snapshots WHERE id = ?1"),
            [id],
            snapshot_from_row,
        )
        .optional()?)
}

pub fn load_active_catalog(conn: &Connection) -> Result<(Catalog, String)> {
    let row = active_snapshot_row(conn)?
        .ok_or_else(|| anyhow!("snapshot_not_found: no active catalog snapshot"))?;
    let catalog = parse_catalog(&row.raw_json)?;
    Ok((catalog, row.raw_json))
}

fn rebuild_catalog_tables(conn: &Connection, catalog: &Catalog) -> Result<()> {
    conn.execute("DELETE FROM symbols", [])?;
    conn.execute("DELETE FROM react_symbols", [])?;
    {
        let mut stmt = conn.prepare(
            "INSERT INTO symbols (source, class, label, category, content, codepoint)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        for entry in catalog.mana.iter().chain(catalog.mtg_font.iter()) {
            stmt.execute(params![
                entry.source,
                entry.class,
                entry.label,
                entry.category,
                entry.content,
                entry.codepoint
            ])?;
        }
    }
    {
        let mut stmt = conn.prepare(
            "INSERT INTO react_symbols (group_name, class, label, ord) VALUES (?1, ?2, ?3, ?4)",
        )?;
        for (group, entries) in &catalog.react_groups {
            for (ord, (class, label)) in entries.iter().enumerate() {
                stmt.execute(params![group, class, label, ord as i64])?;
            }
        }
    }
    Ok(())
}

pub fn insert_snapshot(
    conn: &Connection,
    data_dir: &Path,
    raw: &str,
    version: &str,
    source: &str,
) -> Result<Value> {
    let catalog = parse_catalog(raw)?;
    let sha = sha256_hex(raw.as_bytes());
    let react_count = catalog.react_symbol_count() as i64;
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO catalog_snapshots
         (version, source, sha256, mana_count, mtg_font_count, react_count, raw_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            version,
            source,
            sha,
            catalog.mana.len() as i64,
            catalog.mtg_font.len() as i64,
            react_count,
            raw
        ],
    )?;
    let id = tx.last_insert_rowid();
    rebuild_catalog_tables(&tx, &catalog)?;
    tx.commit()?;
    record_provenance(data_dir, source, &sha, raw.len())?;
    Ok(json!({
        "object": "catalog_snapshot",
        "imported": true,
        "snapshot_id": id,
        "version": version,
        "source": source,
        "mana_symbols": catalog.mana.len(),
        "mtg_font_symbols": catalog.mtg_font.len(),
        "react_symbols": catalog.react_symbol_count(),
        "bytes": raw.len(),
        "sha256": sha,
        "active": true
    }))
}

pub fn seed_if_empty(conn: &Connection, data_dir: &Path) -> Result<()> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM catalog_snapshots", [], |r| r.get(0))?;
    if count == 0 {
        insert_snapshot(
            conn,
            data_dir,
            FIXTURE_SYMBOLS,
            "embedded-fixture-1",
            "embedded:fixtures/symbols.json",
        )?;
    }
    Ok(())
}

pub fn snapshots_value(conn: &Connection) -> Result<Value> {
    let active_id = active_snapshot_row(conn)?.map(|s| s.id);
    let mut stmt = conn.prepare(&format!(
        "SELECT {SNAPSHOT_COLS} FROM catalog_snapshots ORDER BY id ASC"
    ))?;
    let rows = stmt.query_map([], snapshot_from_row)?;
    let mut snapshots = Vec::new();
    for row in rows {
        let row = row?;
        let mut v = snapshot_summary(&row);
        v["active"] = json!(active_id == Some(row.id));
        snapshots.push(v);
    }
    Ok(json!({
        "count": snapshots.len(),
        "active_id": active_id,
        "snapshots": snapshots
    }))
}

pub fn provenance_entries(data_dir: &Path) -> Result<Vec<Value>> {
    let path = data_dir.join("provenance.jsonl");
    let mut entries = Vec::new();
    if path.exists() {
        let raw = fs::read_to_string(&path)?;
        for line in raw.lines().filter(|l| !l.trim().is_empty()) {
            if let Ok(v) = serde_json::from_str::<Value>(line) {
                entries.push(v);
            }
        }
    }
    Ok(entries)
}

pub fn provenance_value(data_dir: &Path) -> Result<Value> {
    let entries = provenance_entries(data_dir)?;
    Ok(json!({
        "port": PORT_ID,
        "attribution": ATTRIBUTION,
        "count": entries.len(),
        "entries": entries
    }))
}

pub fn export_state(conn: &Connection) -> Result<Value> {
    let active = active_snapshot_row(conn)?
        .ok_or_else(|| anyhow!("snapshot_not_found: no active catalog snapshot"))?;
    let catalog = parse_catalog(&active.raw_json)?;
    let snapshots = snapshots_value(conn)?;
    Ok(json!({
        "schema": EXPORT_SCHEMA,
        "port": PORT_ID,
        "attribution": ATTRIBUTION,
        "active_snapshot": {
            "id": active.id,
            "version": active.version,
            "source": active.source,
            "sha256": active.sha256,
            "mana_symbols": active.mana_count,
            "mtg_font_symbols": active.mtg_font_count,
            "react_symbols": active.react_count,
            "raw_json": active.raw_json
        },
        "counts": {
            "mana_symbols": catalog.mana.len(),
            "mtg_font_symbols": catalog.mtg_font.len(),
            "react_symbols": catalog.react_symbol_count()
        },
        "snapshots": snapshots["snapshots"]
    }))
}

pub fn import_any(
    conn: &Connection,
    data_dir: &Path,
    raw: &str,
    version: &str,
    source: &str,
) -> Result<Value> {
    let trimmed = raw.trim();
    let doc: Value = serde_json::from_str(trimmed)
        .map_err(|e| anyhow!("bad_catalog: invalid JSON: {e}"))?;
    match doc.get("schema").and_then(Value::as_str) {
        Some(EXPORT_SCHEMA) => {
            let active = doc
                .get("active_snapshot")
                .ok_or_else(|| anyhow!("bad_catalog: export document missing active_snapshot"))?;
            let catalog_raw = active
                .get("raw_json")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("bad_catalog: export document missing active_snapshot.raw_json"))?;
            let version = active
                .get("version")
                .and_then(Value::as_str)
                .unwrap_or(version);
            let summary = insert_snapshot(conn, data_dir, catalog_raw, version, source)?;
            Ok(json!({
                "object": "state_import",
                "imported": true,
                "kind": "export-snapshot",
                "snapshot_id": summary["snapshot_id"],
                "version": summary["version"],
                "mana_symbols": summary["mana_symbols"],
                "mtg_font_symbols": summary["mtg_font_symbols"],
                "react_symbols": summary["react_symbols"],
                "sha256": summary["sha256"],
                "source": source
            }))
        }
        Some(CATALOG_SCHEMA) => insert_snapshot(conn, data_dir, trimmed, version, source),
        _ => bail!(
            "bad_catalog: expected schema '{CATALOG_SCHEMA}' or '{EXPORT_SCHEMA}'"
        ),
    }
}

// ---------------------------------------------------------------------------
// SQLite query views
// ---------------------------------------------------------------------------

fn validate_source(source: &str) -> Result<()> {
    if source == "mana" || source == "mtg-font" {
        Ok(())
    } else {
        bail!("bad_query: unknown source '{source}' (expected mana or mtg-font)")
    }
}

pub fn symbols_value(
    conn: &Connection,
    source: Option<&str>,
    category: Option<&str>,
    search: Option<&str>,
    limit: Option<usize>,
) -> Result<Value> {
    if let Some(s) = source {
        validate_source(s)?;
    }
    let like = search
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{s}%"));
    let mut stmt = conn.prepare(
        "SELECT source, class, label, category, content, codepoint FROM symbols
         WHERE (?1 IS NULL OR source = ?1)
           AND (?2 IS NULL OR category = ?2)
           AND (?3 IS NULL OR lower(class) LIKE ?3 OR lower(label) LIKE ?3 OR lower(category) LIKE ?3)
         ORDER BY source, class",
    )?;
    let rows = stmt.query_map(params![source, category, like], |row| {
        let source: String = row.get(0)?;
        let class: String = row.get(1)?;
        let label: String = row.get(2)?;
        let category: String = row.get(3)?;
        let content: String = row.get(4)?;
        let codepoint: String = row.get(5)?;
        let prefix = if source == "mana" { "ms" } else { "mi" };
        Ok(json!({
            "source": source,
            "class": class,
            "label": label,
            "category": category,
            "content": content,
            "codepoint": codepoint,
            "css_class": format!("{prefix}-{class}"),
            "svg_url": format!("/svg/{source}/{class}.svg")
        }))
    })?;
    let mut all = Vec::new();
    for row in rows {
        all.push(row?);
    }
    let total = all.len();
    let limited: Vec<Value> = match limit {
        Some(n) => all.into_iter().take(n).collect(),
        None => all,
    };
    Ok(json!({
        "source": source,
        "category": category,
        "search": search,
        "limit": limit,
        "total": total,
        "count": limited.len(),
        "symbols": limited
    }))
}

pub fn symbol_value(conn: &Connection, source: &str, class: &str) -> Result<Value> {
    validate_source(source)?;
    let row = conn
        .query_row(
            "SELECT source, class, label, category, content, codepoint FROM symbols
             WHERE source = ?1 AND class = ?2",
            params![source, class],
            |row| {
                let source: String = row.get(0)?;
                let class: String = row.get(1)?;
                let label: String = row.get(2)?;
                let category: String = row.get(3)?;
                let content: String = row.get(4)?;
                let codepoint: String = row.get(5)?;
                let prefix = if source == "mana" { "ms" } else { "mi" };
                Ok(json!({
                    "object": "symbol",
                    "source": source,
                    "class": class,
                    "label": label,
                    "category": category,
                    "content": content,
                    "codepoint": codepoint,
                    "css_class": format!("{prefix}-{class}"),
                    "css_selector": format!(".{prefix}-{class}::before"),
                    "svg_url": format!("/svg/{source}/{class}.svg")
                }))
            },
        )
        .optional()?;
    row.ok_or_else(|| anyhow!("symbol_not_found: no symbol {source}:{class}"))
}

pub fn categories_value(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare(
        "SELECT source, category, COUNT(*) FROM symbols GROUP BY source, category ORDER BY source, category",
    )?;
    let rows = stmt.query_map([], |row| {
        let source: String = row.get(0)?;
        let category: String = row.get(1)?;
        let count: i64 = row.get(2)?;
        Ok(json!({"source": source, "category": category, "count": count}))
    })?;
    let mut categories = Vec::new();
    for row in rows {
        categories.push(row?);
    }
    Ok(json!({"count": categories.len(), "categories": categories}))
}

pub fn react_value(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare(
        "SELECT group_name, class, label FROM react_symbols ORDER BY group_name, ord",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    let mut categories: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut icons: BTreeMap<String, String> = BTreeMap::new();
    let mut count = 0usize;
    for row in rows {
        let (group, class, label) = row?;
        categories
            .entry(group)
            .or_default()
            .insert(class.clone(), label.clone());
        icons.insert(class, label);
        count += 1;
    }
    Ok(json!({
        "upstream": "Saeris/react-mana",
        "sizes": REACT_SIZES,
        "loyalty_symbols": REACT_LOYALTY_SYMBOLS,
        "count": count,
        "icons": icons,
        "categories": categories
    }))
}

/// Create/open the SQLite store for a data dir and return the connection.
pub fn open_store(data_dir: &Path) -> Result<Connection> {
    let conn = open_db(data_dir, &[("0001_init", MIGRATION_SQL)])?;
    seed_if_empty(&conn, data_dir)?;
    Ok(conn)
}

/// Convenience wrapper used by tests/CLI status.
pub fn status_value(conn: &Connection, data_dir: &Path, ui_assets: usize, routes: usize) -> Result<Value> {
    let snapshot = active_snapshot_row(conn)?
        .ok_or_else(|| anyhow!("snapshot_not_found: no active catalog snapshot"))?;
    let catalog = parse_catalog(&snapshot.raw_json)?;
    let snapshot_count: i64 =
        conn.query_row("SELECT COUNT(*) FROM catalog_snapshots", [], |r| r.get(0))?;
    let hashes: Vec<Value> = fixture_hashes()
        .iter()
        .map(|(name, sha, bytes)| json!({"name": name, "sha256": sha, "bytes": bytes}))
        .collect();
    Ok(json!({
        "port": PORT_ID,
        "version": port_core::VERSION,
        "runtime": "rust-single-binary",
        "node_required": false,
        "sources": catalog.sources,
        "mana_symbols": catalog.mana.len(),
        "mtg_font_symbols": catalog.mtg_font.len(),
        "react_symbols": catalog.react_symbol_count(),
        "react_groups": catalog.react_groups.len(),
        "symbols_total": catalog.mana.len() + catalog.mtg_font.len(),
        "snapshots": snapshot_count,
        "active_snapshot": snapshot_summary(&snapshot),
        "routes": routes,
        "attribution": ATTRIBUTION,
        "fixture_hashes": hashes,
        "ui_assets": ui_assets,
        "shared_ui_assets": port_ui::asset_count(),
        "data_dir": data_dir.display().to_string()
    }))
}

pub fn ensure_dir_writable(data_dir: &Path) -> Result<()> {
    fs::create_dir_all(data_dir).with_context(|| format!("create {}", data_dir.display()))
}

#[cfg(test)]
mod tests;
