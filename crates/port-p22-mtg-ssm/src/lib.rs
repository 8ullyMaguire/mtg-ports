//! P22 — clean-room mtg_ssm (Magic collection Spreadsheet Manager) parity core.
//!
//! Implements the upstream behavior model (Scryfall snapshot filtering, Oracle
//! indexing, legacy count coercion, merge/diff, CSV full/terse and XLSX
//! import/export, collection value summary) with deterministic embedded
//! fixtures and SQLite persistence. No upstream code or data was copied.

use anyhow::{anyhow, bail, Context, Result};
use port_core::{db_path, open_db, record_provenance, sha256_hex};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

mod xlsx;

pub const PORT_ID: &str = "p22-mtg-ssm";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub const FIXTURE_SETS: &str = include_str!("../fixtures/sets.json");
pub const FIXTURE_CARDS: &str = include_str!("../fixtures/cards.jsonl");
pub const FIXTURE_MIGRATIONS: &str = include_str!("../fixtures/migrations.json");
pub const FIXTURE_LEGACY_CSV: &str = include_str!("../fixtures/legacy_collection.csv");
pub const MIGRATION_0001: &str = include_str!("../migrations/0001_init.sql");

pub const CSV_HEADER: [&str; 6] = [
    "set",
    "name",
    "collector_number",
    "scryfall_id",
    "nonfoil",
    "foil",
];

pub const ALL_SETS_SHEET_HEADER: [&str; 13] = [
    "code",
    "name",
    "release",
    "block",
    "type",
    "printed",
    "have",
    "unique",
    "playsets",
    "extras",
    "nonfoil",
    "foil",
    "value",
];

pub const SET_SHEET_HEADER: [&str; 11] = [
    "have",
    "value",
    "name",
    "number",
    "scryfall_id",
    "artist",
    "price",
    "foil_price",
    "nonfoil",
    "foil",
    "others",
];

pub const ALL_CARDS_SHEET_HEADER: [&str; 2] = ["name", "have"];

pub const SET_TYPES: [&str; 23] = [
    "core",
    "expansion",
    "eternal",
    "masters",
    "masterpiece",
    "from_the_vault",
    "spellbook",
    "premium_deck",
    "duel_deck",
    "draft_innovation",
    "treasure_chest",
    "commander",
    "planechase",
    "archenemy",
    "vanguard",
    "funny",
    "starter",
    "box",
    "promo",
    "token",
    "memorabilia",
    "alchemy",
    "arsenal",
];
// `minigame` is the 24th upstream set type; kept separate to avoid miscounting.
pub const SET_TYPES_ALL: [&str; 24] = [
    "core",
    "expansion",
    "eternal",
    "masters",
    "masterpiece",
    "from_the_vault",
    "spellbook",
    "premium_deck",
    "duel_deck",
    "draft_innovation",
    "treasure_chest",
    "commander",
    "planechase",
    "archenemy",
    "vanguard",
    "funny",
    "starter",
    "box",
    "promo",
    "token",
    "memorabilia",
    "alchemy",
    "arsenal",
    "minigame",
];

pub const CARD_LAYOUTS: [&str; 26] = [
    "adventure",
    "art_series",
    "augment",
    "case",
    "class",
    "double_faced_token",
    "double_sided",
    "emblem",
    "flip",
    "front_card",
    "host",
    "leveler",
    "meld",
    "modal_dfc",
    "mutate",
    "normal",
    "planar",
    "prepare",
    "prototype",
    "reversible_card",
    "saga",
    "scheme",
    "split",
    "token",
    "transform",
    "vanguard",
];

pub const DEFAULT_EXCLUDE_SET_TYPES: [&str; 3] = ["token", "memorabilia", "minigame"];
pub const DEFAULT_EXCLUDE_CARD_LAYOUTS: [&str; 4] = [
    "art_series",
    "double_faced_token",
    "emblem",
    "token",
];

