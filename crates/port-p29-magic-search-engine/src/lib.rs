//! P29 — clean-room magic-search-engine (mtg.wtf) parity core.
//!
//! Single-binary behavior port of taw/magic-search-engine's card query grammar,
//! card/set/format pages and local card index. No upstream source, Rails code,
//! database or scraped data is copied; the embedded catalogue is an authored
//! clean-room fixture of public Magic facts.

use anyhow::{anyhow, bail, Context, Result};
use port_core::{record_provenance, sha256_hex};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;

pub const PORT_ID: &str = "p29-magic-search-engine";
pub const UPSTREAM_ID: &str = "taw/magic-search-engine";
pub const FIXTURE_SCHEMA: &str = "port-p29-magic-search-engine.fixture.v1";
pub const STATE_SCHEMA: &str = "port-p29-magic-search-engine.state.v1";
pub const FIXTURE_CARDS: &str = include_str!("../fixtures/cards.json");
pub const FIXTURE_EXPECTED_SEARCH: &str = include_str!("../fixtures/expected-search.json");
pub const FIXTURE_EXPECTED_CARD: &str = include_str!("../fixtures/expected-card.json");
pub const MIGRATION_SQL: &str = include_str!("../migrations/0001_init.sql");
pub const FIXTURE_PROVENANCE: &str = "Clean-room hand-authored fixture for the P29 magic-search-engine parity port. Card names and rules facts are public Magic: The Gathering facts; oracle_ids use the p29-fixture-* prefix and prices/artists are synthetic fixture values, not live market or credit data. No upstream source, database, or scraped data is copied.";
pub const ATTRIBUTION: &str = "Clean-room behavior port of taw/magic-search-engine / mtg.wtf (MIT upstream reference; no upstream code or data copied).";
pub const ROUTE_COUNT: usize = 44;

// ---------------------------------------------------------------------------
// Fixture / database model
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SetInfo {
    pub code: String,
    pub name: String,
    pub released_at: String,
    pub set_type: String,
    #[serde(default)]
    pub block: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Ruling {
    pub date: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Printing {
    pub set: String,
    pub collector_number: String,
    pub rarity: String,
    pub artist: String,
    #[serde(default)]
    pub watermark: Option<String>,
    #[serde(default)]
    pub price_usd: Option<String>,
    #[serde(default)]
    pub price_usd_foil: Option<String>,
    #[serde(default)]
    pub price_eur: Option<String>,
    #[serde(default)]
    pub price_tix: Option<String>,
}

impl Printing {
    pub fn prices_value(&self) -> Value {
        json!({
            "usd": self.price_usd,
            "usd_foil": self.price_usd_foil,
            "eur": self.price_eur,
            "tix": self.price_tix
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Card {
    pub oracle_id: String,
    pub name: String,
    pub mana_cost: String,
    pub mana_value: f64,
    #[serde(default)]
    pub colors: Vec<String>,
    #[serde(default)]
    pub color_identity: Vec<String>,
    pub type_line: String,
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
    #[serde(default = "default_layout")]
    pub layout: String,
    #[serde(default)]
    pub power: Option<String>,
    #[serde(default)]
    pub toughness: Option<String>,
    #[serde(default)]
    pub loyalty: Option<String>,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub legalities: BTreeMap<String, String>,
    #[serde(default)]
    pub rulings: Vec<Ruling>,
    #[serde(default)]
    pub printings: Vec<Printing>,
}

fn default_layout() -> String {
    "normal".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FixtureDoc {
    #[serde(default)]
    pub schema: String,
    #[serde(default)]
    pub provenance: String,
    #[serde(default)]
    pub sets: Vec<SetInfo>,
    #[serde(default)]
    pub cards: Vec<Card>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportSummary {
    pub imported: bool,
    pub source: String,
    pub sha256: String,
    pub card_count: usize,
    pub set_count: usize,
    pub version: String,
    pub import_id: i64,
}

pub fn fixture_hashes() -> Vec<(String, String, usize)> {
    [
        ("fixtures/cards.json", FIXTURE_CARDS),
        ("fixtures/expected-search.json", FIXTURE_EXPECTED_SEARCH),
        ("fixtures/expected-card.json", FIXTURE_EXPECTED_CARD),
        ("migrations/0001_init.sql", MIGRATION_SQL),
    ]
    .iter()
    .map(|(name, text)| {
        (
            name.to_string(),
            sha256_hex(text.as_bytes()),
            text.len(),
        )
    })
    .collect()
}

pub fn parse_fixture_json(raw: &str) -> Result<FixtureDoc> {
    let doc: FixtureDoc = serde_json::from_str(raw).context("bad_query: invalid fixture JSON")?;
    if !doc.schema.is_empty() && doc.schema != FIXTURE_SCHEMA {
        bail!(
            "bad_request: expected fixture schema {FIXTURE_SCHEMA}, got {}",
            doc.schema
        );
    }
    validate_fixture(&doc)?;
    Ok(doc)
}

pub fn validate_fixture(doc: &FixtureDoc) -> Result<()> {
    if doc.cards.is_empty() {
        bail!("bad_query: fixture has no cards");
    }
    let mut set_codes: HashSet<String> = HashSet::new();
    for s in &doc.sets {
        let code = s.code.to_lowercase();
        if code.is_empty() || !code.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            bail!("bad_query: invalid set code {}", s.code);
        }
        if !set_codes.insert(code) {
            bail!("bad_query: duplicate set code {}", s.code);
        }
        if s.name.trim().is_empty() || s.released_at.len() < 4 {
            bail!("bad_query: set {} needs name and released_at", s.code);
        }
    }
    let mut oracle_ids: HashSet<String> = HashSet::new();
    let mut printing_keys: HashSet<(String, String)> = HashSet::new();
    for c in &doc.cards {
        if c.oracle_id.trim().is_empty() || c.name.trim().is_empty() {
            bail!("bad_query: card missing oracle_id or name");
        }
        if !oracle_ids.insert(c.oracle_id.clone()) {
            bail!("bad_query: duplicate oracle_id {}", c.oracle_id);
        }
        if !c.mana_value.is_finite() || c.mana_value < 0.0 {
            bail!("bad_query: card {} has invalid mana_value", c.name);
        }
        for col in c.colors.iter().chain(c.color_identity.iter()) {
            let l = col.to_lowercase();
            if !matches!(l.as_str(), "w" | "u" | "b" | "r" | "g") {
                bail!("bad_query: card {} has invalid color {}", c.name, col);
            }
        }
        if c.printings.is_empty() {
            bail!("bad_query: card {} has no printings", c.name);
        }
        for p in &c.printings {
            let sc = p.set.to_lowercase();
            if !set_codes.contains(&sc) {
                bail!("bad_query: card {} references unknown set {}", c.name, p.set);
            }
            if p.collector_number.trim().is_empty() || p.rarity.trim().is_empty() {
                bail!("bad_query: card {} printing needs number and rarity", c.name);
            }
            let key = (sc, p.collector_number.to_lowercase());
            if !printing_keys.insert(key) {
                bail!(
                    "bad_query: duplicate printing {} {}",
                    p.set,
                    p.collector_number
                );
            }
        }
    }
    Ok(())
}

fn insert_fixture(
    conn: &Connection,
    doc: &FixtureDoc,
    source: &str,
    sha256: &str,
    version: &str,
    raw_json: &str,
) -> Result<i64> {
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM printings", [])?;
    tx.execute("DELETE FROM cards", [])?;
    tx.execute("DELETE FROM sets", [])?;
    tx.execute("DELETE FROM cards_fts", [])?;
    for s in &doc.sets {
        tx.execute(
            "INSERT INTO sets(code, name, released_at, set_type, block) VALUES(?1,?2,?3,?4,?5)",
            params![
                s.code.to_lowercase(),
                s.name,
                s.released_at,
                s.set_type,
                s.block
            ],
        )?;
    }
    for c in &doc.cards {
        let name_folded = fold_text(&c.name);
        let card_json = serde_json::to_string(c)?;
        tx.execute(
            "INSERT INTO cards(oracle_id, name, name_folded, mana_cost, mana_value, colors,
                color_identity, type_line, types, supertypes, subtypes, oracle_text, flavor_text,
                layout, power, toughness, loyalty, keywords, legalities_json, rulings_json, card_json)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21)",
            params![
                c.oracle_id,
                c.name,
                name_folded,
                c.mana_cost,
                c.mana_value,
                c.colors.join(","),
                c.color_identity.join(","),
                c.type_line,
                c.types.join(","),
                c.supertypes.join(","),
                c.subtypes.join(","),
                c.oracle_text,
                c.flavor_text,
                c.layout,
                c.power,
                c.toughness,
                c.loyalty,
                c.keywords.join(","),
                serde_json::to_string(&c.legalities)?,
                serde_json::to_string(&c.rulings)?,
                card_json
            ],
        )?;
        for p in &c.printings {
            tx.execute(
                "INSERT INTO printings(oracle_id, set_code, collector_number, rarity, artist,
                    watermark, price_usd, price_usd_foil, price_eur, price_tix)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
                params![
                    c.oracle_id,
                    p.set.to_lowercase(),
                    p.collector_number,
                    p.rarity.to_lowercase(),
                    p.artist,
                    p.watermark,
                    p.price_usd,
                    p.price_usd_foil,
                    p.price_eur,
                    p.price_tix
                ],
            )?;
        }
        tx.execute(
            "INSERT INTO cards_fts(oracle_id, name, type_line, oracle_text, flavor_text)
             VALUES(?1,?2,?3,?4,?5)",
            params![c.oracle_id, c.name, c.type_line, c.oracle_text, c.flavor_text],
        )?;
    }
    tx.execute(
        "INSERT INTO imports(version, source, sha256, card_count, set_count, raw_json)
         VALUES(?1,?2,?3,?4,?5,?6)",
        params![
            version,
            source,
            sha256,
            doc.cards.len() as i64,
            doc.sets.len() as i64,
            raw_json
        ],
    )?;
    let import_id = tx.last_insert_rowid();
    tx.commit()?;
    Ok(import_id)
}

pub fn seed_if_empty(conn: &Connection, data_dir: &std::path::Path) -> Result<bool> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))?;
    if count > 0 {
        return Ok(false);
    }
    let doc = parse_fixture_json(FIXTURE_CARDS)?;
    let sha = sha256_hex(FIXTURE_CARDS.as_bytes());
    insert_fixture(
        conn,
        &doc,
        "fixture:fixtures/cards.json",
        &sha,
        "embedded-fixture",
        FIXTURE_CARDS,
    )?;
    record_provenance(
        data_dir,
        "fixture:fixtures/cards.json",
        &sha,
        FIXTURE_CARDS.len(),
    )?;
    let mig_sha = sha256_hex(MIGRATION_SQL.as_bytes());
    record_provenance(
        data_dir,
        "fixture:migrations/0001_init.sql",
        &mig_sha,
        MIGRATION_SQL.len(),
    )?;
    Ok(true)
}

pub fn import_any(
    conn: &Connection,
    data_dir: &std::path::Path,
    raw: &str,
    source: &str,
    version: Option<&str>,
) -> Result<ImportSummary> {
    let trimmed = raw.trim();
    let value: Value =
        serde_json::from_str(trimmed).map_err(|e| anyhow!("bad_query: invalid JSON: {e}"))?;
    let fixture_value = if value.get("schema").and_then(|v| v.as_str()) == Some(STATE_SCHEMA) {
        value
            .get("fixture")
            .cloned()
            .ok_or_else(|| anyhow!("bad_request: state document missing fixture"))?
    } else if value.get("schema").and_then(|v| v.as_str()) == Some(FIXTURE_SCHEMA)
        || value.get("cards").is_some()
    {
        value
    } else {
        bail!("bad_request: expected {FIXTURE_SCHEMA} or {STATE_SCHEMA} document");
    };
    let normalized = serde_json::to_string(&fixture_value)?;
    let doc = parse_fixture_json(&normalized)?;
    let sha = sha256_hex(raw.as_bytes());
    let version_str = version.unwrap_or("imported-fixture").to_string();
    let import_id = insert_fixture(conn, &doc, source, &sha, &version_str, &normalized)?;
    record_provenance(data_dir, source, &sha, raw.len())?;
    Ok(ImportSummary {
        imported: true,
        source: source.to_string(),
        sha256: sha,
        card_count: doc.cards.len(),
        set_count: doc.sets.len(),
        version: version_str,
        import_id,
    })
}

pub fn load_cards(conn: &Connection) -> Result<Vec<Card>> {
    let mut stmt = conn.prepare("SELECT card_json FROM cards ORDER BY name_folded ASC, oracle_id ASC")?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
    let mut cards = Vec::new();
    for row in rows {
        let raw = row?;
        let card: Card = serde_json::from_str(&raw).context("decode stored card JSON")?;
        cards.push(card);
    }
    Ok(cards)
}

pub fn load_sets(conn: &Connection) -> Result<Vec<SetInfo>> {
    let mut stmt =
        conn.prepare("SELECT code, name, released_at, set_type, block FROM sets ORDER BY released_at DESC, name ASC")?;
    let rows = stmt.query_map([], |row| {
        Ok(SetInfo {
            code: row.get(0)?,
            name: row.get(1)?,
            released_at: row.get(2)?,
            set_type: row.get(3)?,
            block: row.get(4)?,
        })
    })?;
    let mut sets = Vec::new();
    for row in rows {
        sets.push(row?);
    }
    Ok(sets)
}

pub fn sets_map(conn: &Connection) -> Result<HashMap<String, SetInfo>> {
    Ok(load_sets(conn)?
        .into_iter()
        .map(|s| (s.code.clone(), s))
        .collect())
}

fn imports_value(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare(
        "SELECT id, version, source, sha256, card_count, set_count, imported_at
         FROM imports ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(json!({
            "id": row.get::<_, i64>(0)?,
            "version": row.get::<_, String>(1)?,
            "source": row.get::<_, String>(2)?,
            "sha256": row.get::<_, String>(3)?,
            "card_count": row.get::<_, i64>(4)?,
            "set_count": row.get::<_, i64>(5)?,
            "imported_at": row.get::<_, String>(6)?,
        }))
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(json!({"count": out.len(), "imports": out}))
}

pub fn export_state(conn: &Connection) -> Result<Value> {
    let sets = load_sets(conn)?;
    let cards = load_cards(conn)?;
    let fixture = json!({
        "schema": FIXTURE_SCHEMA,
        "provenance": FIXTURE_PROVENANCE,
        "sets": sets,
        "cards": cards
    });
    Ok(json!({
        "schema": STATE_SCHEMA,
        "port": PORT_ID,
        "upstream": UPSTREAM_ID,
        "fixture": fixture,
        "imports": imports_value(conn)?["imports"]
    }))
}

pub fn provenance_value(data_dir: &std::path::Path) -> Value {
    let path = data_dir.join("provenance.jsonl");
    let mut entries = Vec::new();
    if let Ok(text) = std::fs::read_to_string(&path) {
        for line in text.lines() {
            if line.trim().is_empty() {
                continue;
            }
            if let Ok(v) = serde_json::from_str::<Value>(line) {
                entries.push(v);
            }
        }
    }
    json!({
        "path": path.display().to_string(),
        "count": entries.len(),
        "entries": entries
    })
}

pub fn status_value(conn: &Connection, data_dir: &std::path::Path) -> Result<Value> {
    let count = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0);
    let hashes: Vec<Value> = fixture_hashes()
        .iter()
        .map(|(name, sha, bytes)| json!({"name": name, "sha256": sha, "bytes": bytes}))
        .collect();
    let formats = formats_value(conn)?;
    Ok(json!({
        "port": PORT_ID,
        "upstream": UPSTREAM_ID,
        "version": port_core::VERSION,
        "runtime": "rust-single-binary",
        "data_dir": data_dir.display().to_string(),
        "cards": count("SELECT COUNT(*) FROM cards"),
        "printings": count("SELECT COUNT(*) FROM printings"),
        "sets": count("SELECT COUNT(*) FROM sets"),
        "imports": count("SELECT COUNT(*) FROM imports"),
        "fts_rows": count("SELECT COUNT(*) FROM cards_fts"),
        "formats": formats["formats"],
        "routes": ROUTE_COUNT,
        "schema": STATE_SCHEMA,
        "attribution": ATTRIBUTION,
        "fixture_hashes": hashes
    }))
}

// ---------------------------------------------------------------------------
// Text folding
// ---------------------------------------------------------------------------

pub fn fold_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            'æ' | 'Æ' => out.push_str("ae"),
            'œ' | 'Œ' => out.push_str("oe"),
            'ß' => out.push_str("ss"),
            'ø' | 'Ø' => out.push('o'),
            'đ' | 'Đ' | 'ð' | 'Ð' => out.push('d'),
            'þ' | 'Þ' => out.push_str("th"),
            'ł' | 'Ł' => out.push('l'),
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'Á' | 'À' | 'Â' | 'Ä' | 'Ã' | 'Å' => out.push('a'),
            'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => out.push('e'),
            'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => out.push('i'),
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'Ó' | 'Ò' | 'Ô' | 'Ö' | 'Õ' => out.push('o'),
            'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => out.push('u'),
            'ç' | 'Ç' => out.push('c'),
            'ñ' | 'Ñ' => out.push('n'),
            'ý' | 'ÿ' | 'Ý' | 'Ÿ' => out.push('y'),
            other => {
                for lower in other.to_lowercase() {
                    out.push(lower);
                }
            }
        }
    }
    out
}