pub const STRICT_BASICS: [&str; 5] = ["Plains", "Island", "Swamp", "Mountain", "Forest"];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Prices {
    pub usd: Option<f64>,
    pub usd_foil: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CardSet {
    pub id: String,
    pub code: String,
    pub name: String,
    pub set_type: String,
    pub released_at: Option<String>,
    pub block: Option<String>,
    pub parent_set_code: Option<String>,
    pub card_count: i64,
    pub digital: bool,
    pub raw: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub id: String,
    pub name: String,
    pub set: String,
    pub collector_number: String,
    pub layout: String,
    pub digital: bool,
    pub lang: String,
    pub artist: Option<String>,
    pub prices: Prices,
    pub card_faces: Vec<String>,
    pub multiverse_ids: Vec<i64>,
    pub raw: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Migration {
    pub old_id: String,
    pub strategy: String,
    pub new_id: Option<String>,
    pub raw: Value,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DataSet {
    pub sets: Vec<CardSet>,
    pub cards: Vec<Card>,
    pub migrations: Vec<Migration>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CardCounts {
    pub nonfoil: i64,
    pub foil: i64,
}

impl CardCounts {
    pub fn any(&self) -> bool {
        self.nonfoil != 0 || self.foil != 0
    }
}

pub type CountsMap = BTreeMap<String, CardCounts>;

#[derive(Clone, Debug)]
pub struct FilterOpts {
    pub exclude_set_types: BTreeSet<String>,
    pub exclude_card_layouts: BTreeSet<String>,
    pub include_digital: bool,
    pub include_foreign_only: bool,
    pub separate_promos: bool,
}

impl Default for FilterOpts {
    fn default() -> Self {
        Self {
            exclude_set_types: DEFAULT_EXCLUDE_SET_TYPES.iter().map(|s| s.to_string()).collect(),
            exclude_card_layouts: DEFAULT_EXCLUDE_CARD_LAYOUTS
                .iter()
                .map(|s| s.to_string())
                .collect(),
            include_digital: false,
            include_foreign_only: false,
            separate_promos: false,
        }
    }
}

impl FilterOpts {
    pub fn set_types_from_csv(value: &str) -> Result<BTreeSet<String>> {
        let mut out = BTreeSet::new();
        for raw in value.split(',') {
            let s = raw.trim();
            if !SET_TYPES_ALL.contains(&s) {
                return Err(UsageError(format!(
                    "{s} in {value} is not a valid set_type, please use a comma separated list of values from: {}",
                    SET_TYPES_ALL.join(", ")
                ))
                .into());
            }
            out.insert(s.to_string());
        }
        Ok(out)
    }

    pub fn layouts_from_csv(value: &str) -> Result<BTreeSet<String>> {
        let mut out = BTreeSet::new();
        for raw in value.split(',') {
            let s = raw.trim();
            if !CARD_LAYOUTS.contains(&s) {
                return Err(UsageError(format!(
                    "{s} in {value} is not a valid layout_type, please use a comma separated list of values from: {}",
                    CARD_LAYOUTS.join(", ")
                ))
                .into());
            }
            out.insert(s.to_string());
        }
        Ok(out)
    }
}

#[derive(Debug)]
pub struct UsageError(pub String);

impl std::fmt::Display for UsageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}
impl std::error::Error for UsageError {}

fn parse_price(v: Option<&Value>) -> Option<f64> {
    match v {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

pub fn parse_set_value(v: &Value) -> Result<CardSet> {
    let obj = v.as_object().ok_or_else(|| anyhow!("invalid_set: expected object"))?;
    let req = |key: &str| -> Result<String> {
        obj.get(key)
            .and_then(|x| x.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| anyhow!("invalid_set: missing required string field '{key}'"))
    };
    let id = obj
        .get("id")
        .and_then(|x| x.as_str())
        .map(|s| s.to_string())
        .unwrap_or_default();
    if id.is_empty() {
        bail!("invalid_set: missing required string field 'id'");
    }
    let code = req("code")?;
    let name = req("name")?;
    let set_type = req("set_type")?;
    if !SET_TYPES_ALL.contains(&set_type.as_str()) {
        bail!("invalid_set: unknown set_type '{set_type}'");
    }
    let card_count = obj.get("card_count").and_then(|x| x.as_i64()).unwrap_or(0);
    let digital = obj.get("digital").and_then(|x| x.as_bool()).unwrap_or(false);
    Ok(CardSet {
        id,
        code: code.to_lowercase(),
        name,
        set_type,
        released_at: obj.get("released_at").and_then(|x| x.as_str()).map(|s| s.to_string()),
        block: obj.get("block").and_then(|x| x.as_str()).map(|s| s.to_string()),
        parent_set_code: obj
            .get("parent_set_code")
            .and_then(|x| x.as_str())
            .map(|s| s.to_string()),
        card_count,
        digital,
        raw: v.clone(),
    })
}

pub fn parse_card_value(v: &Value) -> Result<Card> {
    let obj = v.as_object().ok_or_else(|| anyhow!("invalid_card: expected object"))?;
    let req = |key: &str| -> Result<String> {
        obj.get(key)
            .and_then(|x| x.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| anyhow!("invalid_card: missing required string field '{key}'"))
    };
    let id = req("id")?;
    let name = req("name")?;
    let set = req("set")?;
    let collector_number = req("collector_number")?;
    let layout = req("layout")?;
    if !CARD_LAYOUTS.contains(&layout.as_str()) {
        bail!("invalid_card: unknown layout '{layout}'");
    }
    let prices_obj = obj.get("prices").and_then(|p| p.as_object());
    let prices = Prices {
        usd: parse_price(prices_obj.and_then(|p| p.get("usd"))),
        usd_foil: parse_price(prices_obj.and_then(|p| p.get("usd_foil"))),
    };
    let mut card_faces = Vec::new();
    if let Some(faces) = obj.get("card_faces").and_then(|f| f.as_array()) {
        for face in faces {
            if let Some(n) = face.get("name").and_then(|n| n.as_str()) {
                card_faces.push(n.to_string());
            }
        }
    }
    let mut multiverse_ids = Vec::new();
    if let Some(mv) = obj.get("multiverse_ids").and_then(|m| m.as_array()) {
        for x in mv {
            if let Some(n) = x.as_i64() {
                multiverse_ids.push(n);
            }
        }
    }
    Ok(Card {
        id: id.to_lowercase(),
        name,
        set: set.to_lowercase(),
        collector_number,
        layout,
        digital: obj.get("digital").and_then(|x| x.as_bool()).unwrap_or(false),
        lang: obj.get("lang").and_then(|x| x.as_str()).unwrap_or("en").to_string(),
        artist: obj.get("artist").and_then(|x| x.as_str()).map(|s| s.to_string()),
        prices,
        card_faces,
        multiverse_ids,
        raw: v.clone(),
    })
}

pub fn parse_migration_value(v: &Value) -> Result<Migration> {
    let obj = v.as_object().ok_or_else(|| anyhow!("invalid_migration: expected object"))?;
    let old_id = obj
        .get("old_scryfall_id")
        .and_then(|x| x.as_str())
        .ok_or_else(|| anyhow!("invalid_migration: missing required string field 'old_scryfall_id'"))?
        .to_lowercase();
    let strategy = obj
        .get("migration_strategy")
        .and_then(|x| x.as_str())
        .ok_or_else(|| {
            anyhow!("invalid_migration: missing required string field 'migration_strategy'")
        })?
        .to_string();
    if strategy != "merge" && strategy != "delete" {
        bail!("invalid_migration: unknown migration_strategy '{strategy}'");
    }
    let new_id = obj
        .get("new_scryfall_id")
        .and_then(|x| x.as_str())
        .map(|s| s.to_lowercase());
    Ok(Migration {
        old_id,
        strategy,
        new_id,
        raw: v.clone(),
    })
}

fn list_items(v: Value, what: &str) -> Result<Vec<Value>> {
    match v {
        Value::Array(a) => Ok(a),
        Value::Object(mut m) => {
            if let Some(Value::Array(a)) = m.remove("data") {
                Ok(a)
            } else {
                bail!("invalid_{what}: expected a JSON array or list object with 'data'")
            }
        }
        _ => bail!("invalid_{what}: expected a JSON array or list object"),
    }
}

pub fn parse_sets_json(text: &str) -> Result<Vec<CardSet>> {
    let v: Value = serde_json::from_str(text).context("invalid_sets: malformed JSON")?;
    list_items(v, "sets")?
        .iter()
        .map(parse_set_value)
        .collect()
}

pub fn parse_cards_snapshot(bytes: &[u8]) -> Result<Vec<Card>> {
    let text = std::str::from_utf8(bytes).context("invalid_cards: not UTF-8")?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let mut values: Vec<Value> = Vec::new();
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        match v {
            Value::Array(a) => values = a,
            Value::Object(mut m) => {
                if let Some(Value::Array(a)) = m.remove("data") {
                    values = a;
                } else if m.contains_key("id") {
                    values.push(Value::Object(m));
                } else {
                    bail!("invalid_cards: expected card array, list object or JSON Lines");
                }
            }
            _ => bail!("invalid_cards: expected card array, list object or JSON Lines"),
        }
    } else {
        for (i, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let v: Value = serde_json::from_str(line)
                .with_context(|| format!("invalid_cards: bad JSON Lines record at line {}", i + 1))?;
            values.push(v);
        }
    }
    values.iter().map(parse_card_value).collect()
}

pub fn parse_migrations_json(text: &str) -> Result<Vec<Migration>> {
    let v: Value = serde_json::from_str(text).context("invalid_migrations: malformed JSON")?;
    list_items(v, "migrations")?
        .iter()
        .map(parse_migration_value)
        .collect()
}

pub fn parse_snapshot(
    sets_text: Option<&str>,
    cards_bytes: Option<&[u8]>,
    migrations_text: Option<&str>,
) -> Result<DataSet> {
    Ok(DataSet {
        sets: match sets_text {
            Some(s) => parse_sets_json(s)?,
            None => Vec::new(),
        },
        cards: match cards_bytes {
            Some(b) => parse_cards_snapshot(b)?,
            None => Vec::new(),
        },
        migrations: match migrations_text {
            Some(s) => parse_migrations_json(s)?,
            None => Vec::new(),
        },
    })
}

pub type SnnmaKey = (Option<String>, String, Option<String>, Option<i64>, Option<String>);

#[derive(Clone, Debug, Default)]
pub struct Oracle {
    pub sets: Vec<CardSet>,
    pub cards: Vec<Card>,
    pub set_by_code: BTreeMap<String, CardSet>,
    pub id_to_card: HashMap<String, Card>,
    pub name_to_cards: BTreeMap<String, Vec<String>>,
    pub setcode_to_cards: BTreeMap<String, Vec<String>>,
    pub id_to_setindex: HashMap<String, usize>,
    pub snnma_to_id: HashMap<SnnmaKey, BTreeSet<String>>,
    pub migrate_old_to_new: HashMap<String, String>,
}

pub fn collector_number_parts(collector_number: &str) -> (String, i64, String) {
    let (prefix, rest) = if let Some(idx) = collector_number.rfind('-') {
        (collector_number[..=idx].to_string(), &collector_number[idx + 1..])
    } else {
        let n = collector_number
            .chars()
            .take_while(|c| !c.is_ascii_digit())
            .count();
        (collector_number[..n].to_string(), &collector_number[n..])
    };
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    let number = digits.parse::<i64>().unwrap_or(0);
    let suffix = rest[digits.len()..].to_string();
    (prefix, number, suffix)
}

pub fn is_strict_basic(name: &str) -> bool {
    STRICT_BASICS.contains(&name)
}

fn set_sort_key(s: &CardSet) -> (String, String) {
    (
        s.released_at.clone().unwrap_or_else(|| "0000-00-00".to_string()),
        s.code.clone(),
    )
}

fn card_set_sort_key(s: &CardSet) -> (String, String, u8, String) {
    (
        s.released_at.clone().unwrap_or_else(|| "0000-00-00".to_string()),
        s.parent_set_code.clone().unwrap_or_else(|| s.code.clone()),
        if s.parent_set_code.is_none() { 0 } else { 1 },
        s.code.clone(),
    )
}

impl Oracle {
    pub fn build(data: &DataSet) -> Oracle {
        let mut oracle = Oracle::default();
        oracle.sets = data.sets.clone();
        oracle.sets.sort_by_key(set_sort_key);
        oracle.cards = data.cards.clone();
        for s in &data.sets {
            oracle.set_by_code.insert(s.code.clone(), s.clone());
        }
        for c in &data.cards {
            oracle.id_to_card.insert(c.id.clone(), c.clone());
        }
        let mut set_cards: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for s in &data.sets {
            set_cards.entry(s.code.clone()).or_default();
        }
        let mut name_cards: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for c in &data.cards {
            set_cards.entry(c.set.clone()).or_default().push(c.id.clone());
            name_cards.entry(c.name.clone()).or_default().push(c.id.clone());
        }
        for (_, ids) in name_cards.iter_mut() {
            ids.sort_by(|a, b| {
                let ca = &oracle.id_to_card[a];
                let cb = &oracle.id_to_card[b];
                (ca.set.clone(), collector_number_parts(&ca.collector_number))
                    .cmp(&(cb.set.clone(), collector_number_parts(&cb.collector_number)))
            });
        }
        oracle.name_to_cards = name_cards;
        for (_code, ids) in set_cards.iter_mut() {
            ids.sort_by(|a, b| {
                let ca = &oracle.id_to_card[a];
                let cb = &oracle.id_to_card[b];
                collector_number_parts(&ca.collector_number)
                    .cmp(&collector_number_parts(&cb.collector_number))
            });
            for (i, id) in ids.iter().enumerate() {
                oracle.id_to_setindex.insert(id.clone(), i);
            }
        }
        oracle.setcode_to_cards = set_cards;

        // snnma (Set, Name, Number, Multiverse ID, Artist) index.
        for c in &data.cards {
            let mut names_cnums: BTreeSet<(String, Option<String>)> = BTreeSet::new();
            names_cnums.insert((c.name.clone(), Some(c.collector_number.clone())));
            for (i, face) in c.card_faces.iter().enumerate() {
                names_cnums.insert((face.clone(), Some(c.collector_number.clone())));
                let letter = (b'a' + i as u8) as char;
                names_cnums.insert((
                    face.clone(),
                    Some(format!("{}{}", c.collector_number, letter)),
                ));
            }
            let existing: Vec<(String, Option<String>)> = names_cnums.iter().cloned().collect();
            for (n, _) in existing {
                names_cnums.insert((n, None));
            }
            let sets: Vec<Option<String>> = vec![Some(c.set.clone()), None];
            let mut mvids: Vec<Option<i64>> = vec![None];
            for m in &c.multiverse_ids {
                mvids.push(Some(*m));
            }
            let artists: Vec<Option<String>> = vec![c.artist.clone(), None];
            for (name, num) in &names_cnums {
                for set in &sets {
                    for mvid in &mvids {
                        for artist in &artists {
                            oracle
                                .snnma_to_id
                                .entry((
                                    set.clone(),
                                    name.clone(),
                                    num.clone(),
                                    *mvid,
                                    artist.clone(),
                                ))
                                .or_default()
                                .insert(c.id.clone());
                        }
                    }
                }
            }
        }
        for m in &data.migrations {
            if m.strategy == "merge" {
                if let Some(new_id) = &m.new_id {
                    oracle
                        .migrate_old_to_new
                        .insert(m.old_id.clone(), new_id.clone());
                }
            }
        }
        oracle
    }
}

pub fn filter_dataset(data: &DataSet, opts: &FilterOpts) -> DataSet {
    let mut accepted_setcodes: BTreeSet<String> = BTreeSet::new();
    let mut remapped_setcodes: BTreeMap<String, String> = BTreeMap::new();
    for s in &data.sets {
        if opts.exclude_set_types.contains(&s.set_type) {
            continue;
        }
        if !opts.include_digital && s.digital {
            continue;
        }
        if !opts.separate_promos
            && s.set_type == "promo"
            && s.parent_set_code.is_some()
            && s.code == format!("p{}", s.parent_set_code.as_deref().unwrap_or(""))
        {
            if let Some(parent) = &s.parent_set_code {
                remapped_setcodes.insert(s.code.clone(), parent.clone());
            }
            continue;
        }
        accepted_setcodes.insert(s.code.clone());
    }
    let mut accepted_cards: Vec<Card> = Vec::new();
    let mut nonempty_setcodes: BTreeSet<String> = BTreeSet::new();
    for card_loop in &data.cards {
        let mut card = card_loop.clone();
        while let Some(mapped) = remapped_setcodes.get(&card.set) {
            let mut cnum = card.collector_number.clone();
            if !cnum.is_empty() && cnum.chars().all(|c| c.is_ascii_digit()) {
                cnum.push('p');
            }
            card.set = mapped.clone();
            card.collector_number = cnum;
        }
        if !accepted_setcodes.contains(&card.set) {
            continue;
        }
        if opts.exclude_card_layouts.contains(&card.layout) {
            continue;
        }
        if !opts.include_digital && card.digital {
            continue;
        }
        if !opts.include_foreign_only && card.lang != "en" {
            continue;
        }
        nonempty_setcodes.insert(card.set.clone());
        accepted_cards.push(card);
    }
    let mut accepted_sets: Vec<CardSet> = Vec::new();
    for s in &data.sets {
        if accepted_setcodes.contains(&s.code) && nonempty_setcodes.contains(&s.code) {
            let count = accepted_cards.iter().filter(|c| c.set == s.code).count() as i64;
            let mut cloned = s.clone();
            cloned.card_count = count;
            accepted_sets.push(cloned);
        }
    }
    DataSet {
        sets: accepted_sets,
        cards: accepted_cards,
        migrations: data.migrations.clone(),
    }
}

fn other_set_code_aliases(code: &str) -> Vec<String> {
    let table: [(&str, &[&str]); 6] = [
        ("NMS", &["nem"]),
        ("VAN", &["pvan"]),
        ("PC2", &["opc2", "phop"]),
        ("PO2", &["p02"]),
        ("HOP", &["ohop", "phop"]),
        ("DD3_JVC", &["jvc"]),
    ];
    for (k, vals) in table {
        if code == k {
            return vals.iter().map(|s| s.to_string()).collect();
        }
    }
    Vec::new()
}

fn normalize_id(id: &str) -> Result<String> {
    let lower = id.trim().to_lowercase();
    let bytes = lower.as_bytes();
    let ok = bytes.len() == 36
        && bytes.iter().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => *b == b'-',
            _ => b.is_ascii_hexdigit(),
        });
    if !ok {
        bail!("invalid scryfall_id: {id}");
    }
    Ok(lower)
}

pub fn find_scryfall_id(row: &HashMap<String, String>, oracle: &Oracle) -> Result<String> {
    let set_code = row.get("set").cloned().unwrap_or_default();
    let mut set_codes = vec![set_code.clone(), set_code.to_lowercase()];
    if let Some(raw) = row.get("set") {
        set_codes.extend(other_set_code_aliases(raw));
    }
    let name = row.get("name").cloned().unwrap_or_default();
    let collector_number = row
        .get("number")
        .cloned()
        .filter(|s| !s.is_empty());
    let mvid = row
        .get("multiverseid")
        .and_then(|s| s.trim().parse::<i64>().ok())
        .unwrap_or(-1);
    let artist = row
        .get("artist")
        .cloned()
        .filter(|s| !s.is_empty())
        .map(|a| match a.as_str() {
            "William Murai" => "Willian Murai".to_string(),
            "Dave Seeley" => "David Seeley".to_string(),
            _ => a,
        });
    let mut seen = false;
    let mut keys: Vec<SnnmaKey> = Vec::new();
    for set_ in &set_codes {
        let set_opt = Some(set_.clone());
        keys.push((set_opt.clone(), name.clone(), collector_number.clone(), None, None));
        keys.push((set_opt.clone(), name.clone(), None, Some(mvid), None));
        keys.push((set_opt.clone(), name.clone(), None, None, artist.clone()));
        keys.push((set_opt.clone(), name.clone(), None, None, None));
        keys.push((None, name.clone(), None, None, artist.clone()));
    }
    for key in keys {
        if let Some(found) = oracle.snnma_to_id.get(&key) {
            if !found.is_empty() {
                seen = true;
                let mut scryfall_id: Option<String> = None;
                if found.len() == 1 {
                    scryfall_id = found.iter().next().cloned();
                }
                if is_strict_basic(&name) {
                    scryfall_id = found.iter().next().cloned();
                }
                if let Some(id) = scryfall_id {
                    if oracle.id_to_card.contains_key(&id) {
                        return Ok(id);
                    }
                }
            }
        }
    }
    if seen {
        bail!("Could not find scryfall card for row: {row:?}");
    }
    bail!("Could not find scryfall card for row: {row:?}");
}

pub fn extract_counts(row: &HashMap<String, String>) -> Result<CardCounts> {
    let get = |key: &str| -> Result<i64> {
        match row.get(key) {
            None => Ok(0),
            Some(v) if v.trim().is_empty() => Ok(0),
            Some(v) => v
                .trim()
                .parse::<i64>()
                .with_context(|| format!("invalid count for {key}: {v}")),
        }
    };
    let nonfoil = get("nonfoil")? + get("copies")?;
    let foil = get("foil")? + get("foils")?;
    Ok(CardCounts { nonfoil, foil })
}

/// Legacy (pre-scryfall_id) row search trace line printed to stdout before the
/// lookup, mirroring the packaged upstream CLI wording. `number` is `None`
/// when the legacy row has no collector number; the multiverse id defaults to
/// `-1` when absent or non-numeric.
pub fn legacy_search_message(row: &HashMap<String, String>) -> String {
    let set = row.get("set").cloned().unwrap_or_default();
    let name = row.get("name").cloned().unwrap_or_default();
    let number = row
        .get("number")
        .cloned()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "None".to_string());
    let mvid = row
        .get("multiverseid")
        .and_then(|s| s.trim().parse::<i64>().ok())
        .unwrap_or(-1);
    format!("Searching => Set: {set}; Name: {name}; Number: {number}; MVID: {mvid}")
}

/// Legacy row resolution trace line printed after a card id is found.
pub fn legacy_found_message(card: &Card) -> String {
    format!(
        "Found ==> Set: {}; Name: {}; Number: {}; MVIDs: {:?}",
        card.set, card.name, card.collector_number, card.multiverse_ids
    )
}

pub fn coerce_row(
    row: &HashMap<String, String>,
    oracle: &Oracle,
) -> Result<Option<(String, CardCounts)>> {
    let counts = extract_counts(row)?;
    if !counts.any() {
        return Ok(None);
    }
    println!("{}", legacy_search_message(row));
    let id = find_scryfall_id(row, oracle)?;
    if let Some(card) = oracle.id_to_card.get(&id) {
        println!("{}", legacy_found_message(card));
    }
    Ok(Some((id, counts)))
}

pub fn aggregate_card_counts(
    rows: &[HashMap<String, String>],
    oracle: &Oracle,
) -> Result<CountsMap> {
    let mut result: CountsMap = BTreeMap::new();
    for row in rows {
        let (id_raw, counts) = if !row.contains_key("scryfall_id") {
            match coerce_row(row, oracle)? {
                Some(v) => v,
                None => continue,
            }
        } else {
            let raw_id = row.get("scryfall_id").cloned().unwrap_or_default();
            let mut counts = CardCounts::default();
            for (key, target) in [("nonfoil", &mut counts.nonfoil), ("foil", &mut counts.foil)] {
                if let Some(v) = row.get(key) {
                    if !v.trim().is_empty() {
                        *target = v
                            .trim()
                            .parse::<i64>()
                            .with_context(|| format!("invalid count for {key}: {v}"))?;
                    }
                }
            }
            if !counts.any() {
                continue;
            }
            (normalize_id(&raw_id)?, counts)
        };
        let mut id = normalize_id(&id_raw)?;
        while let Some(next) = oracle.migrate_old_to_new.get(&id) {
            id = next.clone();
        }
        if !oracle.id_to_card.contains_key(&id) {
            bail!("Found counts for card={id} not found scryfall data");
        }
        let remove_empty = {
            let entry = result.entry(id.clone()).or_default();
            entry.nonfoil += counts.nonfoil;
            entry.foil += counts.foil;
            !entry.any()
        };
        if remove_empty {
            result.remove(&id);
        }
    }
    Ok(result)
}

pub fn merge_card_counts(a: &CountsMap, b: &CountsMap) -> CountsMap {
    let mut out = a.clone();
    for (id, counts) in b {
        let entry = out.entry(id.clone()).or_default();
        entry.nonfoil += counts.nonfoil;
        entry.foil += counts.foil;
    }
    out.retain(|_, v| v.any());
    out
}

pub fn diff_card_counts(left: &CountsMap, right: &CountsMap) -> CountsMap {
    let mut ids: BTreeSet<String> = left.keys().cloned().collect();
    ids.extend(right.keys().cloned());
    let mut out = CountsMap::new();
    for id in ids {
        let l = left.get(&id).copied().unwrap_or_default();
        let r = right.get(&id).copied().unwrap_or_default();
        let d = CardCounts {
            nonfoil: l.nonfoil - r.nonfoil,
            foil: l.foil - r.foil,
        };
        if d.any() {
            out.insert(id, d);
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialectKind {
    CsvFull,
    CsvTerse,
    Xlsx,
}

pub fn resolve_dialect(extension: &str, mapping: &BTreeMap<String, String>) -> Result<DialectKind> {
    let ext = extension.trim_start_matches('.').to_lowercase();
    let dialect = mapping.get(&ext).cloned().unwrap_or_else(|| ext.clone());
    match (ext.as_str(), dialect.as_str()) {
        ("csv", "csv") => Ok(DialectKind::CsvFull),
        ("csv", "terse") => Ok(DialectKind::CsvTerse),
        ("xlsx", "xlsx") => Ok(DialectKind::Xlsx),
        _ => bail!(
            "File extension: \"{ext}\" dialect: \"{dialect}\" not found in registry"
        ),
    }
}

pub fn dialect_for_path(
    path: &Path,
    mapping: &BTreeMap<String, String>,
) -> Result<DialectKind> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_string();
    resolve_dialect(&ext, mapping)
}

pub fn collection_csv(oracle: &Oracle, counts: &CountsMap, terse: bool) -> String {
    let mut writer = csv::WriterBuilder::new()
        .terminator(csv::Terminator::CRLF)
        .from_writer(Vec::new());
    writer.write_record(CSV_HEADER).expect("write csv header");
    let mut sets: Vec<&CardSet> = oracle.sets.iter().collect();
    sets.sort_by_key(|s| set_sort_key(s));
    for set in sets {
        let ids = oracle.setcode_to_cards.get(&set.code).cloned().unwrap_or_default();
        for id in ids {
            let card = &oracle.id_to_card[&id];
            let cc = counts.get(&id).copied().unwrap_or_default();
            if terse && !cc.any() {
                continue;
            }
            let nonfoil = if cc.nonfoil != 0 { cc.nonfoil.to_string() } else { String::new() };
            let foil = if cc.foil != 0 { cc.foil.to_string() } else { String::new() };
            writer
                .write_record([
                    set.code.to_uppercase(),
                    card.name.clone(),
                    card.collector_number.clone(),
                    card.id.clone(),
                    nonfoil,
                    foil,
                ])
                .expect("write csv record");
        }
    }
    writer.flush().expect("flush csv");
    let bytes = writer.into_inner().expect("finish csv");
    String::from_utf8(bytes).expect("csv utf8")
}

pub fn parse_csv_rows(text: &str) -> Result<Vec<HashMap<String, String>>> {
    let mut reader = csv::ReaderBuilder::new()
        .flexible(true)
        .has_headers(true)
        .from_reader(text.as_bytes());
    let headers: Vec<String> = reader
        .headers()
        .context("invalid_csv: missing header row")?
        .iter()
        .map(|s| s.to_string())
        .collect();
    let mut rows = Vec::new();
    for record in reader.records() {
        let record = record.context("invalid_csv: malformed row")?;
        if record.iter().all(|f| f.trim().is_empty()) {
            continue;
        }
        let mut row = HashMap::new();
        for (i, h) in headers.iter().enumerate() {
            row.insert(h.clone(), record.get(i).unwrap_or("").to_string());
        }
        rows.push(row);
    }
    Ok(rows)
}

pub fn read_csv_collection(text: &str, oracle: &Oracle) -> Result<CountsMap> {
    let rows = parse_csv_rows(text)?;
    aggregate_card_counts(&rows, oracle)
}

pub fn read_xlsx_collection(bytes: &[u8], oracle: &Oracle) -> Result<CountsMap> {
    let sheets = xlsx::read_xlsx(bytes).map_err(|e| anyhow!(e))?;
    let mut rows: Vec<HashMap<String, String>> = Vec::new();
    for sheet in sheets {
        if sheet.name == "All Sets" || sheet.name == "All Cards" {
            continue;
        }
        if sheet.rows.is_empty() {
            continue;
        }
        let headers = &sheet.rows[0];
        for row in sheet.rows.iter().skip(1) {
            if row.iter().all(|c| c.trim().is_empty()) {
                continue;
            }
            let mut map = HashMap::new();
            for (i, header) in headers.iter().enumerate() {
                if header.is_empty() {
                    continue;
                }
                map.insert(header.clone(), row.get(i).cloned().unwrap_or_default());
            }
            map.insert("set".to_string(), sheet.name.clone());
            rows.push(map);
        }
    }
    aggregate_card_counts(&rows, oracle)
}

pub fn serialize_collection(
    kind: DialectKind,
    oracle: &Oracle,
    counts: &CountsMap,
) -> Result<Vec<u8>> {
    match kind {
        DialectKind::CsvFull => Ok(collection_csv(oracle, counts, false).into_bytes()),
        DialectKind::CsvTerse => Ok(collection_csv(oracle, counts, true).into_bytes()),
        DialectKind::Xlsx => Ok(collection_xlsx(oracle, counts)),
    }
}

pub fn read_collection_bytes(
    kind: DialectKind,
    bytes: &[u8],
    oracle: &Oracle,
) -> Result<CountsMap> {
    match kind {
        DialectKind::CsvFull | DialectKind::CsvTerse => {
            let text = std::str::from_utf8(bytes).context("invalid_csv: not UTF-8")?;
            read_csv_collection(text, oracle)
        }
        DialectKind::Xlsx => read_xlsx_collection(bytes, oracle),
    }
}

pub fn read_collection_file(
    path: &Path,
    oracle: &Oracle,
    mapping: &BTreeMap<String, String>,
) -> Result<CountsMap> {
    let kind = dialect_for_path(path, mapping)?;
    let bytes = fs::read(path).with_context(|| format!("read {}", path.display()))?;
    read_collection_bytes(kind, &bytes, oracle)
}

fn create_haverefs(oracle: &Oracle, setcode: &str, cards: &[String]) -> String {
    let setcode = setcode.to_uppercase();
    let mut rownums: Vec<usize> = cards
        .iter()
        .filter_map(|id| oracle.id_to_setindex.get(id).map(|i| i + 2))
        .collect();
    rownums.sort_unstable();
    let mut clusters: Vec<Vec<usize>> = Vec::new();
    let mut current: Vec<usize> = Vec::new();
    for r in rownums {
        if let Some(last) = current.last() {
            if *last + 1 == r {
                current.push(r);
            } else {
                clusters.push(current.clone());
                current = vec![r];
            }
        } else {
            current.push(r);
        }
    }
    if !current.is_empty() {
        clusters.push(current);
    }
    let mut haverefs = Vec::new();
    for cluster in clusters {
        let first = format!("'{}'!A{}", setcode, cluster[0]);
        let last_row = *cluster.last().unwrap();
        if cluster.len() == 1 {
            haverefs.push(first);
        } else {
            haverefs.push(format!("'{}'!A{}:A{}", setcode, cluster[0], last_row));
        }
    }
    if haverefs.len() == 1 && !haverefs[0].contains(':') {
        return haverefs[0].clone();
    }
    format!("SUM({})", haverefs.join(","))
}

fn get_references(oracle: &Oracle, card_name: &str, exclude_sets: &BTreeSet<String>) -> Option<String> {
    if is_strict_basic(card_name) {
        return None;
    }
    let mut set_to_cards: BTreeMap<String, Vec<String>> = BTreeMap::new();
    if let Some(ids) = oracle.name_to_cards.get(card_name) {
        for id in ids {
            let card = &oracle.id_to_card[id];
            if !exclude_sets.contains(&card.set) {
                set_to_cards.entry(card.set.clone()).or_default().push(card.id.clone());
            }
        }
    }
    if set_to_cards.is_empty() {
        return None;
    }
    let mut set_to_haveref: Vec<(String, String)> = Vec::new();
    for (setcode, cards) in &set_to_cards {
        set_to_haveref.push((setcode.clone(), create_haverefs(oracle, setcode, cards)));
    }
    set_to_haveref.sort_by(|a, b| {
        let sa = oracle.set_by_code.get(&a.0);
        let sb = oracle.set_by_code.get(&b.0);
        match (sa, sb) {
            (Some(x), Some(y)) => card_set_sort_key(x).cmp(&card_set_sort_key(y)),
            _ => a.0.cmp(&b.0),
        }
    });
    let references: Vec<String> = set_to_haveref
        .iter()
        .map(|(setcode, haveref)| {
            format!(
                "IF({haveref}>0,\"{}:\"&{haveref},\"\")",
                setcode.to_uppercase()
            )
        })
        .collect();
    if references.is_empty() {
        None
    } else if references.len() == 1 {
        Some(format!("={}", references[0]))
    } else {
        Some(format!(
            "=_xlfn.TEXTJOIN(\", \",1,{})",
            references.join(",")
        ))
    }
}

fn sets_range(setcode: &str, col: &str, row_count: usize) -> String {
    let last = 1 + row_count;
    format!("'{setcode}'!{col}2:{col}{last}")
}

/// Convert an ISO `YYYY-MM-DD` release date into an Excel 1900-system serial
/// number (the epoch offset is 25569 days from 1970-01-01 to 1899-12-30, with
/// the standard Lotus 1-2-3 leap-year adjustment already folded in for dates
/// after 1900-02-28). Returns `None` for empty or malformed dates so callers
/// can preserve the original text instead of inventing a date.
pub fn date_to_excel_serial(date: &str) -> Option<f64> {
    let mut parts = date.split('-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: i64 = parts.next()?.parse().ok()?;
    let d: i64 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&d) || y < 1900 {
        return None;
    }
    // Days from civil date to 1970-01-01 (Howard Hinnant's algorithm, public
    // domain date arithmetic; not taken from upstream code).
    let yy = if m <= 2 { y - 1 } else { y };
    let era = if yy >= 0 { yy } else { yy - 399 } / 400;
    let yoe = yy - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    let serial = days + 25569;
    if serial < 0 {
        return None;
    }
    Some(serial as f64)
}

fn all_sets_columns() -> Vec<xlsx::Column> {
    use xlsx::Column;
    vec![
        Column::width(8.0),
        Column::width(30.0),
        Column::hidden(12.0),
        Column::hidden(22.0),
        Column::hidden(15.0),
        Column::width(7.0),
        Column::width(6.0),
        Column::width(7.0),
        Column::width(8.0),
        Column::width(6.0),
        Column::width(7.0),
        Column::width(5.0),
        Column::styled(10.0, 1),
    ]
}

fn all_cards_columns() -> Vec<xlsx::Column> {
    use xlsx::Column;
    vec![Column::width(28.0), Column::width(48.0)]
}

fn set_sheet_columns() -> Vec<xlsx::Column> {
    use xlsx::Column;
    vec![
        Column::width(5.0),
        Column::styled(9.0, 1),
        Column::width(24.0),
        Column::width(7.0),
        Column::hidden(10.0),
        Column::hidden(20.0),
        Column::hidden_styled(9.0, 1),
        Column::hidden_styled(9.0, 1),
        Column::width(7.0),
        Column::width(6.0),
        Column::width(10.0),
    ]
}

pub fn collection_xlsx(oracle: &Oracle, counts: &CountsMap) -> Vec<u8> {
    use xlsx::{Cell, Sheet};
    let mut sheets: Vec<Sheet> = Vec::new();

    // All Sets
    let mut all_sets: Vec<Vec<Cell>> = Vec::new();
    all_sets.push(ALL_SETS_SHEET_HEADER.iter().map(|s| Cell::Str(s.to_string())).collect());
    let mut totals: Vec<Cell> = vec![Cell::Str("Total".to_string())];
    totals.extend((0..4).map(|_| Cell::Empty));
    for col in ["F", "G", "H", "I", "J", "K", "L", "M"] {
        totals.push(Cell::Formula(format!("=SUM({col}3:{col}65535)")));
    }
    all_sets.push(totals);
    let mut sorted_sets: Vec<&CardSet> = oracle.sets.iter().collect();
    sorted_sets.sort_by_key(|s| card_set_sort_key(s));
    for set in &sorted_sets {
        let setcode = set.code.to_uppercase();
        let card_ids = oracle.setcode_to_cards.get(&set.code).cloned().unwrap_or_default();
        let card_count = card_ids.len();
        let have_range = sets_range(&setcode, "A", card_count);
        let nonfoil_range = sets_range(&setcode, "I", card_count);
        let foil_range = sets_range(&setcode, "J", card_count);
        let value_range = sets_range(&setcode, "B", card_count);
        let release_cell = match &set.released_at {
            Some(text) => match date_to_excel_serial(text) {
                Some(serial) => Cell::StyledNum(serial.to_string(), 2),
                None => Cell::Str(text.clone()),
            },
            None => Cell::Empty,
        };
        all_sets.push(vec![
            Cell::Str(setcode.clone()),
            Cell::Str(set.name.clone()),
            release_cell,
            set.block.clone().map(Cell::Str).unwrap_or(Cell::Empty),
            Cell::Str(set.set_type.clone()),
            Cell::Num(card_count.to_string()),
            Cell::Formula(format!("=SUM({have_range})")),
            Cell::Formula(format!("=COUNTIF({have_range},\">0\")")),
            Cell::Formula(format!("=COUNTIF({have_range},\">=4\")")),
            Cell::Formula(format!("=SUMIF({have_range},\">4\")-4*COUNTIF({have_range},\">4\")")),
            Cell::Formula(format!("=SUM({nonfoil_range})")),
            Cell::Formula(format!("=SUM({foil_range})")),
            Cell::Formula(format!("=SUM({value_range})")),
        ]);
    }
    sheets.push(
        Sheet::new("All Sets", all_sets)
            .with_columns(all_sets_columns())
            .with_freeze(2, 2),
    );

    // All Cards
    let mut all_cards: Vec<Vec<Cell>> = Vec::new();
    all_cards.push(ALL_CARDS_SHEET_HEADER.iter().map(|s| Cell::Str(s.to_string())).collect());
    let empty_exclude: BTreeSet<String> = BTreeSet::new();
    for name in oracle.name_to_cards.keys() {
        let reference = get_references(oracle, name, &empty_exclude);
        all_cards.push(vec![
            Cell::Str(name.clone()),
            reference.map(Cell::Formula).unwrap_or(Cell::Empty),
        ]);
    }
    sheets.push(
        Sheet::new("All Cards", all_cards)
            .with_columns(all_cards_columns())
            .with_freeze(0, 1),
    );

    // Per-set sheets
    for set in &sorted_sets {
        let setcode = set.code.to_uppercase();
        let mut rows: Vec<Vec<Cell>> = Vec::new();
        rows.push(SET_SHEET_HEADER.iter().map(|s| Cell::Str(s.to_string())).collect());
        let card_ids = oracle.setcode_to_cards.get(&set.code).cloned().unwrap_or_default();
        let mut exclude = BTreeSet::new();
        exclude.insert(set.code.clone());
        for id in card_ids {
            let card = &oracle.id_to_card[&id];
            let rownum = 2 + oracle.id_to_setindex.get(&id).copied().unwrap_or(0);
            let cc = counts.get(&id).copied().unwrap_or_default();
            let others = get_references(oracle, &card.name, &exclude);
            rows.push(vec![
                Cell::Formula(format!("=I{rownum}+J{rownum}")),
                Cell::Formula(format!("=I{rownum}*G{rownum}+J{rownum}*H{rownum}")),
                Cell::Str(card.name.clone()),
                Cell::Str(card.collector_number.clone()),
                Cell::Str(card.id.clone()),
                card.artist.clone().map(Cell::Str).unwrap_or(Cell::Empty),
                card.prices
                    .usd
                    .map(|p| Cell::Num(p.to_string()))
                    .unwrap_or(Cell::Empty),
                card.prices
                    .usd_foil
                    .map(|p| Cell::Num(p.to_string()))
                    .unwrap_or(Cell::Empty),
                if cc.nonfoil != 0 { Cell::Num(cc.nonfoil.to_string()) } else { Cell::Empty },
                if cc.foil != 0 { Cell::Num(cc.foil.to_string()) } else { Cell::Empty },
                others.map(Cell::Formula).unwrap_or(Cell::Empty),
            ]);
        }
        sheets.push(
            Sheet::new(setcode, rows)
                .with_columns(set_sheet_columns())
                .with_freeze(4, 1),
        );
    }
    xlsx::write_xlsx(&sheets)
}

pub fn price_cents(price: Option<f64>) -> i64 {
    (price.unwrap_or(0.0) * 100.0).round() as i64
}

pub fn item_value_cents(card: &Card, cc: CardCounts) -> i64 {
    cc.nonfoil * price_cents(card.prices.usd) + cc.foil * price_cents(card.prices.usd_foil)
}

pub fn value_summary(
    oracle: &Oracle,
    counts: &CountsMap,
    collection_name: Option<&str>,
) -> Value {
    let mut items: Vec<Value> = Vec::new();
    let mut by_set: Vec<Value> = Vec::new();
    let mut total_nonfoil = 0i64;
    let mut total_foil = 0i64;
    let mut total_value_cents = 0i64;
    let mut total_have = 0i64;
    let mut total_unique = 0i64;
    let mut total_playsets = 0i64;
    let mut total_extras = 0i64;
    let mut sets_with_cards = 0i64;
    let mut sorted_sets: Vec<&CardSet> = oracle.sets.iter().collect();
    sorted_sets.sort_by_key(|s| set_sort_key(s));
    for set in sorted_sets {
        let card_ids = oracle.setcode_to_cards.get(&set.code).cloned().unwrap_or_default();
        let printed = card_ids.len() as i64;
        let mut s_nonfoil = 0i64;
        let mut s_foil = 0i64;
        let mut s_have = 0i64;
        let mut s_unique = 0i64;
        let mut s_playsets = 0i64;
        let mut s_extras = 0i64;
        let mut s_value = 0i64;
        for id in card_ids {
            let card = &oracle.id_to_card[&id];
            let cc = counts.get(&id).copied().unwrap_or_default();
            if !cc.any() {
                continue;
            }
            let have = cc.nonfoil + cc.foil;
            let value_cents = item_value_cents(card, cc);
            items.push(json!({
                "set": set.code.to_uppercase(),
                "name": card.name,
                "collector_number": card.collector_number,
                "scryfall_id": card.id,
                "layout": card.layout,
                "nonfoil": cc.nonfoil,
                "foil": cc.foil,
                "have": have,
                "price_usd": card.prices.usd,
                "price_usd_foil": card.prices.usd_foil,
                "value_usd": value_cents as f64 / 100.0,
            }));
            s_nonfoil += cc.nonfoil;
            s_foil += cc.foil;
            s_have += have;
            if have > 0 {
                s_unique += 1;
            }
            if have >= 4 {
                s_playsets += 1;
            }
            if have > 4 {
                s_extras += have - 4;
            }
            s_value += value_cents;
        }
        if s_have > 0 {
            sets_with_cards += 1;
        }
        total_nonfoil += s_nonfoil;
        total_foil += s_foil;
        total_have += s_have;
        total_unique += s_unique;
        total_playsets += s_playsets;
        total_extras += s_extras;
        total_value_cents += s_value;
        by_set.push(json!({
            "code": set.code.to_uppercase(),
            "name": set.name,
            "release": set.released_at,
            "block": set.block,
            "type": set.set_type,
            "printed": printed,
            "have": s_have,
            "unique": s_unique,
            "playsets": s_playsets,
            "extras": s_extras,
            "nonfoil": s_nonfoil,
            "foil": s_foil,
            "value_usd": s_value as f64 / 100.0,
        }));
    }
    let mut result = Map::new();
    result.insert("success".into(), json!(true));
    if let Some(name) = collection_name {
        result.insert("collection".into(), json!(name));
    }
    result.insert("sets".into(), json!(oracle.sets.len()));
    result.insert("sets_with_cards".into(), json!(sets_with_cards));
    result.insert("cards".into(), json!(items.len()));
    result.insert("unique".into(), json!(total_unique));
    result.insert("total_cards".into(), json!(total_have));
    result.insert("have".into(), json!(total_have));
    result.insert("nonfoil".into(), json!(total_nonfoil));
    result.insert("foil".into(), json!(total_foil));
    result.insert("playsets".into(), json!(total_playsets));
    result.insert("extras".into(), json!(total_extras));
    result.insert("value_usd".into(), json!(total_value_cents as f64 / 100.0));
    result.insert("by_set".into(), json!(by_set));
    result.insert("items".into(), json!(items));
    Value::Object(result)
}

pub fn card_detail(card: &Card, oracle: &Oracle) -> Value {
    let set = oracle.set_by_code.get(&card.set);
    json!({
        "id": card.id,
        "name": card.name,
        "set": card.set,
        "set_code": card.set.to_uppercase(),
        "set_name": set.map(|s| s.name.clone()),
        "set_type": set.map(|s| s.set_type.clone()),
        "collector_number": card.collector_number,
        "layout": card.layout,
        "digital": card.digital,
        "lang": card.lang,
        "artist": card.artist,
        "prices": {
            "usd": card.prices.usd,
            "usd_foil": card.prices.usd_foil,
        },
        "card_faces": card.card_faces,
        "multiverse_ids": card.multiverse_ids,
        "rarity": card.raw.get("rarity").cloned().unwrap_or(Value::Null),
        "type_line": card.raw.get("type_line").cloned().unwrap_or(Value::Null),
    })
}

#[derive(Clone, Debug, Default)]
pub struct QueryOpts {
    pub q: Option<String>,
    pub name: Option<String>,
    pub set: Option<String>,
    pub set_type: Option<String>,
    pub layout: Option<String>,
    pub lang: Option<String>,
    pub limit: Option<usize>,
    pub offset: usize,
}

pub fn query_cards(oracle: &Oracle, opts: &QueryOpts) -> Vec<Card> {
    let q = opts.q.as_ref().map(|s| s.to_lowercase());
    let name = opts.name.as_ref().map(|s| s.to_lowercase());
    let set = opts.set.as_ref().map(|s| s.to_lowercase());
    let layout = opts.layout.as_ref().map(|s| s.to_lowercase());
    let mut sorted_sets: Vec<&CardSet> = oracle.sets.iter().collect();
    sorted_sets.sort_by_key(|s| set_sort_key(s));
    let mut matched: Vec<Card> = Vec::new();
    for s in sorted_sets {
        if let Some(st) = &opts.set_type {
            if &s.set_type != st {
                continue;
            }
        }
        if let Some(code) = &set {
            if &s.code != code {
                continue;
            }
        }
        let ids = oracle.setcode_to_cards.get(&s.code).cloned().unwrap_or_default();
        for id in ids {
            let card = &oracle.id_to_card[&id];
            if let Some(n) = &name {
                if !card.name.to_lowercase().contains(n) {
                    continue;
                }
            }
            if let Some(l) = &layout {
                if &card.layout.to_lowercase() != l {
                    continue;
                }
            }
            if let Some(lang) = &opts.lang {
                if &card.lang != lang {
                    continue;
                }
            }
            if let Some(qstr) = &q {
                let hay = format!(
                    "{} {} {} {} {}",
                    card.name,
                    card.collector_number,
                    card.id,
                    card.artist.clone().unwrap_or_default(),
                    card.raw.get("type_line").and_then(|v| v.as_str()).unwrap_or("")
                )
                .to_lowercase();
                if !hay.contains(qstr) {
                    continue;
                }
            }
            matched.push(card.clone());
        }
    }
    let offset = opts.offset.min(matched.len());
    let mut out: Vec<Card> = matched.into_iter().skip(offset).collect();
    if let Some(limit) = opts.limit {
        out.truncate(limit);
    }
    out
}

fn valid_uuid_like(id: &str) -> bool {
    normalize_id(id).is_ok()
}

pub struct App {
    pub data_dir: PathBuf,
    pub conn: Connection,
}

impl App {
    pub fn open(data_dir: &Path) -> Result<Self> {
        fs::create_dir_all(data_dir).with_context(|| format!("create {}", data_dir.display()))?;
        let _ = fs::set_permissions(data_dir, fs::Permissions::from_mode(0o700));
        let conn = open_db(data_dir, &[("0001_init", MIGRATION_0001)])?;
        let mut app = Self {
            data_dir: data_dir.to_path_buf(),
            conn,
        };
        app.seed_fixtures_if_empty()?;
        Ok(app)
    }

    fn seed_fixtures_if_empty(&mut self) -> Result<()> {
        let sets: i64 = self.conn.query_row("SELECT COUNT(*) FROM sets", [], |r| r.get(0))?;
        let cards: i64 = self.conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))?;
        if sets == 0 && cards == 0 {
            let ds = parse_snapshot(
                Some(FIXTURE_SETS),
                Some(FIXTURE_CARDS.as_bytes()),
                Some(FIXTURE_MIGRATIONS),
            )?;
            let tx = self.conn.transaction()?;
            for s in &ds.sets {
                tx.execute(
                    "INSERT OR REPLACE INTO sets(code,name,set_type,released_at,block,parent_set_code,card_count,digital,raw_json) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                    params![s.code, s.name, s.set_type, s.released_at, s.block, s.parent_set_code, s.card_count, s.digital as i64, serde_json::to_string(&s.raw)?],
                )?;
            }
            for c in &ds.cards {
                tx.execute(
                    "INSERT OR REPLACE INTO cards(id,name,set_code,collector_number,layout,digital,lang,artist,price_usd,price_usd_foil,raw_json) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
                    params![c.id, c.name, c.set, c.collector_number, c.layout, c.digital as i64, c.lang, c.artist, c.prices.usd, c.prices.usd_foil, serde_json::to_string(&c.raw)?],
                )?;
            }
            for m in &ds.migrations {
                tx.execute(
                    "INSERT OR REPLACE INTO migrations(old_id,strategy,new_id,raw_json) VALUES (?1,?2,?3,?4)",
                    params![m.old_id, m.strategy, m.new_id, serde_json::to_string(&m.raw)?],
                )?;
            }
            tx.commit()?;
            self.log_import("fixture-seed", "embedded:fixtures/sets.json", FIXTURE_SETS.as_bytes())?;
            self.log_import("fixture-seed", "embedded:fixtures/cards.jsonl", FIXTURE_CARDS.as_bytes())?;
            self.log_import(
                "fixture-seed",
                "embedded:fixtures/migrations.json",
                FIXTURE_MIGRATIONS.as_bytes(),
            )?;
        }
        Ok(())
    }

    fn log_import(&mut self, kind: &str, source: &str, bytes: &[u8]) -> Result<Value> {
        let sha = sha256_hex(bytes);
        record_provenance(&self.data_dir, source, &sha, bytes.len())?;
        self.conn.execute(
            "INSERT INTO imports(kind,source,sha256,bytes) VALUES (?1,?2,?3,?4)",
            params![kind, source, sha, bytes.len() as i64],
        )?;
        Ok(json!({
            "kind": kind,
            "source": source,
            "sha256": sha,
            "bytes": bytes.len(),
        }))
    }

    pub fn dataset(&self) -> Result<DataSet> {
        let mut sets = Vec::new();
        {
            let mut stmt = self.conn.prepare("SELECT raw_json FROM sets ORDER BY code")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            for row in rows {
                let raw = row?;
                let v: Value = serde_json::from_str(&raw)?;
                sets.push(parse_set_value(&v)?);
            }
        }
        let mut cards = Vec::new();
        {
            let mut stmt = self.conn.prepare("SELECT raw_json FROM cards ORDER BY id")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            for row in rows {
                let raw = row?;
                let v: Value = serde_json::from_str(&raw)?;
                cards.push(parse_card_value(&v)?);
            }
        }
        let mut migrations = Vec::new();
        {
            let mut stmt = self.conn.prepare("SELECT raw_json FROM migrations ORDER BY old_id")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            for row in rows {
                let raw = row?;
                let v: Value = serde_json::from_str(&raw)?;
                migrations.push(parse_migration_value(&v)?);
            }
        }
        Ok(DataSet { sets, cards, migrations })
    }

    pub fn filtered_oracle(&self, opts: &FilterOpts) -> Result<Oracle> {
        let ds = self.dataset()?;
        Ok(Oracle::build(&filter_dataset(&ds, opts)))
    }

    pub fn status_summary(&self) -> Result<Value> {
        let count = |sql: &str| -> Result<i64> { Ok(self.conn.query_row(sql, [], |r| r.get(0))?) };
        let provenance_file = self.data_dir.join("provenance.jsonl");
        let provenance_lines = if provenance_file.exists() {
            fs::read_to_string(&provenance_file)
                .map(|s| s.lines().filter(|l| !l.trim().is_empty()).count())
                .unwrap_or(0)
        } else {
            0
        };
        Ok(json!({
            "success": true,
            "port": PORT_ID,
            "version": VERSION,
            "runtime": "rust-single-binary",
            "sets": count("SELECT COUNT(*) FROM sets")?,
            "cards": count("SELECT COUNT(*) FROM cards")?,
            "migrations": count("SELECT COUNT(*) FROM migrations")?,
            "collections": count("SELECT COUNT(*) FROM collections")?,
            "imports": count("SELECT COUNT(*) FROM imports")?,
            "provenance_records": provenance_lines,
            "data_dir": self.data_dir.display().to_string(),
            "sqlite": db_path(&self.data_dir).display().to_string(),
            "ui_shared_assets": port_ui::asset_count(),
            "dialects": [
                {"extension": "csv", "dialect": "csv", "description": "csv collection writing a row for every printing."},
                {"extension": "csv", "dialect": "terse", "description": "csv collection writing only rows that have counts."},
                {"extension": "xlsx", "dialect": "xlsx", "description": "excel xlsx collection."}
            ],
        }))
    }

    pub fn import_snapshot(
        &mut self,
        sets_text: Option<&str>,
        cards_bytes: Option<&[u8]>,
        migrations_text: Option<&str>,
        source_prefix: &str,
    ) -> Result<Value> {
        if sets_text.is_none() && cards_bytes.is_none() && migrations_text.is_none() {
            bail!("bad_request: provide at least one of sets, cards or migrations");
        }
        let mut records = Vec::new();
        let tx = self.conn.transaction()?;
        let mut sets_count = 0usize;
        let mut cards_count = 0usize;
        let mut migrations_count = 0usize;
        if let Some(text) = sets_text {
            let sets = parse_sets_json(text)?;
            for s in &sets {
                tx.execute(
                    "INSERT OR REPLACE INTO sets(code,name,set_type,released_at,block,parent_set_code,card_count,digital,raw_json) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                    params![s.code, s.name, s.set_type, s.released_at, s.block, s.parent_set_code, s.card_count, s.digital as i64, serde_json::to_string(&s.raw)?],
                )?;
            }
            sets_count = sets.len();
        }
        if let Some(bytes) = cards_bytes {
            let cards = parse_cards_snapshot(bytes)?;
            for c in &cards {
                tx.execute(
                    "INSERT OR REPLACE INTO cards(id,name,set_code,collector_number,layout,digital,lang,artist,price_usd,price_usd_foil,raw_json) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
                    params![c.id, c.name, c.set, c.collector_number, c.layout, c.digital as i64, c.lang, c.artist, c.prices.usd, c.prices.usd_foil, serde_json::to_string(&c.raw)?],
                )?;
            }
            cards_count = cards.len();
        }
        if let Some(text) = migrations_text {
            let migrations = parse_migrations_json(text)?;
            for m in &migrations {
                tx.execute(
                    "INSERT OR REPLACE INTO migrations(old_id,strategy,new_id,raw_json) VALUES (?1,?2,?3,?4)",
                    params![m.old_id, m.strategy, m.new_id, serde_json::to_string(&m.raw)?],
                )?;
            }
            migrations_count = migrations.len();
        }
        tx.commit()?;
        if let Some(text) = sets_text {
            records.push(self.log_import(
                "scryfall-sets",
                &format!("{source_prefix}:sets"),
                text.as_bytes(),
            )?);
        }
        if let Some(bytes) = cards_bytes {
            records.push(self.log_import(
                "scryfall-cards",
                &format!("{source_prefix}:cards"),
                bytes,
            )?);
        }
        if let Some(text) = migrations_text {
            records.push(self.log_import(
                "scryfall-migrations",
                &format!("{source_prefix}:migrations"),
                text.as_bytes(),
            )?);
        }
        Ok(json!({
            "success": true,
            "sets": sets_count,
            "cards": cards_count,
            "migrations": migrations_count,
            "imports": records,
        }))
    }

    pub fn save_collection(&mut self, name: &str, counts: &CountsMap) -> Result<Value> {
        if name.trim().is_empty() {
            bail!("bad_request: collection name must not be empty");
        }
        for id in counts.keys() {
            if !valid_uuid_like(id) {
                bail!("bad_request: invalid scryfall_id in collection: {id}");
            }
        }
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO collections(name) VALUES (?1) ON CONFLICT(name) DO UPDATE SET updated_at = datetime('now')",
            params![name],
        )?;
        let coll_id: i64 = tx.query_row(
            "SELECT id FROM collections WHERE name = ?1",
            params![name],
            |r| r.get(0),
        )?;
        tx.execute("DELETE FROM collection_counts WHERE collection_id = ?1", params![coll_id])?;
        for (id, cc) in counts {
            if cc.any() {
                tx.execute(
                    "INSERT INTO collection_counts(collection_id,scryfall_id,nonfoil,foil) VALUES (?1,?2,?3,?4)",
                    params![coll_id, id, cc.nonfoil, cc.foil],
                )?;
            }
        }
        tx.commit()?;
        Ok(self.collection_summary(name, &FilterOpts::default())?.unwrap_or(Value::Null))
    }

    pub fn collection_counts(&self, name: &str) -> Result<Option<CountsMap>> {
        let coll_id: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM collections WHERE name = ?1",
                params![name],
                |r| r.get(0),
            )
            .optional()?;
        let Some(coll_id) = coll_id else { return Ok(None) };
        let mut stmt = self.conn.prepare(
            "SELECT scryfall_id, nonfoil, foil FROM collection_counts WHERE collection_id = ?1 ORDER BY scryfall_id",
        )?;
        let rows = stmt.query_map(params![coll_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?;
        let mut counts = CountsMap::new();
        for row in rows {
            let (id, nonfoil, foil) = row?;
            counts.insert(id, CardCounts { nonfoil, foil });
        }
        Ok(Some(counts))
    }

    pub fn collection_summary(
        &self,
        name: &str,
        opts: &FilterOpts,
    ) -> Result<Option<Value>> {
        let Some(counts) = self.collection_counts(name)? else {
            return Ok(None);
        };
        let oracle = self.filtered_oracle(opts)?;
        let mut value = value_summary(&oracle, &counts, Some(name));
        if let Some(obj) = value.as_object_mut() {
            obj.insert("id".into(), json!(name));
            obj.insert("name".into(), json!(name));
        }
        Ok(Some(value))
    }

    pub fn list_collections(&self) -> Result<Vec<Value>> {
        let mut stmt = self.conn.prepare(
            "SELECT c.id, c.name, c.created_at, c.updated_at, COALESCE(SUM(cc.nonfoil),0), COALESCE(SUM(cc.foil),0) FROM collections c LEFT JOIN collection_counts cc ON cc.collection_id = c.id GROUP BY c.id ORDER BY c.name",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "name": r.get::<_, String>(1)?,
                "created_at": r.get::<_, String>(2)?,
                "updated_at": r.get::<_, String>(3)?,
                "nonfoil": r.get::<_, i64>(4)?,
                "foil": r.get::<_, i64>(5)?,
            }))
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn delete_collection(&mut self, name: &str) -> Result<bool> {
        let n = self.conn.execute("DELETE FROM collections WHERE name = ?1", params![name])?;
        Ok(n > 0)
    }

    pub fn provenance_summary(&self) -> Result<Value> {
        let path = self.data_dir.join("provenance.jsonl");
        let mut records = Vec::new();
        if path.exists() {
            for line in fs::read_to_string(&path)?.lines() {
                if line.trim().is_empty() {
                    continue;
                }
                if let Ok(v) = serde_json::from_str::<Value>(line) {
                    records.push(v);
                }
            }
        }
        let mut imports = Vec::new();
        let mut stmt = self
            .conn
            .prepare("SELECT kind, source, sha256, bytes, created_at FROM imports ORDER BY id")?;
        let rows = stmt.query_map([], |r| {
            Ok(json!({
                "kind": r.get::<_, String>(0)?,
                "source": r.get::<_, String>(1)?,
                "sha256": r.get::<_, String>(2)?,
                "bytes": r.get::<_, i64>(3)?,
                "created_at": r.get::<_, String>(4)?,
            }))
        })?;
        for row in rows {
            imports.push(row?);
        }
        Ok(json!({
            "success": true,
            "file": path.display().to_string(),
            "count": records.len(),
            "records": records,
            "imports": imports,
        }))
    }

    pub fn export_state(&self) -> Result<Value> {
        let ds = self.dataset()?;
        let sets: Vec<Value> = ds.sets.iter().map(|s| s.raw.clone()).collect();
        let cards: Vec<Value> = ds.cards.iter().map(|c| c.raw.clone()).collect();
        let migrations: Vec<Value> = ds.migrations.iter().map(|m| m.raw.clone()).collect();
        let mut collections = Vec::new();
        for c in self.list_collections()? {
            let name = c["name"].as_str().unwrap_or("").to_string();
            let counts = self.collection_counts(&name)?.unwrap_or_default();
            let count_obj: Map<String, Value> = counts
                .iter()
                .map(|(id, cc)| {
                    (
                        id.clone(),
                        json!({"nonfoil": cc.nonfoil, "foil": cc.foil}),
                    )
                })
                .collect();
            collections.push(json!({"name": name, "counts": count_obj}));
        }
        Ok(json!({
            "object": "p22_state",
            "port": PORT_ID,
            "version": VERSION,
            "sets": sets,
            "cards": cards,
            "migrations": migrations,
            "collections": collections,
        }))
    }

    pub fn import_state(&mut self, text: &str, source: &str) -> Result<Value> {
        let v: Value = serde_json::from_str(text).context("invalid_state: malformed JSON")?;
        let obj = v.as_object().ok_or_else(|| anyhow!("invalid_state: expected object"))?;
        if obj.get("object").and_then(|x| x.as_str()) != Some("p22_state") {
            bail!("invalid_state: object must be 'p22_state'");
        }
        let sets_json = obj.get("sets").cloned().unwrap_or(Value::Array(Vec::new()));
        let cards_json = obj.get("cards").cloned().unwrap_or(Value::Array(Vec::new()));
        let migrations_json = obj
            .get("migrations")
            .cloned()
            .unwrap_or(Value::Array(Vec::new()));
        let mut cards_bytes = serde_json::to_vec(&cards_json)?;
        cards_bytes.push(b'\n');
        let sets_text = serde_json::to_string(&sets_json)?;
        let migrations_text = serde_json::to_string(&migrations_json)?;
        let mut result = self.import_snapshot(
            Some(&sets_text),
            Some(&cards_bytes),
            Some(&migrations_text),
            source,
        )?;
        let mut collections = 0usize;
        if let Some(arr) = obj.get("collections").and_then(|x| x.as_array()) {
            for c in arr {
                let name = c
                    .get("name")
                    .and_then(|n| n.as_str())
                    .ok_or_else(|| anyhow!("invalid_state: collection missing name"))?;
                let mut counts = CountsMap::new();
                if let Some(map) = c.get("counts").and_then(|x| x.as_object()) {
                    for (id, cc) in map {
                        counts.insert(
                            id.to_lowercase(),
                            CardCounts {
                                nonfoil: cc.get("nonfoil").and_then(|x| x.as_i64()).unwrap_or(0),
                                foil: cc.get("foil").and_then(|x| x.as_i64()).unwrap_or(0),
                            },
                        );
                    }
                }
                self.save_collection(name, &counts)?;
                collections += 1;
            }
        }
        let record = self.log_import("state", source, text.as_bytes())?;
        if let Some(o) = result.as_object_mut() {
            o.insert("collections".into(), json!(collections));
            o.insert("state_import".into(), record);
        }
        Ok(result)
    }
}

pub fn format_backup_timestamp(ts: Option<&str>) -> String {
    if let Some(t) = ts {
        return t.to_string();
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;
    let hour = rem / 3600;
    let minute = (rem % 3600) / 60;
    let second = rem % 60;
    // Howard Hinnant civil_from_days.
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}{m:02}{d:02}_{hour:02}{minute:02}{second:02}")
}

pub fn read_bytes_or_stdin(path: &Path) -> Result<Vec<u8>> {
    if path.as_os_str() == "-" {
        use std::io::Read;
        let mut buf = Vec::new();
        std::io::stdin()
            .read_to_end(&mut buf)
            .context("read stdin")?;
        Ok(buf)
    } else {
        fs::read(path).with_context(|| format!("read {}", path.display()))
    }
}

pub fn temp_path_for(path: &Path) -> PathBuf {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let ext = path.extension().and_then(|s| s.to_str());
    let name = match ext {
        Some(e) => format!("{stem}.tmp.{e}"),
        None => format!("{stem}.tmp"),
    };
    path.with_file_name(name)
}

pub fn backup_path_for(path: &Path, ts: Option<&str>) -> PathBuf {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let ext = path.extension().and_then(|s| s.to_str());
    let stamp = format_backup_timestamp(ts);
    let name = match ext {
        Some(e) => format!("{stem}.{stamp}.{e}"),
        None => format!("{stem}.{stamp}"),
    };
    path.with_file_name(name)
}