pub fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

// ---------------------------------------------------------------------------
// Query grammar
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryError {
    pub message: String,
}

impl QueryError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for QueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for QueryError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmp {
    Eq,
    Ne,
    Ge,
    Gt,
    Le,
    Lt,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Term {
    NameContains(String),
    NameExact(String),
    Field {
        key: String,
        cmp: Cmp,
        value: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expr {
    None,
    Pred(Term),
    Not(Box<Expr>),
    And(Vec<Expr>),
    Or(Vec<Expr>),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QueryMeta {
    pub sort: Option<String>,
    pub direction: Option<String>,
    pub unique: Option<String>,
    pub prefer: Option<String>,
    pub view: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    pub text: String,
    pub expr: Expr,
    pub meta: QueryMeta,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Tok {
    Or,
    Not,
    Open,
    Close,
    Term(Term),
}

fn default_cmp_for(key: &str) -> Cmp {
    match key {
        "type" | "color" | "identity" => Cmp::Ge,
        _ => Cmp::Eq,
    }
}

fn normalize_key(raw: &str) -> Option<&'static str> {
    Some(match raw.to_lowercase().as_str() {
        "n" | "name" => "name",
        "t" | "type" => "type",
        "o" | "oracle" => "oracle",
        "fo" | "fulloracle" => "fulloracle",
        "flavor" | "ft" => "flavor",
        "a" | "art" | "artist" => "artist",
        "kw" | "keyword" => "keyword",
        "rulings" => "rulings",
        "e" | "edition" | "s" | "set" => "set",
        "f" | "format" | "legal" => "format",
        "banned" => "banned",
        "restricted" => "restricted",
        "r" | "rarity" => "rarity",
        "c" | "color" => "color",
        "ci" | "id" | "identity" | "ind" | "indicator" => "identity",
        "mv" | "cmc" | "manavalue" => "mv",
        "mana" | "mana_cost" => "mana",
        "pow" | "power" | "p" => "pow",
        "tou" | "toughness" => "tou",
        "pt" | "powtou" => "pt",
        "loy" | "loyalty" => "loyalty",
        "defense" | "defence" | "def" => "defense",
        "produces" => "produces",
        "cn" | "number" => "number",
        "w" | "wm" | "watermark" => "watermark",
        "year" => "year",
        "prints" => "prints",
        "paperprints" => "paperprints",
        "sets" => "sets",
        "is" => "is",
        "any" => "any",
        "layout" => "layout",
        "b" | "block" => "block",
        "cast" => "cast",
        "decklimit" => "decklimit",
        _ => return None,
    })
}

fn is_meta_key(key: &str) -> bool {
    matches!(
        key,
        "sort" | "direction" | "unique" | "prefer" | "view" | "random_seed" | "seed"
    )
}

fn unquote(value: &str) -> Result<String, QueryError> {
    let v = value.trim();
    if v.starts_with('"') {
        if v.len() >= 2 && v.ends_with('"') {
            return Ok(v[1..v.len() - 1].to_string());
        }
        return Err(QueryError::new("unterminated quote in query"));
    }
    if v.contains('"') {
        return Err(QueryError::new("unexpected quote in query value"));
    }
    Ok(v.to_string())
}

fn lex(input: &str) -> Result<(Vec<Tok>, QueryMeta), QueryError> {
    if input.contains("/**/") {
        return Err(QueryError::new("invalid query"));
    }
    let normalized = input.replace('≥', ">=").replace('≤', "<=");
    let chars: Vec<char> = normalized.chars().collect();
    let mut i = 0usize;
    let mut out: Vec<Tok> = Vec::new();
    let mut meta = QueryMeta::default();
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if ch == ',' {
            out.push(Tok::Or);
            i += 1;
            continue;
        }
        if ch == '(' {
            out.push(Tok::Open);
            i += 1;
            continue;
        }
        if ch == ')' {
            out.push(Tok::Close);
            i += 1;
            continue;
        }
        if ch == '-' {
            // Unary negation at token boundary.
            out.push(Tok::Not);
            i += 1;
            continue;
        }
        if ch == '"' {
            // Standalone quoted phrase: name contains.
            i += 1;
            let mut val = String::new();
            let mut closed = false;
            while i < chars.len() {
                if chars[i] == '"' {
                    closed = true;
                    i += 1;
                    break;
                }
                val.push(chars[i]);
                i += 1;
            }
            if !closed {
                return Err(QueryError::new("unterminated quote in query"));
            }
            out.push(Tok::Term(Term::NameContains(val)));
            continue;
        }
        // Read a token until whitespace/paren outside quotes/braces.
        let start = i;
        let mut in_quote = false;
        let mut brace_depth = 0i32;
        while i < chars.len() {
            let c = chars[i];
            if c == '"' {
                in_quote = !in_quote;
                i += 1;
                continue;
            }
            if in_quote {
                i += 1;
                continue;
            }
            if c == '{' {
                brace_depth += 1;
                i += 1;
                continue;
            }
            if c == '}' {
                brace_depth -= 1;
                if brace_depth < 0 {
                    return Err(QueryError::new("unbalanced braces in query"));
                }
                i += 1;
                continue;
            }
            if brace_depth == 0 && (c.is_whitespace() || c == '(' || c == ')') {
                break;
            }
            if brace_depth == 0 && c == ',' {
                let partial: String = chars[start..i].iter().collect();
                let key_part = partial
                    .split([':', '=', '>', '<', '!'])
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_lowercase();
                let set_list = matches!(key_part.as_str(), "s" | "set" | "e" | "edition");
                if !(set_list && i + 1 < chars.len() && chars[i + 1].is_alphanumeric()) {
                    break;
                }
            }
            i += 1;
        }
        if in_quote {
            return Err(QueryError::new("unterminated quote in query"));
        }
        if brace_depth != 0 {
            return Err(QueryError::new("unbalanced braces in query"));
        }
        let raw: String = chars[start..i].iter().collect();
        let token = raw.trim();
        if token.is_empty() {
            continue;
        }
        if token.eq_ignore_ascii_case("and") {
            continue;
        }
        if token.eq_ignore_ascii_case("or") {
            out.push(Tok::Or);
            continue;
        }
        // Find the first comparison operator.
        let bytes = token.as_bytes();
        let mut op_pos = None;
        let mut op_len = 0usize;
        let mut idx = 0usize;
        while idx < bytes.len() {
            if bytes[idx] == b'&' {
                // names with & handled as bare text
                idx += 1;
                continue;
            }
            if idx + 1 < bytes.len() {
                let two = &token[idx..idx + 2];
                if matches!(two, ">=" | "<=" | "!=") {
                    op_pos = Some(idx);
                    op_len = 2;
                    break;
                }
            }
            let c = bytes[idx] as char;
            if matches!(c, '=' | '>' | '<' | ':') {
                op_pos = Some(idx);
                op_len = 1;
                break;
            }
            idx += 1;
        }
        if let Some(pos) = op_pos {
            let key_raw = token[..pos].trim();
            let op_str = &token[pos..pos + op_len];
            let value_raw = token[pos + op_len..].trim();
            if key_raw.is_empty() {
                return Err(QueryError::new("missing field name before operator"));
            }
            if value_raw.is_empty() {
                return Err(QueryError::new(format!(
                    "missing value for {}",
                    key_raw
                )));
            }
            let key_lower = key_raw.to_lowercase();
            let value = unquote(value_raw)?;
            if value.is_empty() {
                return Err(QueryError::new(format!("empty value for {key_raw}")));
            }
            if is_meta_key(&key_lower) {
                match key_lower.as_str() {
                    "sort" => {
                        let v = value.to_lowercase();
                        check_sort_value(&v)?;
                        meta.sort = Some(v);
                    }
                    "direction" => {
                        let v = value.to_lowercase();
                        if !matches!(v.as_str(), "asc" | "desc") {
                            return Err(QueryError::new("direction must be asc or desc"));
                        }
                        meta.direction = Some(v);
                    }
                    "unique" => meta.unique = Some(value.to_lowercase()),
                    "prefer" => meta.prefer = Some(value.to_lowercase()),
                    "view" => {
                        let v = value.to_lowercase();
                        if !matches!(v.as_str(), "default" | "full" | "images" | "text" | "checklist")
                        {
                            return Err(QueryError::new("unknown view mode"));
                        }
                        meta.view = Some(v);
                    }
                    "random_seed" | "seed" => {
                        meta.sort = meta.sort.or_else(|| Some("random".into()));
                    }
                    _ => {}
                }
                continue;
            }
            let key = normalize_key(&key_lower)
                .ok_or_else(|| QueryError::new(format!("unknown field: {key_raw}")))?;
            let cmp = match op_str {
                "=" => Cmp::Eq,
                "!=" => Cmp::Ne,
                ">=" => Cmp::Ge,
                ">" => Cmp::Gt,
                "<=" => Cmp::Le,
                "<" => Cmp::Lt,
                ":" => default_cmp_for(key),
                _ => return Err(QueryError::new(format!("bad operator: {op_str}"))),
            };
            let term = Term::Field {
                key: key.to_string(),
                cmp,
                value: value.clone(),
            };
            validate_term(&term)?;
            out.push(Tok::Term(term));
        } else {
            if token.starts_with('!') {
                let name = token[1..].trim().trim_matches('"').to_string();
                if name.is_empty() {
                    return Err(QueryError::new("missing card name after !"));
                }
                out.push(Tok::Term(Term::NameExact(name)));
            } else {
                out.push(Tok::Term(Term::NameContains(token.to_string())));
            }
        }
    }
    Ok((out, meta))
}

fn check_sort_value(v: &str) -> Result<(), QueryError> {
    let first = v.split(',').next().unwrap_or("");
    let trimmed = first.trim();
    let stripped = trimmed.strip_prefix('-').unwrap_or(trimmed);
    let allowed = [
        "default",
        "name",
        "mv",
        "cmc",
        "rarity",
        "color",
        "identity",
        "ci",
        "pow",
        "power",
        "tou",
        "toughness",
        "pt",
        "set",
        "released",
        "new",
        "newall",
        "old",
        "oldall",
        "random",
        "rand",
        "year",
    ];
    if !allowed.contains(&stripped) {
        return Err(QueryError::new(format!("unknown sort order: {trimmed}")));
    }
    Ok(())
}

fn validate_term(term: &Term) -> Result<(), QueryError> {
    if let Term::Field { key, cmp, value } = term {
        match key.as_str() {
            "color" | "identity" => validate_color_value(value)?,
            "rarity" => validate_rarity_value(value)?,
            "mv" | "pow" | "tou" | "pt" | "loyalty" | "defense" | "number" | "year"
            | "prints" | "paperprints" | "sets" => {
                if value.trim().is_empty() {
                    return Err(QueryError::new("missing numeric value"));
                }
            }
            "mana" => {
                let _ = mana_tokens(value)?;
            }
            "direction" => {}
            "name" => {
                if *cmp == Cmp::Eq || *cmp == Cmp::Ne {
                    if value.trim().is_empty() {
                        return Err(QueryError::new("missing name value"));
                    }
                }
            }
            "sort" => check_sort_value(value)?,
            _ => {
                if value.trim().is_empty() {
                    return Err(QueryError::new(format!("missing value for {key}")));
                }
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Value parsers and comparisons
// ---------------------------------------------------------------------------

pub fn validate_color_value(value: &str) -> Result<(), QueryError> {
    let v = value.to_lowercase();
    if matches!(v.as_str(), "colorless" | "multicolor" | "multicolored") {
        return Ok(());
    }
    for c in v.chars() {
        if !matches!(c, 'w' | 'u' | 'b' | 'r' | 'g' | 'c') {
            return Err(QueryError::new(format!("invalid color value: {value}")));
        }
    }
    Ok(())
}

fn parse_color_set(value: &str) -> Result<(BTreeSet<char>, Option<&'static str>), QueryError> {
    let v = value.to_lowercase();
    if v == "colorless" {
        return Ok((BTreeSet::new(), Some("colorless")));
    }
    if v == "multicolor" || v == "multicolored" {
        return Ok((BTreeSet::new(), Some("multicolor")));
    }
    let mut set = BTreeSet::new();
    for c in v.chars() {
        match c {
            'w' | 'u' | 'b' | 'r' | 'g' => {
                set.insert(c);
            }
            'c' => {}
            _ => return Err(QueryError::new(format!("invalid color value: {value}"))),
        }
    }
    Ok((set, None))
}

fn colors_from_vec(v: &[String]) -> BTreeSet<char> {
    v.iter()
        .filter_map(|s| s.chars().next())
        .map(|c| c.to_ascii_lowercase())
        .filter(|c| matches!(c, 'w' | 'u' | 'b' | 'r' | 'g'))
        .collect()
}

fn cmp_sets(card: &BTreeSet<char>, query: &BTreeSet<char>, special: Option<&str>, cmp: Cmp) -> bool {
    if let Some(sp) = special {
        match sp {
            "colorless" => return card.is_empty(),
            "multicolor" => return card.len() >= 2,
            _ => {}
        }
    }
    match cmp {
        Cmp::Eq => card == query,
        Cmp::Ne => card != query,
        Cmp::Ge => card.is_superset(query),
        Cmp::Gt => card.is_superset(query) && card != query,
        Cmp::Le => card.is_subset(query),
        Cmp::Lt => card.is_subset(query) && card != query,
    }
}

fn rarity_rank(r: &str) -> Option<i32> {
    Some(match r.to_lowercase().as_str() {
        "common" => 1,
        "uncommon" => 2,
        "rare" => 3,
        "mythic" | "mythic rare" => 4,
        "special" => 5,
        "bonus" => 6,
        _ => return None,
    })
}

fn validate_rarity_value(value: &str) -> Result<(), QueryError> {
    if rarity_rank(value).is_none() {
        return Err(QueryError::new(format!("unknown rarity: {value}")));
    }
    Ok(())
}

fn cmp_ord(ord: std::cmp::Ordering, cmp: Cmp) -> bool {
    use std::cmp::Ordering::*;
    match cmp {
        Cmp::Eq => ord == Equal,
        Cmp::Ne => ord != Equal,
        Cmp::Ge => ord != Less,
        Cmp::Gt => ord == Greater,
        Cmp::Le => ord != Greater,
        Cmp::Lt => ord == Less,
    }
}

fn cmp_i64(a: i64, b: i64, cmp: Cmp) -> bool {
    cmp_ord(a.cmp(&b), cmp)
}

fn cmp_f64(a: f64, b: f64, cmp: Cmp) -> bool {
    cmp_ord(a.total_cmp(&b), cmp)
}

pub fn mana_tokens(s: &str) -> Result<Vec<String>, QueryError> {
    let t = s.trim().to_lowercase();
    if t.is_empty() {
        return Ok(Vec::new());
    }
    let chars: Vec<char> = t.chars().collect();
    let mut out = Vec::new();
    if t.contains('{') {
        let mut i = 0;
        while i < chars.len() {
            if chars[i] == '{' {
                let mut j = i + 1;
                let mut sym = String::new();
                let mut found = false;
                while j < chars.len() {
                    if chars[j] == '}' {
                        found = true;
                        break;
                    }
                    if chars[j] == '{' {
                        return Err(QueryError::new("nested braces in mana cost"));
                    }
                    sym.push(chars[j]);
                    j += 1;
                }
                if !found {
                    return Err(QueryError::new("unbalanced braces in mana cost"));
                }
                let sym = sym.trim().to_string();
                if !sym.is_empty() {
                    out.push(sym);
                }
                i = j + 1;
            } else {
                if chars[i] == '{' || chars[i] == '}' {
                    return Err(QueryError::new("unbalanced braces in mana cost"));
                }
                i += 1;
            }
        }
    } else {
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c.is_ascii_digit() {
                let mut num = String::new();
                while i < chars.len() && chars[i].is_ascii_digit() {
                    num.push(chars[i]);
                    i += 1;
                }
                out.push(num);
            } else if c.is_ascii_alphabetic() {
                if i + 2 < chars.len() && chars[i + 1] == '/' && chars[i + 2].is_ascii_alphanumeric()
                {
                    let mut sym = String::new();
                    sym.push(c);
                    sym.push('/');
                    sym.push(chars[i + 2]);
                    out.push(sym);
                    i += 3;
                } else {
                    out.push(c.to_string());
                    i += 1;
                }
            } else if c == '/' {
                return Err(QueryError::new("invalid mana symbol"));
            } else {
                i += 1;
            }
        }
    }
    Ok(out)
}

fn mana_cost_tokens(cost: &str) -> Vec<String> {
    mana_tokens(cost).unwrap_or_default()
}

fn sorted_tokens(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

fn is_wildcard_token(t: &str) -> bool {
    matches!(t, "m" | "n" | "o")
}

fn mana_subset(cost: &[String], query: &[String]) -> bool {
    let mut remaining: Vec<String> = cost.to_vec();
    for q in query {
        let pos = if is_wildcard_token(q) {
            remaining.iter().position(|c| {
                matches!(
                    c.as_str(),
                    "w" | "u" | "b" | "r" | "g" | "b/g" | "g/u" | "u/r" | "r/w" | "w/b"
                )
            })
        } else {
            remaining.iter().position(|c| c == q)
        };
        match pos {
            Some(idx) => {
                remaining.remove(idx);
            }
            None => return false,
        }
    }
    true
}

fn mana_equal(cost: &[String], query: &[String]) -> bool {
    if query.iter().any(|q| is_wildcard_token(q)) {
        // Basic wildcard support: colored-only cost with same size, and if
        // multiple distinct wildcards, require distinct colors for n/o tokens.
        let colored: Vec<&String> = cost
            .iter()
            .filter(|c| {
                matches!(
                    c.as_str(),
                    "w" | "u" | "b" | "r" | "g"
                )
            })
            .collect();
        if colored.len() != cost.len() || colored.len() != query.len() {
            return false;
        }
        let mut colors: Vec<char> = colored.iter().filter_map(|s| s.chars().next()).collect();
        colors.sort_unstable();
        if query.iter().all(|q| q == "m") {
            // {m} = one colored mana of any color; {m}{m} = two of the same color.
            return colors.windows(2).all(|w| w[0] == w[1]);
        }
        if query.iter().any(|q| q == "n" || q == "o") {
            // Distinct colors required by n/o.
            let unique: BTreeSet<char> = colors.iter().copied().collect();
            return unique.len() == colors.len();
        }
        true
    } else {
        sorted_tokens(cost.to_vec()) == sorted_tokens(query.to_vec())
    }
}

fn mana_matches(card: &Card, cmp: Cmp, value: &str) -> bool {
    let q = match mana_tokens(value) {
        Ok(q) => q,
        Err(_) => return false,
    };
    let cost = mana_cost_tokens(&card.mana_cost);
    if q.is_empty() {
        // mana={} / mana!={}
        return match cmp {
            Cmp::Eq => cost.is_empty(),
            Cmp::Ne => !cost.is_empty(),
            _ => false,
        };
    }
    // Numeric comparisons use mana value when the query is a bare number and
    // the comparison is not equality with a single symbol.
    if q.len() == 1 && q[0].chars().all(|c| c.is_ascii_digit()) && cmp != Cmp::Eq {
        let n: f64 = q[0].parse().unwrap_or(-1.0);
        return cmp_f64(card.mana_value, n, cmp);
    }
    match cmp {
        Cmp::Eq => mana_equal(&cost, &q),
        Cmp::Ne => !mana_equal(&cost, &q),
        Cmp::Ge => mana_subset(&cost, &q),
        Cmp::Gt => mana_subset(&cost, &q) && !mana_equal(&cost, &q),
        Cmp::Le => mana_subset(&q, &cost),
        Cmp::Lt => mana_subset(&q, &cost) && !mana_equal(&cost, &q),
    }
}

fn parse_number(s: &str) -> Option<f64> {
    s.trim().trim_start_matches('+').parse::<f64>().ok()
}

fn compare_numeric_or_star(card_val: Option<&str>, query: &str, cmp: Cmp) -> bool {
    let cv = match card_val {
        Some(v) if !v.trim().is_empty() => v.trim(),
        _ => return false,
    };
    let q = query.trim();
    if q == "*" {
        return cv.contains('*');
    }
    if q.starts_with('*') || q.contains('*') {
        if let (Some(cn), Some(qn)) = (parse_number(cv), parse_number(q)) {
            return cmp_f64(cn, qn, cmp);
        }
        return match cmp {
            Cmp::Eq => cv.eq_ignore_ascii_case(q),
            Cmp::Ne => !cv.eq_ignore_ascii_case(q),
            _ => false,
        };
    }
    if let (Some(cn), Some(qn)) = (parse_number(cv), parse_number(q)) {
        return cmp_f64(cn, qn, cmp);
    }
    match cmp {
        Cmp::Eq => cv.eq_ignore_ascii_case(q),
        Cmp::Ne => !cv.eq_ignore_ascii_case(q),
        _ => false,
    }
}

fn derived_power(card: &Card) -> Option<f64> {
    card.power.as_deref().and_then(parse_number)
}
fn derived_toughness(card: &Card) -> Option<f64> {
    card.toughness.as_deref().and_then(parse_number)
}

fn resolve_attr_number(card: &Card, token: &str) -> Option<f64> {
    match token {
        "mv" | "cmc" | "manavalue" => Some(card.mana_value),
        "pow" | "power" => derived_power(card),
        "tou" | "toughness" => derived_toughness(card),
        "loy" | "loyalty" => card.loyalty.as_deref().and_then(parse_number),
        "pt" | "powtou" => match (derived_power(card), derived_toughness(card)) {
            (Some(p), Some(t)) => Some(p + t),
            _ => None,
        },
        _ => None,
    }
}

fn compare_attr_field(card: &Card, field: &str, query: &str, cmp: Cmp) -> bool {
    let card_val: Option<&str> = match field {
        "pow" => card.power.as_deref(),
        "tou" => card.toughness.as_deref(),
        "loyalty" => card.loyalty.as_deref(),
        "defense" => None,
        "pt" => {
            return match (derived_power(card), derived_toughness(card)) {
                (Some(p), Some(t)) => {
                    if let Some(q) = parse_number(query) {
                        cmp_f64(p + t, q, cmp)
                    } else {
                        // compare string "p/t"-ish only for exact
                        let combined = format!("{}+{}", card.power.as_deref().unwrap_or(""), card.toughness.as_deref().unwrap_or(""));
                        match cmp {
                            Cmp::Eq => combined.eq_ignore_ascii_case(query),
                            Cmp::Ne => !combined.eq_ignore_ascii_case(query),
                            _ => false,
                        }
                    }
                }
                _ => false,
            };
        }
        _ => None,
    };
    let q_lower = query.trim().to_lowercase();
    // Cross-attribute comparison: pow>tou, tou=mv, etc.
    if let Some(right) = resolve_attr_number(card, &q_lower) {
        let left = match field {
            "pow" => derived_power(card),
            "tou" => derived_toughness(card),
            "loyalty" => card.loyalty.as_deref().and_then(parse_number),
            _ => None,
        };
        if let Some(l) = left {
            return cmp_f64(l, right, cmp);
        }
    }
    if field == "defense" {
        return false;
    }
    compare_numeric_or_star(card_val, query, cmp)
}

fn format_norm(s: &str) -> String {
    s.trim()
        .to_lowercase()
        .replace('-', "_")
        .replace(' ', "_")
}

fn name_match_exact(card: &Card, query: &str) -> bool {
    let q = fold_text(query.trim());
    let full = fold_text(&card.name);
    if full == q {
        return true;
    }
    // Multipart exact match: "Delver of Secrets // Insectile Aberration" or
    // "Alive // Well" where both part names match in any order.
    let parts: Vec<String> = q
        .split("//")
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() >= 2 {
        let card_parts: Vec<String> = card
            .name
            .split("//")
            .map(|p| fold_text(p.trim()))
            .collect();
        if card_parts.len() == parts.len()
            && parts.iter().all(|p| card_parts.iter().any(|cp| cp == p))
        {
            return true;
        }
        let swapped: Vec<String> = parts.iter().rev().cloned().collect();
        if card_parts.len() == swapped.len()
            && swapped.iter().all(|p| card_parts.iter().any(|cp| cp == p))
        {
            return true;
        }
    }
    false
}

fn oracle_matches(card: &Card, pattern: &str) -> bool {
    let text = fold_text(&card.oracle_text);
    let pat = fold_text(pattern);
    if !pat.contains('~') {
        return text.contains(&pat);
    }
    let name = fold_text(&card.name);
    let short_name = card
        .name
        .split("//")
        .next()
        .unwrap_or(&card.name)
        .split(',')
        .next()
        .unwrap_or(&card.name);
    let short_name = fold_text(short_name.trim());
    let primary = card
        .types
        .iter()
        .find(|t| {
            matches!(
                t.to_lowercase().as_str(),
                "creature" | "land" | "artifact" | "enchantment" | "planeswalker" | "instant" | "sorcery" | "battle"
            )
        })
        .cloned()
        .unwrap_or_else(|| "permanent".to_string())
        .to_lowercase();
    let candidates = [
        name.clone(),
        short_name,
        format!("this {primary}"),
        "this permanent".to_string(),
        "this card".to_string(),
        "it".to_string(),
    ];
    for cand in candidates {
        let replaced = pat.replace('~', &cand);
        if text.contains(&replaced) {
            return true;
        }
    }
    false
}

fn derive_produces(card: &Card) -> BTreeSet<char> {
    let text = card.oracle_text.to_lowercase();
    let mut out = BTreeSet::new();
    if text.contains("mana of any color") || text.contains("mana of any one color") {
        for c in ['w', 'u', 'b', 'r', 'g'] {
            out.insert(c);
        }
    }
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '{' {
            if let Some(end_rel) = chars[i + 1..].iter().position(|&c| c == '}') {
                let end = i + 1 + end_rel;
                let sym: String = chars[i + 1..end].iter().collect();
                let sym = sym.trim().to_lowercase();
                // Only count symbols near an "add" instruction.
                let window_start = i.saturating_sub(40);
                let window: String = chars[window_start..i].iter().collect();
                if window.contains("add") {
                    if sym == "c" {
                        out.insert('c');
                    } else if matches!(sym.as_str(), "w" | "u" | "b" | "r" | "g") {
                        out.insert(sym.chars().next().unwrap());
                    }
                }
                i = end + 1;
                continue;
            }
        }
        i += 1;
    }
    out
}

fn parse_produces_value(value: &str) -> BTreeSet<char> {
    let mut out = BTreeSet::new();
    for c in value.to_lowercase().chars() {
        if matches!(c, 'w' | 'u' | 'b' | 'r' | 'g' | 'c') {
            out.insert(c);
        }
    }
    out
}

fn is_value(card: &Card, value: &str) -> bool {
    let v = value.to_lowercase();
    let types: HashSet<String> = card.types.iter().map(|t| t.to_lowercase()).collect();
    let supertypes: HashSet<String> = card
        .supertypes
        .iter()
        .map(|t| t.to_lowercase())
        .collect();
    let subtypes: HashSet<String> = card
        .subtypes
        .iter()
        .map(|t| t.to_lowercase())
        .collect();
    let oracle_l = card.oracle_text.to_lowercase();
    let layout_l = card.layout.to_lowercase();
    match v.as_str() {
        "permanent" => types
            .iter()
            .any(|t| matches!(t.as_str(), "creature" | "artifact" | "enchantment" | "land" | "planeswalker" | "battle")),
        "spell" => !types.contains("land"),
        "basictype" => subtypes
            .iter()
            .any(|t| matches!(t.as_str(), "plains" | "island" | "swamp" | "mountain" | "forest")),
        "basic" => card.type_line.to_lowercase().contains("basic"),
        "commander" => {
            (types.contains("creature") && supertypes.contains("legendary"))
                || oracle_l.contains("can be your commander")
        }
        "brawler" => {
            (types.contains("creature") || types.contains("planeswalker"))
                && supertypes.contains("legendary")
        }
        "historic" => {
            supertypes.contains("legendary")
                || types.contains("artifact")
                || subtypes.contains("saga")
        }
        "party" => {
            types.contains("creature")
                && subtypes
                    .iter()
                    .any(|s| matches!(s.as_str(), "cleric" | "rogue" | "warrior" | "wizard"))
        }
        "outlaw" => subtypes.iter().any(|s| {
            matches!(
                s.as_str(),
                "assassin" | "mercenary" | "pirate" | "rogue" | "warlock"
            )
        }),
        "vanilla" => types.contains("creature") && card.oracle_text.trim().is_empty(),
        "modal" => {
            layout_l == "modal_dfc"
                || oracle_l.contains("choose one")
                || oracle_l.contains("choose two")
                || oracle_l.contains("\n•")
        }
        "hybrid" => {
            let mc = card.mana_cost.to_lowercase();
            mc.contains('/') && !mc.contains("/p")
        }
        "phyrexian" => {
            let mc = card.mana_cost.to_lowercase();
            mc.contains("/p") || mc.contains("/wp") || mc.contains("/up")
        }
        "split" => layout_l == "split",
        "transform" => layout_l == "transform",
        "dfc" => matches!(layout_l.as_str(), "transform" | "modal_dfc" | "battle"),
        "mdfc" | "modaldfc" => layout_l == "modal_dfc",
        "front" => true,
        "promo" | "reprint" | "reserved" | "digital" | "funny" | "gamechanger" | "oversized"
        | "booster" | "unique" => false,
        other => types.contains(other),
    }
}

fn eval_term(term: &Term, card: &Card, printing: &Printing, ctx: &SearchCtx) -> bool {
    match term {
        Term::NameContains(q) => fold_text(&card.name).contains(&fold_text(q)),
        Term::NameExact(q) => name_match_exact(card, q),
        Term::Field { key, cmp, value } => {
            let v = value.trim();
            match key.as_str() {
                "name" => {
                    let folded_card = fold_text(&card.name);
                    let folded_q = fold_text(v);
                    match cmp {
                        Cmp::Eq => folded_card == folded_q,
                        Cmp::Ne => folded_card != folded_q,
                        Cmp::Ge => folded_card >= folded_q,
                        Cmp::Gt => folded_card > folded_q,
                        Cmp::Le => folded_card <= folded_q,
                        Cmp::Lt => folded_card < folded_q,
                    }
                }
                "type" => {
                    let card_tokens: Vec<String> = card
                        .type_line
                        .split(|c: char| c.is_whitespace() || c == '—' || c == '-' || c == '–')
                        .filter(|s| !s.is_empty())
                        .map(|s| s.to_lowercase())
                        .collect();
                    let q_tokens: Vec<String> = v
                        .split(|c: char| c.is_whitespace())
                        .filter(|s| !s.is_empty())
                        .map(|s| s.to_lowercase())
                        .collect();
                    let q_set: BTreeSet<&String> = q_tokens.iter().collect();
                    let c_set: BTreeSet<&String> = card_tokens.iter().collect();
                    match cmp {
                        Cmp::Eq => c_set == q_set,
                        Cmp::Ne => c_set != q_set,
                        Cmp::Ge => q_set.is_subset(&c_set),
                        Cmp::Gt => q_set.is_subset(&c_set) && c_set != q_set,
                        Cmp::Le => c_set.is_subset(&q_set),
                        Cmp::Lt => c_set.is_subset(&q_set) && c_set != q_set,
                    }
                }
                "oracle" => oracle_matches(card, v),
                "fulloracle" => {
                    if oracle_matches(card, v) {
                        true
                    } else {
                        let full = format!("{}\n{}", card.oracle_text, card.flavor_text);
                        let pat = fold_text(v);
                        fold_text(&full).contains(&pat)
                    }
                }
                "flavor" => fold_text(&card.flavor_text).contains(&fold_text(v)),
                "artist" => fold_text(&printing.artist).contains(&fold_text(v)),
                "keyword" => card
                    .keywords
                    .iter()
                    .any(|k| fold_text(k).contains(&fold_text(v))),
                "rulings" => card
                    .rulings
                    .iter()
                    .any(|r| fold_text(&r.text).contains(&fold_text(v))),
                "set" => {
                    let sets: Vec<String> = v
                        .split(',')
                        .map(|s| s.trim().to_lowercase())
                        .filter(|s| !s.is_empty())
                        .collect();
                    let hit = sets.iter().any(|s| *s == printing.set.to_lowercase());
                    match cmp {
                        Cmp::Ne => !hit,
                        _ => hit,
                    }
                }
                "format" => {
                    let f = format_norm(v);
                    let is_legal = card
                        .legalities
                        .get(&f)
                        .map(|s| s == "legal")
                        .unwrap_or(false);
                    match cmp {
                        Cmp::Ne => !is_legal,
                        _ => is_legal,
                    }
                }
                "banned" => {
                    let f = format_norm(v);
                    let is_banned = card
                        .legalities
                        .get(&f)
                        .map(|s| s == "banned")
                        .unwrap_or(false);
                    match cmp {
                        Cmp::Ne => !is_banned,
                        _ => is_banned,
                    }
                }
                "restricted" => {
                    let f = format_norm(v);
                    let is_restricted = card
                        .legalities
                        .get(&f)
                        .map(|s| s == "restricted")
                        .unwrap_or(false);
                    match cmp {
                        Cmp::Ne => !is_restricted,
                        _ => is_restricted,
                    }
                }
                "rarity" => {
                    let c_rank = rarity_rank(&printing.rarity).unwrap_or(0);
                    let q_rank = rarity_rank(v).unwrap_or(-1);
                    cmp_i64(c_rank as i64, q_rank as i64, *cmp)
                }
                "color" => {
                    let (qs, sp) = match parse_color_set(v) {
                        Ok(x) => x,
                        Err(_) => return false,
                    };
                    cmp_sets(&colors_from_vec(&card.colors), &qs, sp, *cmp)
                }
                "identity" => {
                    let (qs, sp) = match parse_color_set(v) {
                        Ok(x) => x,
                        Err(_) => return false,
                    };
                    cmp_sets(&colors_from_vec(&card.color_identity), &qs, sp, *cmp)
                }
                "mv" => {
                    let ql = v.to_lowercase();
                    if ql == "even" {
                        (card.mana_value.round() as i64) % 2 == 0
                    } else if ql == "odd" {
                        (card.mana_value.round() as i64) % 2 != 0
                    } else if let Some(right) = resolve_attr_number(card, &ql) {
                        cmp_f64(card.mana_value, right, *cmp)
                    } else if let Some(n) = parse_number(&ql) {
                        cmp_f64(card.mana_value, n, *cmp)
                    } else {
                        false
                    }
                }
                "mana" => mana_matches(card, *cmp, v),
                "pow" => compare_attr_field(card, "pow", v, *cmp),
                "tou" => compare_attr_field(card, "tou", v, *cmp),
                "loyalty" => compare_attr_field(card, "loyalty", v, *cmp),
                "defense" => compare_attr_field(card, "defense", v, *cmp),
                "pt" => compare_attr_field(card, "pt", v, *cmp),
                "produces" => {
                    let card_set = derive_produces(card);
                    let q_set = parse_produces_value(v);
                    cmp_sets(&card_set, &q_set, None, *cmp)
                }
                "number" => {
                    if v == "*" {
                        true
                    } else if let (Ok(a), Ok(b)) =
                        (printing.collector_number.parse::<i64>(), v.parse::<i64>())
                    {
                        cmp_i64(a, b, *cmp)
                    } else {
                        let a = printing.collector_number.to_lowercase();
                        let b = v.to_lowercase();
                        cmp_ord(a.cmp(&b), *cmp)
                    }
                }
                "watermark" => {
                    let wm = printing
                        .watermark
                        .as_deref()
                        .unwrap_or("")
                        .to_lowercase();
                    if v == "*" {
                        !wm.is_empty()
                    } else {
                        let hit = wm.contains(&v.to_lowercase());
                        match cmp {
                            Cmp::Ne => !hit,
                            _ => hit,
                        }
                    }
                }
                "year" => {
                    let year = ctx
                        .sets
                        .get(&printing.set.to_lowercase())
                        .and_then(|s| s.released_at.get(0..4))
                        .and_then(|y| y.parse::<i64>().ok());
                    match (year, v.parse::<i64>()) {
                        (Some(a), Ok(b)) => cmp_i64(a, b, *cmp),
                        _ => false,
                    }
                }
                "prints" => cmp_i64(card.printings.len() as i64, v.parse::<i64>().unwrap_or(-1), *cmp),
                "paperprints" => {
                    cmp_i64(card.printings.len() as i64, v.parse::<i64>().unwrap_or(-1), *cmp)
                }
                "sets" => {
                    let unique: HashSet<String> =
                        card.printings.iter().map(|p| p.set.to_lowercase()).collect();
                    cmp_i64(unique.len() as i64, v.parse::<i64>().unwrap_or(-1), *cmp)
                }
                "is" => is_value(card, v),
                "any" => {
                    let pat = fold_text(v);
                    fold_text(&card.name).contains(&pat)
                        || fold_text(&card.type_line).contains(&pat)
                        || fold_text(&card.oracle_text).contains(&pat)
                        || fold_text(&card.flavor_text).contains(&pat)
                }
                "layout" => {
                    let aliases = |s: &str| match s.to_lowercase().as_str() {
                        "mdfc" | "modal-dfc" => "modal_dfc".to_string(),
                        "tdfc" | "dfc" => "transform".to_string(),
                        other => other.to_string(),
                    };
                    let a = aliases(&card.layout);
                    let b = aliases(v);
                    match cmp {
                        Cmp::Ne => a != b,
                        _ => a == b,
                    }
                }
                "block" => ctx
                    .sets
                    .get(&printing.set.to_lowercase())
                    .and_then(|s| s.block.clone())
                    .map(|b| {
                        let hit = fold_text(&b) == fold_text(v);
                        match cmp {
                            Cmp::Ne => !hit,
                            _ => hit,
                        }
                    })
                    .unwrap_or(false),
                "cast" => {
                    // Cards castable with the given basic land colors: every
                    // colored mana symbol in the cost is in the supplied set.
                    let (qs, _) = match parse_color_set(v) {
                        Ok(x) => x,
                        Err(_) => return false,
                    };
                    let cost = mana_cost_tokens(&card.mana_cost);
                    cost.iter().all(|sym| {
                        let first = sym.chars().next().unwrap_or('0');
                        if matches!(first, 'w' | 'u' | 'b' | 'r' | 'g') {
                            qs.contains(&first)
                        } else {
                            true
                        }
                    })
                }
                "decklimit" => {
                    if v.eq_ignore_ascii_case("any") {
                        false
                    } else {
                        cmp_i64(4, v.parse::<i64>().unwrap_or(-1), *cmp)
                    }
                }
                _ => false,
            }
        }
    }
}

fn eval_expr(expr: &Expr, card: &Card, printing: &Printing, ctx: &SearchCtx) -> bool {
    match expr {
        Expr::None => false,
        Expr::Pred(t) => eval_term(t, card, printing, ctx),
        Expr::Not(inner) => !eval_expr(inner, card, printing, ctx),
        Expr::And(items) => items.iter().all(|e| eval_expr(e, card, printing, ctx)),
        Expr::Or(items) => items.iter().any(|e| eval_expr(e, card, printing, ctx)),
    }
}

// Parser
fn parse_or(tokens: &[Tok], pos: &mut usize) -> Result<Expr, QueryError> {
    let mut items = vec![parse_and(tokens, pos)?];
    while matches!(tokens.get(*pos), Some(Tok::Or)) {
        *pos += 1;
        if *pos >= tokens.len() {
            return Err(QueryError::new("missing operand after OR"));
        }
        items.push(parse_and(tokens, pos)?);
    }
    if items.len() == 1 {
        Ok(items.remove(0))
    } else {
        Ok(Expr::Or(items))
    }
}

fn parse_and(tokens: &[Tok], pos: &mut usize) -> Result<Expr, QueryError> {
    let mut items = Vec::new();
    while *pos < tokens.len() {
        match tokens[*pos] {
            Tok::Or | Tok::Close => break,
            _ => items.push(parse_unary(tokens, pos)?),
        }
    }
    if items.is_empty() {
        return Err(QueryError::new("empty expression"));
    }
    if items.len() == 1 {
        Ok(items.remove(0))
    } else {
        Ok(Expr::And(items))
    }
}

fn parse_unary(tokens: &[Tok], pos: &mut usize) -> Result<Expr, QueryError> {
    match tokens.get(*pos) {
        Some(Tok::Not) => {
            *pos += 1;
            if *pos >= tokens.len() {
                return Err(QueryError::new("missing operand after -"));
            }
            Ok(Expr::Not(Box::new(parse_unary(tokens, pos)?)))
        }
        Some(Tok::Open) => {
            *pos += 1;
            if matches!(tokens.get(*pos), Some(Tok::Close)) {
                return Err(QueryError::new("empty parentheses in query"));
            }
            let inner = parse_or(tokens, pos)?;
            match tokens.get(*pos) {
                Some(Tok::Close) => {
                    *pos += 1;
                    Ok(inner)
                }
                _ => Err(QueryError::new("unbalanced parentheses in query")),
            }
        }
        Some(Tok::Close) => Err(QueryError::new("unexpected closing parenthesis")),
        Some(Tok::Or) => Err(QueryError::new("unexpected OR")),
        Some(Tok::Term(t)) => {
            *pos += 1;
            Ok(Expr::Pred(t.clone()))
        }
        None => Err(QueryError::new("unexpected end of query")),
    }
}

pub fn parse_query(input: &str) -> Result<Query, QueryError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(Query {
            text: String::new(),
            expr: Expr::None,
            meta: QueryMeta::default(),
        });
    }
    // Leading ! is the exact-card-name shorthand.
    if let Some(rest) = trimmed.strip_prefix('!') {
        let name = rest.trim().trim_matches('"').to_string();
        if name.is_empty() {
            return Err(QueryError::new("missing card name after !"));
        }
        return Ok(Query {
            text: trimmed.to_string(),
            expr: Expr::Pred(Term::NameExact(name)),
            meta: QueryMeta::default(),
        });
    }
    let (tokens, meta) = lex(trimmed)?;
    if tokens.is_empty() {
        return Ok(Query {
            text: trimmed.to_string(),
            expr: Expr::None,
            meta,
        });
    }
    let mut pos = 0usize;
    let expr = parse_or(&tokens, &mut pos)?;
    if pos != tokens.len() {
        return Err(QueryError::new("unexpected token in query"));
    }
    Ok(Query {
        text: trimmed.to_string(),
        expr,
        meta,
    })
}

// ---------------------------------------------------------------------------
// Search / sorting / pagination
// ---------------------------------------------------------------------------

pub struct SearchCtx {
    pub sets: HashMap<String, SetInfo>,
    pub seed: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    pub card: Card,
    pub printings: Vec<Printing>,
    pub printing: Printing,
}

#[derive(Debug, Clone)]
pub struct SearchOutcome {
    pub query: String,
    pub hits: Vec<SearchHit>,
    pub warnings: Vec<String>,
}

fn select_primary(printings: &[Printing], ctx: &SearchCtx) -> Printing {
    let mut best = printings[0].clone();
    let mut best_key = (
        ctx.sets
            .get(&best.set.to_lowercase())
            .map(|s| s.released_at.clone())
            .unwrap_or_default(),
        best.set.to_lowercase(),
        best.collector_number.clone(),
    );
    for p in printings.iter().skip(1) {
        let key = (
            ctx.sets
                .get(&p.set.to_lowercase())
                .map(|s| s.released_at.clone())
                .unwrap_or_default(),
            p.set.to_lowercase(),
            p.collector_number.clone(),
        );
        if key > best_key {
            best = p.clone();
            best_key = key;
        }
    }
    best
}

fn fnv_hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn sort_key(card: &Card, hit: &SearchHit, sort: &str, ctx: &SearchCtx) -> SortVal {
    match sort {
        "mv" => SortVal::Num(card.mana_value),
        "rarity" => SortVal::Num(rarity_rank(&hit.printing.rarity).unwrap_or(0) as f64),
        "pow" => SortVal::Num(derived_power(card).unwrap_or(-1e9)),
        "tou" => SortVal::Num(derived_toughness(card).unwrap_or(-1e9)),
        "pt" => SortVal::Num(
            derived_power(card).unwrap_or(0.0) + derived_toughness(card).unwrap_or(0.0),
        ),
        "color" => SortVal::Text(
            colors_from_vec(&card.colors)
                .iter()
                .collect::<String>(),
        ),
        "identity" | "ci" => SortVal::Text(
            colors_from_vec(&card.color_identity)
                .iter()
                .collect::<String>(),
        ),
        "set" => SortVal::Text(hit.printing.set.to_lowercase()),
        "year" => {
            let y = ctx
                .sets
                .get(&hit.printing.set.to_lowercase())
                .and_then(|s| s.released_at.get(0..4))
                .and_then(|y| y.parse::<i64>().ok())
                .unwrap_or(0);
            SortVal::Num(y as f64)
        }
        "released" | "new" | "newall" => SortVal::Text(
            ctx.sets
                .get(&hit.printing.set.to_lowercase())
                .map(|s| s.released_at.clone())
                .unwrap_or_default(),
        ),
        "old" | "oldall" => SortVal::Text(
            ctx.sets
                .get(&hit.printing.set.to_lowercase())
                .map(|s| s.released_at.clone())
                .unwrap_or_default(),
        ),
        "random" | "rand" => SortVal::Num(fnv_hash(card.name.as_bytes()) as f64),
        _ => SortVal::Text(fold_text(&card.name)),
    }
}

#[derive(Debug, Clone, PartialEq, PartialOrd)]
enum SortVal {
    Num(f64),
    Text(String),
}

fn sort_order(sort_raw: &str, direction: Option<&str>) -> (String, bool) {
    let first = sort_raw
        .split(',')
        .next()
        .unwrap_or("default")
        .trim()
        .to_lowercase();
    let (name, mut desc) = if let Some(s) = first.strip_prefix('-') {
        (s.to_string(), true)
    } else {
        (first.clone(), false)
    };
    let canonical = match name.as_str() {
        "cmc" => "mv",
        "power" => "pow",
        "toughness" => "tou",
        "powtou" => "pt",
        "rand" => "random",
        "released" => "newall",
        "new" => "new",
        "old" => "old",
        "year" => "year",
        other => other,
    }
    .to_string();
    if canonical == "newall" || canonical == "new" || canonical == "oldall" || canonical == "old" {
        // new sorts newest first; old sorts oldest first.
        if canonical.starts_with("new") {
            desc = !desc;
        }
    }
    if direction == Some("desc") {
        desc = !desc;
    }
    (canonical, desc)
}

pub fn execute_search(conn: &Connection, query: &Query, seed: u64) -> Result<SearchOutcome> {
    let cards = load_cards(conn)?;
    let sets = sets_map(conn)?;
    let ctx = SearchCtx {
        sets: sets.clone(),
        seed,
    };
    let mut hits: Vec<SearchHit> = Vec::new();
    if !matches!(query.expr, Expr::None) {
        for card in cards {
            let matched: Vec<Printing> = card
                .printings
                .iter()
                .filter(|p| eval_expr(&query.expr, &card, p, &ctx))
                .cloned()
                .collect();
            if matched.is_empty() {
                continue;
            }
            let printing = select_primary(&matched, &ctx);
            hits.push(SearchHit {
                card,
                printings: matched,
                printing,
            });
        }
    }
    let (sort, desc) = match &query.meta.sort {
        Some(s) => sort_order(s, query.meta.direction.as_deref()),
        None => {
            let desc = query.meta.direction.as_deref() == Some("desc");
            ("default".to_string(), desc)
        }
    };
    // For random sort seed the hash with the requested seed.
    if sort == "random" {
        let mut keyed: Vec<(u64, SearchHit)> = hits
            .into_iter()
            .map(|h| {
                let mut bytes = h.card.name.as_bytes().to_vec();
                bytes.extend_from_slice(&ctx.seed.to_le_bytes());
                (fnv_hash(&bytes), h)
            })
            .collect();
        keyed.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.card.name.cmp(&b.1.card.name)));
        if desc {
            keyed.reverse();
        }
        hits = keyed.into_iter().map(|(_, h)| h).collect();
    } else {
        hits.sort_by(|a, b| {
            let ka = sort_key(&a.card, a, &sort, &ctx);
            let kb = sort_key(&b.card, b, &sort, &ctx);
            let ord = match (ka, kb) {
                (SortVal::Num(x), SortVal::Num(y)) => x.total_cmp(&y),
                (SortVal::Text(x), SortVal::Text(y)) => x.cmp(&y),
                (SortVal::Num(_), SortVal::Text(_)) => std::cmp::Ordering::Less,
                (SortVal::Text(_), SortVal::Num(_)) => std::cmp::Ordering::Greater,
            };
            let ord = if desc { ord.reverse() } else { ord };
            ord.then_with(|| a.card.name.cmp(&b.card.name))
                .then_with(|| a.card.oracle_id.cmp(&b.card.oracle_id))
        });
    }
    Ok(SearchOutcome {
        query: query.text.clone(),
        hits,
        warnings: Vec::new(),
    })
}

pub fn search_query(
    conn: &Connection,
    query_text: &str,
    seed: u64,
) -> Result<SearchOutcome, QueryError> {
    let query = parse_query(query_text)?;
    execute_search(conn, &query, seed).map_err(|e| QueryError::new(format!("{e:#}")))
}

// ---------------------------------------------------------------------------
// Card / set / format / random / autocomplete / FTS views
// ---------------------------------------------------------------------------

pub fn lookup_printing(
    conn: &Connection,
    set: &str,
    number: &str,
) -> Result<Option<(Card, Printing)>> {
    let set_l = set.trim().to_lowercase();
    let num_l = number.trim().to_lowercase();
    for card in load_cards(conn)? {
        for p in &card.printings {
            if p.set.to_lowercase() == set_l && p.collector_number.to_lowercase() == num_l {
                return Ok(Some((card.clone(), p.clone())));
            }
        }
    }
    Ok(None)
}

pub fn card_path(printing: &Printing) -> String {
    format!("/card/{}/{}", printing.set.to_lowercase(), printing.collector_number)
}

pub fn upstream_card_json(card: &Card, printing: &Printing) -> Value {
    // Build in sorted key order: serde_json's preserve_order feature is unified
    // across the workspace (P45/P46), so insertion order is observable.
    let mut map = serde_json::Map::new();
    map.insert("card_path".into(), json!(card_path(printing)));
    map.insert("image_path".into(), Value::Null);
    map.insert("loyalty".into(), json!(card.loyalty));
    map.insert("mana_cost".into(), json!(card.mana_cost));
    map.insert("name".into(), json!(card.name));
    map.insert("power".into(), json!(card.power));
    map.insert("text".into(), json!(card.oracle_text));
    map.insert("toughness".into(), json!(card.toughness));
    map.insert("typeline".into(), json!(card.type_line));
    Value::Object(map)
}

pub fn card_detail_value(card: &Card, selected: &Printing, sets: &HashMap<String, SetInfo>) -> Value {
    let printings: Vec<Value> = card
        .printings
        .iter()
        .map(|p| {
            let set_info = sets.get(&p.set.to_lowercase());
            json!({
                "set": p.set.to_lowercase(),
                "set_name": set_info.map(|s| s.name.clone()),
                "released_at": set_info.map(|s| s.released_at.clone()),
                "collector_number": p.collector_number,
                "rarity": p.rarity,
                "artist": p.artist,
                "watermark": p.watermark,
                "prices": p.prices_value(),
                "card_path": card_path(p)
            })
        })
        .collect();
    let legality_pairs: Vec<Value> = card
        .legalities
        .iter()
        .map(|(k, v)| json!({"format": k, "status": v}))
        .collect();
    json!({
        "oracle_id": card.oracle_id,
        "name": card.name,
        "mana_cost": card.mana_cost,
        "mana_value": card.mana_value,
        "colors": card.colors,
        "color_identity": card.color_identity,
        "type_line": card.type_line,
        "types": card.types,
        "supertypes": card.supertypes,
        "subtypes": card.subtypes,
        "oracle_text": card.oracle_text,
        "flavor_text": card.flavor_text,
        "layout": card.layout,
        "power": card.power,
        "toughness": card.toughness,
        "loyalty": card.loyalty,
        "keywords": card.keywords,
        "selected": {
            "set": selected.set.to_lowercase(),
            "collector_number": selected.collector_number,
            "rarity": selected.rarity,
            "artist": selected.artist,
            "prices": selected.prices_value(),
            "card_path": card_path(selected)
        },
        "prices": selected.prices_value(),
        "legalities": card.legalities,
        "legality_pairs": legality_pairs,
        "rulings": card.rulings,
        "printings": printings,
        "image_path": Value::Null,
        "card_path": card_path(selected)
    })
}

pub fn sets_value(conn: &Connection) -> Result<Value> {
    let sets = load_sets(conn)?;
    let cards = load_cards(conn)?;
    let mut counts: HashMap<String, i64> = HashMap::new();
    for c in &cards {
        let mut seen: HashSet<String> = HashSet::new();
        for p in &c.printings {
            if seen.insert(p.set.to_lowercase()) {
                *counts.entry(p.set.to_lowercase()).or_insert(0) += 1;
            }
        }
    }
    let out: Vec<Value> = sets
        .iter()
        .map(|s| {
            json!({
                "code": s.code,
                "name": s.name,
                "released_at": s.released_at,
                "set_type": s.set_type,
                "block": s.block,
                "card_count": counts.get(&s.code).copied().unwrap_or(0),
                "path": format!("/set/{}", s.code)
            })
        })
        .collect();
    Ok(json!({"count": out.len(), "sets": out}))
}

pub fn set_detail_value(conn: &Connection, code: &str) -> Result<Option<Value>> {
    let code_l = code.trim().to_lowercase();
    let sets = load_sets(conn)?;
    let Some(set_info) = sets.iter().find(|s| s.code.to_lowercase() == code_l) else {
        return Ok(None);
    };
    let mut entries: Vec<Value> = Vec::new();
    for card in load_cards(conn)? {
        for p in &card.printings {
            if p.set.to_lowercase() != code_l {
                continue;
            }
            entries.push(json!({
                "name": card.name,
                "oracle_id": card.oracle_id,
                "set": p.set.to_lowercase(),
                "collector_number": p.collector_number,
                "rarity": p.rarity,
                "mana_cost": card.mana_cost,
                "mana_value": card.mana_value,
                "type_line": card.type_line,
                "artist": p.artist,
                "prices": p.prices_value(),
                "path": card_path(p)
            }));
        }
    }
    entries.sort_by(|a, b| {
        let na = a["collector_number"].as_str().unwrap_or("");
        let nb = b["collector_number"].as_str().unwrap_or("");
        match (na.parse::<i64>(), nb.parse::<i64>()) {
            (Ok(x), Ok(y)) => x.cmp(&y).then_with(|| na.cmp(nb)),
            _ => na.cmp(nb),
        }
        .then_with(|| {
            a["name"]
                .as_str()
                .unwrap_or("")
                .cmp(b["name"].as_str().unwrap_or(""))
        })
    });
    Ok(Some(json!({
        "code": set_info.code,
        "name": set_info.name,
        "released_at": set_info.released_at,
        "set_type": set_info.set_type,
        "block": set_info.block,
        "path": format!("/set/{}", set_info.code),
        "card_count": entries.len(),
        "cards": entries
    })))
}

fn format_display(id: &str) -> String {
    let names = [
        ("standard", "Standard"),
        ("modern", "Modern"),
        ("pioneer", "Pioneer"),
        ("legacy", "Legacy"),
        ("vintage", "Vintage"),
        ("pauper", "Pauper"),
        ("commander", "Commander"),
        ("brawl", "Brawl"),
        ("standard_brawl", "Standard Brawl"),
        ("historic", "Historic"),
        ("alchemy", "Alchemy"),
        ("timeless", "Timeless"),
        ("duel_commander", "Duel Commander"),
        ("premodern", "Premodern"),
    ];
    names
        .iter()
        .find(|(k, _)| *k == id)
        .map(|(_, v)| (*v).to_string())
        .unwrap_or_else(|| {
            id.split('_')
                .map(|p| {
                    let mut cs = p.chars();
                    match cs.next() {
                        Some(f) => f.to_uppercase().collect::<String>() + cs.as_str(),
                        None => String::new(),
                    }
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
}

fn format_ids(conn: &Connection) -> Result<Vec<String>> {
    let cards = load_cards(conn)?;
    let mut set: BTreeSet<String> = BTreeSet::new();
    for c in &cards {
        for k in c.legalities.keys() {
            set.insert(format_norm(k));
        }
    }
    let preferred = [
        "standard",
        "modern",
        "pioneer",
        "legacy",
        "vintage",
        "pauper",
        "commander",
    ];
    let mut out = Vec::new();
    for p in preferred {
        if set.remove(p) {
            out.push(p.to_string());
        }
    }
    for rest in set {
        out.push(rest);
    }
    Ok(out)
}

pub fn formats_value(conn: &Connection) -> Result<Value> {
    let cards = load_cards(conn)?;
    let ids = format_ids(conn)?;
    let mut out = Vec::new();
    for id in ids {
        let mut legal = 0i64;
        let mut banned = 0i64;
        let mut restricted = 0i64;
        for c in &cards {
            if let Some(status) = c.legalities.get(&id) {
                match status.as_str() {
                    "legal" => legal += 1,
                    "banned" => banned += 1,
                    "restricted" => restricted += 1,
                    _ => {}
                }
            }
        }
        out.push(json!({
            "id": id,
            "name": format_display(&id),
            "legal_count": legal,
            "banned_count": banned,
            "restricted_count": restricted,
            "path": format!("/format/{}", id)
        }));
    }
    Ok(json!({"count": out.len(), "formats": out}))
}

pub fn format_detail_value(conn: &Connection, name: &str) -> Result<Option<Value>> {
    let id = format_norm(name);
    if !format_ids(conn)?.contains(&id) {
        return Ok(None);
    }
    let mut legal = Vec::new();
    let mut banned = Vec::new();
    let mut restricted = Vec::new();
    for card in load_cards(conn)? {
        let Some(status) = card.legalities.get(&id) else {
            continue;
        };
        let printing = select_primary(
            &card.printings,
            &SearchCtx {
                sets: sets_map(conn)?,
                seed: 0,
            },
        );
        let entry = json!({
            "name": card.name,
            "status": status,
            "mana_cost": card.mana_cost,
            "type_line": card.type_line,
            "set": printing.set.to_lowercase(),
            "collector_number": printing.collector_number,
            "rarity": printing.rarity,
            "path": card_path(&printing)
        });
        match status.as_str() {
            "legal" => legal.push(entry),
            "banned" => banned.push(entry),
            "restricted" => restricted.push(entry),
            _ => {}
        }
    }
    Ok(Some(json!({
        "id": id,
        "name": format_display(&id),
        "path": format!("/format/{}", id),
        "legal_count": legal.len(),
        "banned_count": banned.len(),
        "restricted_count": restricted.len(),
        "legal": legal,
        "banned": banned,
        "restricted": restricted
    })))
}

pub fn random_hit(conn: &Connection, seed: u64) -> Result<Option<SearchHit>> {
    let cards = load_cards(conn)?;
    if cards.is_empty() {
        return Ok(None);
    }
    let mut printings: Vec<(usize, usize)> = Vec::new();
    for (ci, c) in cards.iter().enumerate() {
        for pi in 0..c.printings.len() {
            printings.push((ci, pi));
        }
    }
    if printings.is_empty() {
        return Ok(None);
    }
    let h = fnv_hash(&seed.to_le_bytes());
    let idx = (h % printings.len() as u64) as usize;
    let (ci, pi) = printings[idx];
    let card = cards[ci].clone();
    let printing = card.printings[pi].clone();
    Ok(Some(SearchHit {
        printings: vec![printing.clone()],
        card,
        printing,
    }))
}

pub fn random_hit_seeded(conn: &Connection, seed: Option<u64>) -> Result<Option<SearchHit>> {
    let s = seed.unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(1)
    });
    random_hit(conn, s)
}

pub fn autocomplete(conn: &Connection, q: &str, limit: usize) -> Result<Vec<Value>> {
    let folded = fold_text(q.trim());
    if folded.is_empty() {
        return Ok(Vec::new());
    }
    let cards = load_cards(conn)?;
    let sets = sets_map(conn)?;
    let ctx = SearchCtx { sets, seed: 0 };
    let mut names: Vec<(bool, String, Card)> = cards
        .into_iter()
        .filter_map(|c| {
            let nf = fold_text(&c.name);
            if nf.contains(&folded) {
                Some((!nf.starts_with(&folded), c.name.clone(), c))
            } else {
                None
            }
        })
        .collect();
    names.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let out = names
        .into_iter()
        .take(limit)
        .map(|(_, _, c)| {
            let printing = select_primary(&c.printings, &ctx);
            json!({
                "name": c.name,
                "mana_cost": c.mana_cost,
                "type_line": c.type_line,
                "card_path": card_path(&printing)
            })
        })
        .collect();
    Ok(out)
}

pub fn fts_match_query(input: &str) -> Result<String, QueryError> {
    let tokens: Vec<String> = input
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_lowercase())
        .collect();
    if tokens.is_empty() {
        return Err(QueryError::new("fts query is empty"));
    }
    let parts: Vec<String> = tokens
        .iter()
        .map(|t| format!("\"{}\"*", t.replace('"', "\"\"")))
        .collect();
    Ok(parts.join(" "))
}

pub fn fts_search(conn: &Connection, q: &str, limit: usize) -> Result<Vec<Value>, QueryError> {
    let fts_q = fts_match_query(q)?;
    let mut stmt = conn
        .prepare(
            "SELECT c.card_json FROM cards_fts
             JOIN cards c ON c.oracle_id = cards_fts.oracle_id
             WHERE cards_fts MATCH ?1
             ORDER BY c.name_folded ASC LIMIT ?2",
        )
        .map_err(|e| QueryError::new(format!("fts error: {e}")))?;
    let rows = stmt
        .query_map(params![fts_q, limit as i64], |row| row.get::<_, String>(0))
        .map_err(|e| QueryError::new(format!("fts error: {e}")))?;
    let sets = sets_map(conn).map_err(|e| QueryError::new(format!("{e:#}")))?;
    let ctx = SearchCtx { sets, seed: 0 };
    let mut out = Vec::new();
    for row in rows {
        let raw = row.map_err(|e| QueryError::new(format!("fts error: {e}")))?;
        let card: Card =
            serde_json::from_str(&raw).map_err(|e| QueryError::new(format!("bad card: {e}")))?;
        let printing = select_primary(&card.printings, &ctx);
        out.push(upstream_card_json(&card, &printing));
    }
    Ok(out)
}

fn color_label(value: &str) -> String {
    let v = value.trim().to_lowercase();
    match v.as_str() {
        "colorless" => "colorless".into(),
        "multicolor" => "multicolor".into(),
        _ => v
            .chars()
            .filter(|c| "wubrgc".contains(*c))
            .map(|c| c.to_ascii_uppercase())
            .collect(),
    }
}

fn cmp_phrase(cmp: Cmp) -> &'static str {
    match cmp {
        Cmp::Eq => "is equal to",
        Cmp::Ne => "is not equal to",
        Cmp::Ge => "is at least",
        Cmp::Gt => "is greater than",
        Cmp::Le => "is at most",
        Cmp::Lt => "is less than",
    }
}

fn describe_term(term: &Term, negated: bool) -> String {
    match term {
        Term::NameContains(v) => {
            if negated {
                format!("the name does not include \"{v}\"")
            } else {
                format!("the name includes \"{v}\"")
            }
        }
        Term::NameExact(v) => {
            if negated {
                format!("the name is not exactly \"{v}\"")
            } else {
                format!("the name is exactly \"{v}\"")
            }
        }
        Term::Field { key, cmp, value } => {
            let q = format!("\"{value}\"");
            let label = match key.as_str() {
                "type" => "the card types",
                "oracle" => "the Oracle text",
                "fulloracle" => "the Oracle or flavor text",
                "flavor" => "the flavor text",
                "artist" => "the artist",
                "keyword" => "the keywords",
                "rulings" => "the ruling text",
                "any" => "any text",
                "layout" => "the card layout",
                "watermark" => "the watermark",
                "block" => "the set block",
                "produces" => "the mana produced",
                "cast" => "the mana colors it can be cast with",
                _ => "",
            };
            if !label.is_empty() {
                let include = !matches!(cmp, Cmp::Ne);
                let verb = match cmp {
                    Cmp::Gt => "include more than",
                    Cmp::Ne => "don't include",
                    _ => "include",
                };
                return if negated {
                    format!("{label} {} {q}", if include { "don't include" } else { "include" })
                } else {
                    format!("{label} {verb} {q}")
                };
            }
            match key.as_str() {
                "format" => {
                    let f = format_display(value);
                    if negated {
                        format!("the card is not legal in {f}")
                    } else {
                        format!("the card is legal or restricted in {f}")
                    }
                }
                "banned" => {
                    if negated {
                        format!("the card is not banned in {}", format_display(value))
                    } else {
                        format!("the card is banned in {}", format_display(value))
                    }
                }
                "restricted" => {
                    if negated {
                        format!("the card is not restricted in {}", format_display(value))
                    } else {
                        format!("the card is restricted in {}", format_display(value))
                    }
                }
                "color" => {
                    let c = color_label(value);
                    let phrase = match cmp {
                        Cmp::Eq => format!("the colors are exactly {c}"),
                        Cmp::Ne => format!("the colors are not {c}"),
                        _ => format!("the colors include {c}"),
                    };
                    if negated {
                        format!("it is not the case that {phrase}")
                    } else {
                        phrase
                    }
                }
                "identity" => {
                    let c = color_label(value);
                    let phrase = match cmp {
                        Cmp::Eq => format!("the color identity is exactly {c}"),
                        Cmp::Ne => format!("the color identity is not {c}"),
                        _ => format!("the color identity includes {c}"),
                    };
                    if negated {
                        format!("it is not the case that {phrase}")
                    } else {
                        phrase
                    }
                }
                "rarity" => {
                    let r = value.to_lowercase();
                    let phrase = match cmp {
                        Cmp::Ge | Cmp::Gt => format!("the rarity is at least {r}"),
                        Cmp::Eq | Cmp::Ne => format!("the rarity is {}", r),
                        _ => format!("the rarity {} {r}", cmp_phrase(*cmp)),
                    };
                    if negated {
                        format!("it is not the case that {phrase}")
                    } else {
                        phrase
                    }
                }
                "set" => {
                    let phrase = if matches!(cmp, Cmp::Ne) {
                        format!("the set is not {q}")
                    } else {
                        format!("the set is {q}")
                    };
                    if negated {
                        format!("it is not the case that {phrase}")
                    } else {
                        phrase
                    }
                }
                "mv" => {
                    let phrase = format!("the mana value {} {value}", cmp_phrase(*cmp));
                    if negated {
                        format!("it is not the case that {phrase}")
                    } else {
                        phrase
                    }
                }
                "mana" => {
                    let phrase = format!("the mana cost {} {value}", cmp_phrase(*cmp));
                    if negated {
                        format!("it is not the case that {phrase}")
                    } else {
                        phrase
                    }
                }
                "pow" => format!("the power {} {value}", cmp_phrase(*cmp)),
                "tou" => format!("the toughness {} {value}", cmp_phrase(*cmp)),
                "pt" => format!("the power plus toughness {} {value}", cmp_phrase(*cmp)),
                "loyalty" => format!("the loyalty {} {value}", cmp_phrase(*cmp)),
                "defense" => format!("the defense {} {value}", cmp_phrase(*cmp)),
                "year" => format!("the release year {} {value}", cmp_phrase(*cmp)),
                "prints" => format!("the number of printings {} {value}", cmp_phrase(*cmp)),
                "paperprints" => format!(
                    "the number of paper printings {} {value}",
                    cmp_phrase(*cmp)
                ),
                "sets" => format!("the number of distinct sets {} {value}", cmp_phrase(*cmp)),
                "number" => format!("the collector number {} {value}", cmp_phrase(*cmp)),
                "is" => format!("the card is {value}"),
                _ => format!("{key} {} {value}", cmp_phrase(*cmp)),
            }
        }
    }
}

fn describe_expr(expr: &Expr, negated: bool) -> String {
    match expr {
        Expr::None => String::new(),
        Expr::Pred(t) => describe_term(t, negated),
        Expr::Not(inner) => match inner.as_ref() {
            Expr::Pred(t) => describe_term(t, !negated),
            _ => {
                let d = describe_expr(inner, false);
                if negated {
                    d
                } else {
                    format!("it is not the case that {d}")
                }
            }
        },
        Expr::And(items) => {
            let parts: Vec<String> = items
                .iter()
                .map(|e| {
                    let part = describe_expr(e, false);
                    if matches!(e, Expr::Or(_)) {
                        format!("({part})")
                    } else {
                        part
                    }
                })
                .filter(|s| !s.is_empty())
                .collect();
            let joined = parts.join(" and ");
            if negated {
                format!("it is not the case that {joined}")
            } else {
                joined
            }
        }
        Expr::Or(items) => {
            let parts: Vec<String> = items
                .iter()
                .map(|e| {
                    let part = describe_expr(e, false);
                    if matches!(e, Expr::And(_)) {
                        format!("({part})")
                    } else {
                        part
                    }
                })
                .filter(|s| !s.is_empty())
                .collect();
            let joined = parts.join(" or ");
            if negated {
                format!("it is not the case that {joined}")
            } else {
                joined
            }
        }
    }
}

/// Human-readable description of a parsed query, mirroring the original
/// "N cards found where ..." result summary as a clean-room implementation.
pub fn describe_query(expr: &Expr) -> String {
    describe_expr(expr, false)
}

/// URL slug used by `/artist/{slug}` links (lowercase alphanumerics, runs of
/// other characters collapsed to a single underscore).
pub fn artist_slug(name: &str) -> String {
    let mut out = String::new();
    let mut last_sep = false;
    for ch in name.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
            last_sep = false;
        } else if !out.is_empty() && !last_sep {
            out.push('_');
            last_sep = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    out
}

/// One parsed decklist row for the `/deck/visualize` page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeckLine {
    pub quantity: u32,
    pub name: String,
    pub set: Option<String>,
    pub number: Option<String>,
    pub sideboard: bool,
}

/// Parse common plain-text decklist lines such as `4 Lightning Bolt`,
/// `4 Lightning Bolt (2XM) 117`, `1 Lightning Bolt [M10]`, or `2x Forest`,
/// with `Sideboard` / `Deck` section markers.
pub fn parse_decklist(text: &str) -> Vec<DeckLine> {
    let mut out = Vec::new();
    let mut sideboard = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("//") || line.starts_with('#') {
            continue;
        }
        let low = line.trim_end_matches(':').trim().to_lowercase();
        match low.as_str() {
            "sideboard" | "side board" => {
                sideboard = true;
                continue;
            }
            "deck" | "main" | "mainboard" | "main deck" => {
                sideboard = false;
                continue;
            }
            "commander" => {
                sideboard = false;
                continue;
            }
            _ => {}
        }
        let mut rest = line;
        let mut quantity: u32 = 0;
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() {
            if let Ok(n) = digits.parse::<u32>() {
                quantity = n;
            }
            rest = &rest[digits.len()..];
            rest = rest.trim_start();
            if let Some(stripped) = rest.strip_prefix('x').or_else(|| rest.strip_prefix('X')) {
                rest = stripped.trim_start();
            }
        }
        let mut name_part = rest.replace("*F*", " ").replace("*E*", " ");
        name_part = name_part.trim().to_string();
        if name_part.is_empty() {
            continue;
        }
        let mut set = None;
        let mut number = None;
        if let Some(open_idx) = name_part.rfind(|c| c == '(' || c == '[') {
            let close = if name_part.as_bytes()[open_idx] == b'(' { ')' } else { ']' };
            if let Some(close_rel) = name_part[open_idx + 1..].find(close) {
                let close_idx = open_idx + 1 + close_rel;
                let inside = name_part[open_idx + 1..close_idx].trim();
                let tail = name_part[close_idx + 1..].trim();
                let tail_ok = tail.is_empty() || tail.chars().all(|c| c.is_ascii_digit());
                let inside_ok = !inside.is_empty()
                    && !inside.contains(char::is_whitespace)
                    && inside.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
                if tail_ok && inside_ok {
                    set = Some(inside.to_lowercase());
                    if !tail.is_empty() {
                        number = Some(tail.to_string());
                    }
                    name_part = name_part[..open_idx].trim().to_string();
                }
            }
        }
        let name = name_part
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if name.is_empty() {
            continue;
        }
        if quantity == 0 {
            quantity = 1;
        }
        out.push(DeckLine {
            quantity,
            name,
            set,
            number,
            sideboard,
        });
    }
    out
}

#[cfg(test)]
mod tests;
pub fn syntax_help() -> &'static str {
    r#"Search Help
===========

Everything is case-insensitive. Unicode letters such as Æ can be written as Ae.

Name
  channel                 cards with "channel" in the name
  "sword of"              quoted phrase in the name
  name="channel"          exact name
  !channel                everything after ! is an exact card name
  !Alive // Well          multipart cards, parts in any order
  name>"Boros Guildgate"  alphabetical name comparison (>, >=, <, <=, =, !=)

Type
  t:goblin                contains the Goblin type
  t:"goblin warrior"      contains both type words
  t=creature              exactly Creature (no other types/supertypes/subtypes)
  t>"land forest"         Land Forest plus additional type words
  is:permanent            creature/artifact/enchantment/land/planeswalker/battle
  is:spell                non-land card
  is:basictype            Plains/Island/Swamp/Mountain/Forest subtype
  is:commander            legendary creature or "can be your commander"
  is:brawler              legendary creature or planeswalker
  is:historic             legendary, artifact, or Saga
  is:party                Cleric/Rogue/Warrior/Wizard creature
  is:outlaw               Assassin/Mercenary/Pirate/Rogue/Warlock
  is:vanilla              creature with no Oracle text
  is:modal                modal DFC or "Choose one/two" text
  is:hybrid / is:phyrexian
  is:transform / is:split / is:mdfc