/// Write a collection atomically, backing up an existing target like upstream.
/// Returns `(temp_path, Option<backup_path>)`.
pub fn write_collection_file(
    oracle: &Oracle,
    counts: &CountsMap,
    path: &Path,
    kind: DialectKind,
    backup_ts: Option<&str>,
) -> Result<(PathBuf, Option<PathBuf>)> {
    let temp = temp_path_for(path);
    println!("Writing to temporary file: {}", temp.display());
    let bytes = serialize_collection(kind, oracle, counts)?;
    fs::write(&temp, &bytes).with_context(|| format!("write {}", temp.display()))?;
    let mut backup = None;
    if path.exists() {
        let bpath = backup_path_for(path, backup_ts);
        println!("Backing up existing file to: {}", bpath.display());
        fs::rename(path, &bpath).with_context(|| format!("backup {}", path.display()))?;
        backup = Some(bpath);
    }
    println!("Writing collection: {}", path.display());
    fs::rename(&temp, path).with_context(|| format!("rename {} to {}", temp.display(), path.display()))?;
    Ok((temp, backup))
}

pub fn fixture_hashes() -> Value {
    json!({
        "sets": sha256_hex(FIXTURE_SETS.as_bytes()),
        "cards": sha256_hex(FIXTURE_CARDS.as_bytes()),
        "migrations": sha256_hex(FIXTURE_MIGRATIONS.as_bytes()),
        "legacy_collection_csv": sha256_hex(FIXTURE_LEGACY_CSV.as_bytes()),
    })
}

#[cfg(test)]
mod tests;