Oracle and flavour text
  o:delve                 Oracle text contains "delve"
  o:"draw a card"         quoted Oracle phrase
  o:"~ deals 3 damage"    ~ matches the card name or "this <type>"
  fo:goblin               Oracle text plus flavour text
  flavor:"grizzlies"      flavour text only

Other card fields
  a:"Fixture Artist A"    artist
  kw:flying               keyword
  rulings:planeswalker    ruling text
  s:m10                   set code (s:m10,m11 for a list)
  cn=146                  collector number (comparisons supported)
  r:common                common/uncommon/rare/mythic/special (r>=rare)
  w:izzet                 watermark (w:* for any watermark)
  year>=2010              printing release year
  prints>=2               number of printings
  sets>=2                 number of distinct sets
  b:Innistrad             set block
  layout:transform        card layout

Colours, mana and stats
  c=u                     exactly blue; c:wu contains white and blue
  c:colorless / c:multicolor
  ci:wu                   colour identity contains white and blue
  m:3uu  mana={3}{u}{u}   exact mana cost; mana<=4 compares mana value
  mana>={b/g}             cost includes hybrid symbol
  mana={} / mana!={}      no mana cost / has a mana cost
  mv=3  mv:even  mv:odd   mana value / cmc / manavalue
  pow=2  pow>tou  tou>=2  power/toughness, cross-stat comparisons
  pt>=8                   power + toughness
  loyalty=4               starting loyalty
  produces>=uw            mana produced (wubrgc)
  cast:r                  castable with red mana only

Legality
  f:modern  format:modern legal:modern
  banned:commander  restricted:vintage

Text search
  any:lightning           any text field contains the value

Boolean expressions
  t:goblin AND mv=2       explicit AND (AND is also implied by whitespace)
  t:goblin OR mv=2        OR
  c=u (t:goblin OR t:elf) parentheses
  t:goblin -mv=2          unary negation

Sorting and metadata
  sort:name  sort:-mv  sort:mv  sort:rarity  sort:power  sort:toughness
  sort:set  sort:newall  sort:old  sort:year  sort:random
  direction:desc          reverse the sort
  unique:prints           accepted metadata
  view:checklist          accepted view metadata
"#
}
