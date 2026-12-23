//! P27 — clean-room behavior port of Chris-Cunningham/Manabase.
//!
//! The crate owns the decklist parser, mana-base model, lines-of-play Monte
//! Carlo simulator, cumulative report renderers and hypergeometric benchmark
//! calculator. No upstream Python code or AllCards.json data is copied; all
//! card facts come from the hand-authored embedded fixture or a user import.

use port_core::sha256_hex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

pub const PORT_ID: &str = "p27-manabase";
pub const ATTRIBUTION: &str = "Clean-room behavior port of Chris-Cunningham/Manabase (GPL-2.0 upstream reference; no upstream code, AllCards.json or fixtures copied).";
pub const FIXTURE_CARDS: &str = include_str!("../fixtures/cards.json");
pub const FIXTURE_DECK: &str = include_str!("../fixtures/deck-sample.txt");
pub const FIXTURE_FETCH_DECK: &str = include_str!("../fixtures/deck-fetch.txt");
pub const FIXTURE_BENCHMARKS: &str = include_str!("../fixtures/expected-benchmarks.json");
pub const MIGRATION_SQL: &str = include_str!("../migrations/0001_init.sql");
pub const ASSUMPTIONS: &[&str] = &[
    "One land drop per turn; playing a land is optional only when no land is in hand or top-of-library access is unavailable",
    "Mulligan rule: 7-card hands with 0/1/6/7 lands, 6-card hands with 0/1/5/6 lands, 5-card hands with 0/5 lands, never 4-card hands",
    "Lines of play branch over land choice, fetch targets, scry bottoming and castable mana producers/special spells",
    "All mana sources tap for one mana; X is treated as 0; costs with a mana ability cost beyond tapping are approximate",
    "Fetching does not shuffle the library; Courser of Kruphix allows playing the top land and adds a scry branch to fetches",
    "Urborg, Tomb of Yawgmoth lets every land tap for {B}; Chained to the Rocks requires a Mountain permanent in play",
    "Mana dorks are summoning sick on the turn they enter unless they have haste; mana rocks are usable immediately",
];

pub fn fixture_hashes() -> Vec<(String, String, usize)> {
    [
        ("fixtures/cards.json", FIXTURE_CARDS),
        ("fixtures/deck-sample.txt", FIXTURE_DECK),
        ("fixtures/deck-fetch.txt", FIXTURE_FETCH_DECK),
        ("fixtures/expected-benchmarks.json", FIXTURE_BENCHMARKS),
        ("migrations/0001_init.sql", MIGRATION_SQL),
    ]
    .into_iter()
    .map(|(name, text)| {
        (
            name.to_string(),
            sha256_hex(text.as_bytes()),
            text.as_bytes().len(),
        )
    })
    .collect()
}

// ---------------------------------------------------------------------------
// Card database
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Card {
    pub name: String,
    #[serde(rename = "manaCost", alias = "mana_cost", default)]
    pub mana_cost: String,
    #[serde(default)]
    pub cmc: f64,
    #[serde(default)]
    pub types: Vec<String>,
    #[serde(default)]
    pub subtypes: Vec<String>,
    #[serde(default)]
    pub supertypes: Vec<String>,
    #[serde(default, alias = "oracle_text")]
    pub text: String,
}

fn string_list(v: &Value, key: &str) -> Vec<String> {
    match v.get(key) {
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(|x| x.as_str().map(|s| s.to_string()))
            .collect(),
        Some(Value::String(s)) => s.split_whitespace().map(|x| x.to_string()).collect(),
        _ => Vec::new(),
    }
}

pub fn parse_cards_json(raw: &str) -> Result<Vec<Card>, String> {
    let value: Value = serde_json::from_str(raw).map_err(|e| format!("invalid JSON: {e}"))?;
    let mut items: Vec<(Option<String>, &Value)> = Vec::new();
    match &value {
        Value::Array(arr) => {
            for item in arr {
                items.push((None, item));
            }
        }
        Value::Object(map) => {
            if let Some(Value::Array(arr)) = map.get("cards") {
                for item in arr {
                    items.push((None, item));
                }
            } else {
                for (k, v) in map {
                    if k == "schema" || k == "port" {
                        continue;
                    }
                    items.push((Some(k.clone()), v));
                }
            }
        }
        _ => return Err("cards JSON must be an object map or array".to_string()),
    }
    if items.is_empty() {
        return Err("cards JSON has no cards".to_string());
    }
    let mut cards = Vec::new();
    let mut names = HashSet::new();
    for (hint, v) in items {
        let Some(obj) = v.as_object() else {
            return Err("each card entry must be an object".to_string());
        };
        let name = obj
            .get("name")
            .and_then(|x| x.as_str())
            .map(|s| s.to_string())
            .or(hint)
            .unwrap_or_default()
            .trim()
            .to_string();
        if name.is_empty() {
            return Err("card entry is missing a name".to_string());
        }
        if !names.insert(name.clone()) {
            return Err(format!("duplicate card name: {name}"));
        }
        let mana_cost = obj
            .get("manaCost")
            .or_else(|| obj.get("mana_cost"))
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        let cmc = obj
            .get("cmc")
            .and_then(|x| {
                x.as_f64()
                    .or_else(|| x.as_i64().map(|n| n as f64))
                    .or_else(|| x.as_u64().map(|n| n as f64))
            })
            .unwrap_or(0.0);
        let text = obj
            .get("text")
            .or_else(|| obj.get("oracle_text"))
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        cards.push(Card {
            name: name.clone(),
            mana_cost,
            cmc,
            types: string_list(v, "types"),
            subtypes: string_list(v, "subtypes"),
            supertypes: string_list(v, "supertypes"),
            text,
        });
    }
    cards.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(cards)
}

#[derive(Clone, Debug)]
pub struct CardDb {
    cards: HashMap<String, Card>,
}

impl CardDb {
    pub fn from_cards(cards: Vec<Card>) -> Self {
        let mut map = HashMap::new();
        for c in cards {
            map.insert(c.name.clone(), c);
        }
        CardDb { cards: map }
    }

    pub fn from_json(raw: &str) -> Result<Self, String> {
        Ok(Self::from_cards(parse_cards_json(raw)?))
    }

    pub fn embedded() -> Result<Self, String> {
        Self::from_json(FIXTURE_CARDS)
    }

    pub fn len(&self) -> usize {
        self.cards.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cards.is_empty()
    }

    pub fn get(&self, name: &str) -> Option<&Card> {
        self.cards.get(strip_tapped(name))
    }

    pub fn require(&self, name: &str) -> Result<&Card, String> {
        self.get(name)
            .ok_or_else(|| format!("card not found: {name}"))
    }

    pub fn names_sorted(&self) -> Vec<String> {
        let mut names: Vec<String> = self.cards.keys().cloned().collect();
        names.sort();
        names
    }

    pub fn is_land(&self, name: &str) -> bool {
        self.get(name)
            .map(|c| c.types.iter().any(|t| t == "Land"))
            .unwrap_or(false)
    }

    pub fn is_creature(&self, name: &str) -> bool {
        self.get(name)
            .map(|c| c.types.iter().any(|t| t == "Creature"))
            .unwrap_or(false)
    }
}

pub fn strip_tapped(card: &str) -> &str {
    card.strip_prefix("(Tapped) ").unwrap_or(card)
}

// ---------------------------------------------------------------------------
// Mana costs / pools
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ManaPool {
    pub w: u32,
    pub u: u32,
    pub b: u32,
    pub r: u32,
    pub g: u32,
    pub colorless: u32,
}

impl ManaPool {
    pub fn parse(s: &str) -> Self {
        let mut pool = ManaPool::default();
        let mut cur = String::new();
        let mut inside = false;
        for ch in s.chars() {
            if ch == '{' {
                cur.clear();
                inside = true;
            } else if ch == '}' {
                if inside {
                    match cur.as_str() {
                        "W" => pool.w += 1,
                        "U" => pool.u += 1,
                        "B" => pool.b += 1,
                        "R" => pool.r += 1,
                        "G" => pool.g += 1,
                        "X" => {}
                        other => {
                            if let Ok(n) = other.parse::<u32>() {
                                pool.colorless += n;
                            }
                        }
                    }
                    inside = false;
                }
            } else if inside {
                cur.push(ch);
            }
        }
        pool
    }

    pub fn total(&self) -> u32 {
        self.w + self.u + self.b + self.r + self.g + self.colorless
    }

    pub fn add(&self, other: &ManaPool) -> ManaPool {
        ManaPool {
            w: self.w + other.w,
            u: self.u + other.u,
            b: self.b + other.b,
            r: self.r + other.r,
            g: self.g + other.g,
            colorless: self.colorless + other.colorless,
        }
    }

    /// Symbols to acquire, colored pips first (W,U,B,R,G) and the colorless
    /// requirement as one generic symbol at the end.
    pub fn symbols(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (c, n) in [
            ('W', self.w),
            ('U', self.u),
            ('B', self.b),
            ('R', self.r),
            ('G', self.g),
        ] {
            for _ in 0..n {
                out.push(c.to_string());
            }
        }
        if self.colorless > 0 {
            out.push(self.colorless.to_string());
        }
        out
    }
}

pub fn parse_text_add_colors(text: &str, is_land: bool) -> (Vec<char>, bool) {
    let mut colors = Vec::new();
    let mut any = false;
    if let Some(pos) = text.find("{T}: Add") {
        let rest = &text[pos + 8..];
        let phrase = if is_land {
            let end = rest.find('.').or_else(|| rest.find('\n')).unwrap_or(rest.len());
            &rest[..end]
        } else if let Some(end) = rest.find("to your mana pool") {
            &rest[..end]
        } else {
            rest
        };
        if phrase.to_lowercase().contains("any color") {
            any = true;
        }
        let mut cur = String::new();
        let mut inside = false;
        for ch in phrase.chars() {
            if ch == '{' {
                cur.clear();
                inside = true;
            } else if ch == '}' {
                if inside {
                    let chars: Vec<char> = cur.chars().collect();
                    if chars.len() == 1 {
                        let c = chars[0];
                        if "WUBRG".contains(c) && !colors.contains(&c) {
                            colors.push(c);
                        }
                    }
                    inside = false;
                }
            } else if inside {
                cur.push(ch);
            }
        }
    }
    (colors, any)
}

// ---------------------------------------------------------------------------
// Mana base model
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum SpellEffect {
    DigForLand(usize),
    PlayLandsFromTop,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ManaEntry {
    pub name: String,
    pub is_land: bool,
    pub is_creature: bool,
    pub colors: Vec<char>,
    pub any_color: bool,
    pub fetches: Vec<char>,
    pub fetch_basic: bool,
    pub checks: Vec<String>,
    pub scry: bool,
    pub mana_cost: ManaPool,
    pub text: String,
    pub cmc: f64,
    pub subtypes: Vec<String>,
}

impl ManaEntry {
    pub fn can_produce_any(&self) -> bool {
        self.any_color || !self.colors.is_empty()
    }

    pub fn can_produce(&self, color: char) -> bool {
        self.any_color || self.colors.contains(&color)
    }

    pub fn color_labels(&self) -> Vec<String> {
        if self.any_color {
            vec!["W".into(), "U".into(), "B".into(), "R".into(), "G".into()]
        } else {
            self.colors.iter().map(|c| c.to_string()).collect()
        }
    }

    pub fn effect_labels(&self) -> Vec<String> {
        let mut out = Vec::new();
        for c in self.color_labels() {
            out.push(format!("{{{}}}", c));
        }
        if !self.fetches.is_empty() || self.fetch_basic {
            if self.fetch_basic {
                out.push("fetch:basic".into());
            }
            for c in &self.fetches {
                out.push(format!("fetch:{}", fetch_basic_name(*c)));
            }
        }
        for sub in &self.checks {
            out.push(format!("enter-tapped-unless:{}", sub));
        }
        if self.scry {
            out.push("scry".into());
        }
        if self.is_land && self.colors.is_empty() && !self.any_color && self.fetches.is_empty() && !self.fetch_basic && self.checks.is_empty() && !self.scry {
            out.push("special-land".into());
        }
        out
    }
}

pub fn fetch_basic_name(color: char) -> &'static str {
    match color {
        'W' => "Plains",
        'U' => "Island",
        'B' => "Swamp",
        'R' => "Mountain",
        'G' => "Forest",
        _ => "",
    }
}

#[derive(Clone, Debug)]
pub struct ManaBase {
    pub entries: HashMap<String, ManaEntry>,
    pub spell_effects: HashMap<String, SpellEffect>,
    pub mana_sources_order: Vec<String>,
    pub has_ramp: bool,
    pub has_urborg: bool,
}

impl ManaBase {
    pub fn from_deck(deck: &ParsedDeck, db: &CardDb) -> Self {
        let mut entries: HashMap<String, ManaEntry> = HashMap::new();
        let mut spell_effects: HashMap<String, SpellEffect> = HashMap::new();
        for (basic, color) in [
            ("Plains", 'W'),
            ("Island", 'U'),
            ("Swamp", 'B'),
            ("Mountain", 'R'),
            ("Forest", 'G'),
        ] {
            if let Some(card) = db.get(basic) {
                entries.insert(
                    basic.to_string(),
                    ManaEntry {
                        name: basic.to_string(),
                        is_land: true,
                        is_creature: false,
                        colors: vec![color],
                        any_color: false,
                        fetches: Vec::new(),
                        fetch_basic: false,
                        checks: Vec::new(),
                        scry: false,
                        mana_cost: ManaPool::default(),
                        text: card.text.clone(),
                        cmc: card.cmc,
                        subtypes: card.subtypes.clone(),
                    },
                );
            }
        }
        for dc in &deck.cards {
            let name = &dc.name;
            if entries.contains_key(name) {
                continue;
            }
            let Some(card) = db.get(name) else { continue };
            if db.is_land(name) {
                let (colors, any) = parse_text_add_colors(&card.text, true);
                let lower = card.text.to_lowercase();
                let mut fetches = Vec::new();
                let mut fetch_basic = false;
                if card.text.contains("Search your library") {
                    for (basic, c) in [
                        ("Plains", 'W'),
                        ("Island", 'U'),
                        ("Swamp", 'B'),
                        ("Mountain", 'R'),
                        ("Forest", 'G'),
                    ] {
                        if card.text.contains(basic) {
                            fetches.push(c);
                        }
                    }
                    if card.text.contains("basic land card") {
                        fetch_basic = true;
                    }
                }
                let mut checks = Vec::new();
                if card.text.contains("enters the battlefield tapped unless you control") {
                    for basic in ["Plains", "Island", "Swamp", "Mountain", "Forest"] {
                        if card.text.contains(basic) {
                            checks.push(basic.to_string());
                        }
                    }
                }
                entries.insert(
                    name.clone(),
                    ManaEntry {
                        name: name.clone(),
                        is_land: true,
                        is_creature: false,
                        colors,
                        any_color: any,
                        fetches,
                        fetch_basic,
                        checks,
                        scry: lower.contains("scry"),
                        mana_cost: ManaPool::default(),
                        text: card.text.clone(),
                        cmc: card.cmc,
                        subtypes: card.subtypes.clone(),
                    },
                );
            } else {
                if name == "Satyr Wayfinder" {
                    spell_effects.insert(name.clone(), SpellEffect::DigForLand(4));
                }
                if name == "Courser of Kruphix" {
                    spell_effects.insert(name.clone(), SpellEffect::PlayLandsFromTop);
                }
                if card.text.contains("{T}: Add") && card.text.contains("to your mana pool") {
                    let (colors, any) = parse_text_add_colors(&card.text, false);
                    if !colors.is_empty() || any {
                        entries.insert(
                            name.clone(),
                            ManaEntry {
                                name: name.clone(),
                                is_land: false,
                                is_creature: db.is_creature(name),
                                colors,
                                any_color: any,
                                fetches: Vec::new(),
                                fetch_basic: false,
                                checks: Vec::new(),
                                scry: false,
                                mana_cost: ManaPool::parse(&card.mana_cost),
                                text: card.text.clone(),
                                cmc: card.cmc,
                                subtypes: card.subtypes.clone(),
                            },
                        );
                    }
                }
            }
        }
        let has_ramp = entries.values().any(|e| !e.is_land && e.can_produce_any());
        let has_urborg = entries
            .values()
            .any(|e| e.name == "Urborg, Tomb of Yawgmoth")
            || deck.cards.iter().any(|c| c.name == "Urborg, Tomb of Yawgmoth");
        let mut order: Vec<String> = entries.keys().cloned().collect();
        order.sort_by_key(|n| {
            let e = &entries[n];
            let breadth = if e.any_color {
                5
            } else if e.colors.is_empty() {
                9
            } else {
                e.colors.len()
            };
            (breadth, n.clone())
        });
        ManaBase {
            entries,
            spell_effects,
            mana_sources_order: order,
            has_ramp,
            has_urborg,
        }
    }

    pub fn entry(&self, name: &str) -> Option<&ManaEntry> {
        self.entries.get(strip_tapped(name))
    }

    pub fn is_producer(&self, name: &str) -> bool {
        self.entries
            .get(name)
            .map(|e| !e.is_land && e.can_produce_any())
            .unwrap_or(false)
    }

    pub fn is_special(&self, name: &str) -> bool {
        self.spell_effects.contains_key(name)
    }
}

// ---------------------------------------------------------------------------
// Decklist parsing
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeckCardCount {
    pub name: String,
    pub count: usize,
}

#[derive(Clone, Debug)]
pub struct ParsedDeck {
    pub cards: Vec<DeckCardCount>,
    pub deck: Vec<String>,
    pub size: usize,
}

impl ParsedDeck {
    pub fn count(&self, name: &str) -> usize {
        self.cards
            .iter()
            .find(|c| c.name == name)
            .map(|c| c.count)
            .unwrap_or(0)
    }

    pub fn unique_names(&self) -> Vec<String> {
        self.cards.iter().map(|c| c.name.clone()).collect()
    }
}

pub fn parse_decklist(text: &str, db: &CardDb) -> Result<ParsedDeck, String> {
    let mut cards: Vec<DeckCardCount> = Vec::new();
    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.contains("Sideboard") || line.contains("sideboard") {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut split_at = None;
        for (i, ch) in line.char_indices() {
            if ch == ' ' || ch == 'x' || ch == 'X' || ch == '\t' {
                split_at = Some(i);
                break;
            }
        }
        let Some(i) = split_at else { continue };
        let first = line[..i].trim();
        let Ok(count) = first.parse::<usize>() else {
            continue;
        };
        if count == 0 {
            continue;
        }
        let name = line[i..]
            .trim_start_matches(|c: char| c == ' ' || c == 'x' || c == 'X' || c == '\t')
            .trim();
        if name.is_empty() {
            continue;
        }
        if db.get(name).is_none() {
            return Err(format!("card not found: {name}"));
        }
        if let Some(existing) = cards.iter_mut().find(|c| c.name == name) {
            existing.count = count;
        } else {
            cards.push(DeckCardCount {
                name: name.to_string(),
                count,
            });
        }
    }
    if cards.is_empty() {
        return Err("decklist contains no cards".to_string());
    }
    let mut deck = Vec::new();
    for c in &cards {
        for _ in 0..c.count {
            deck.push(c.name.clone());
        }
    }
    let size = deck.len();
    Ok(ParsedDeck { cards, deck, size })
}

// ---------------------------------------------------------------------------
// Mana source reporting
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SourceRow {
    pub name: String,
    pub count: usize,
    pub is_land: bool,
    pub is_creature: bool,
    pub is_mana_source: bool,
    pub colors: Vec<String>,
    pub effects: Vec<String>,
    pub mana_cost: String,
    pub cmc: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SourcesReport {
    pub port: String,
    pub object: String,
    pub deck_size: usize,
    pub land_count: usize,
    pub mana_source_count: usize,
    pub mana_rock_count: usize,
    pub ramp_count: usize,
    pub has_ramp: bool,
    pub has_urborg: bool,
    pub colored_sources: BTreeMap<String, usize>,
    pub total_mana_sources: usize,
    pub sources: Vec<SourceRow>,
}

pub fn sources_report(text: &str, db: &CardDb) -> Result<SourcesReport, String> {
    let parsed = parse_decklist(text, db)?;
    let base = ManaBase::from_deck(&parsed, db);
    let mut colored: BTreeMap<String, usize> = ["W", "U", "B", "R", "G"]
        .into_iter()
        .map(|c| (c.to_string(), 0))
        .collect();
    let mut land_count = 0usize;
    let mut mana_source_count = 0usize;
    let mut rock_count = 0usize;
    let mut total_sources = 0usize;
    let mut rows = Vec::new();
    for dc in &parsed.cards {
        let is_land = db.is_land(&dc.name);
        let entry = base.entries.get(&dc.name);
        let is_source = entry.map(|e| e.can_produce_any()).unwrap_or(false);
        if is_land {
            land_count += dc.count;
        }
        if entry.map(|e| !e.is_land && e.can_produce_any()).unwrap_or(false) {
            mana_source_count += dc.count;
        }
        if entry.map(|e| !e.is_land && !e.is_creature && e.can_produce_any()).unwrap_or(false) {
            rock_count += dc.count;
        }
        if is_source {
            total_sources += dc.count;
            for color in ["W", "U", "B", "R", "G"] {
                let c = color.chars().next().unwrap();
                if entry.map(|e| e.can_produce(c)).unwrap_or(false) {
                    *colored.get_mut(color).unwrap() += dc.count;
                }
            }
        }
        let card = db.get(&dc.name);
        rows.push(SourceRow {
            name: dc.name.clone(),
            count: dc.count,
            is_land,
            is_creature: db.is_creature(&dc.name),
            is_mana_source: is_source,
            colors: entry.map(|e| e.color_labels()).unwrap_or_default(),
            effects: entry.map(|e| e.effect_labels()).unwrap_or_default(),
            mana_cost: card.map(|c| c.mana_cost.clone()).unwrap_or_default(),
            cmc: card.map(|c| c.cmc).unwrap_or(0.0),
        });
    }
    Ok(SourcesReport {
        port: PORT_ID.to_string(),
        object: "mana_sources".to_string(),
        deck_size: parsed.size,
        land_count,
        mana_source_count,
        mana_rock_count: rock_count,
        ramp_count: mana_source_count,
        has_ramp: base.has_ramp,
        has_urborg: base.has_urborg,
        colored_sources: colored,
        total_mana_sources: total_sources,
        sources: rows,
    })
}

// ---------------------------------------------------------------------------
// Mulligan rule
// ---------------------------------------------------------------------------

pub fn mulligan_land_filter(hand_size: usize) -> &'static [usize] {
    match hand_size {
        7 => &[0, 1, 6, 7],
        6 => &[0, 1, 5, 6],
        5 => &[0, 5],
        _ => &[],
    }
}

pub fn should_mulligan(hand_size: usize, land_count: usize) -> bool {
    mulligan_land_filter(hand_size).contains(&land_count)
}

// ---------------------------------------------------------------------------
// Hypergeometric benchmarks
// ---------------------------------------------------------------------------

fn comb(n: usize, k: usize) -> f64 {
    if k > n {
        return 0.0;
    }
    let k = k.min(n - k);
    let mut acc = 1.0f64;
    for i in 0..k {
        acc *= (n - i) as f64 / (i + 1) as f64;
    }
    acc
}

pub fn hypergeometric_distribution(draws: usize, decksize: usize, successes: usize) -> Vec<f64> {
    let denom = comb(decksize, draws);
    if denom == 0.0 {
        return vec![0.0; draws + 1];
    }
    let mut out = vec![0.0; draws + 1];
    for i in 0..=draws {
        if i > successes || draws.saturating_sub(i) > decksize.saturating_sub(successes) {
            continue;
        }
        out[i] = comb(successes, i) * comb(decksize.saturating_sub(successes), draws - i) / denom;
    }
    out
}

fn hyper_at(draws: usize, decksize: usize, successes: usize, index: usize) -> f64 {
    hypergeometric_distribution(draws, decksize, successes)
        .get(index)
        .copied()
        .unwrap_or(0.0)
}

pub fn baseline_percentages(
    decksize: usize,
    landsindeck: usize,
    onthedraw: bool,
) -> (BTreeMap<u32, f64>, BTreeMap<u32, f64>) {
    let mut mulligan: BTreeMap<usize, f64> = BTreeMap::new();
    let mut p7 = 0.0;
    for i in [0usize, 1, 6, 7] {
        p7 += hyper_at(7, decksize, landsindeck, i);
    }
    mulligan.insert(7, p7);
    let mut p6 = 0.0;
    for i in [0usize, 1, 5, 6] {
        p6 += hyper_at(6, decksize, landsindeck, i);
    }
    mulligan.insert(6, p6);
    let mut p5 = 0.0;
    for i in [0usize, 5] {
        p5 += hyper_at(5, decksize, landsindeck, i);
    }
    mulligan.insert(5, p5);
    mulligan.insert(4, 0.0);

    let mut keep = BTreeMap::new();
    let k7 = 1.0 - mulligan[&7];
    let k6 = (1.0 - mulligan[&6]) * mulligan[&7];
    let k5 = (1.0 - mulligan[&5]) * mulligan[&7] * mulligan[&6];
    let k4 = (1.0 - mulligan[&4]) * mulligan[&7] * mulligan[&6] * mulligan[&5];
    keep.insert(7, k7);
    keep.insert(6, k6);
    keep.insert(5, k5);
    keep.insert(4, k4);

    let mut wekept: BTreeMap<(usize, usize), f64> = BTreeMap::new();
    for l in [2usize, 3, 4, 5] {
        wekept.insert((7, l), hyper_at(7, decksize, landsindeck, l));
    }
    for l in [2usize, 3, 4] {
        wekept.insert((6, l), hyper_at(6, decksize, landsindeck, l) * mulligan[&7]);
    }
    for l in [1usize, 2, 3, 4] {
        wekept.insert(
            (5, l),
            hyper_at(5, decksize, landsindeck, l) * mulligan[&7] * mulligan[&6],
        );
    }
    for l in 0usize..=4 {
        wekept.insert(
            (4, l),
            hyper_at(4, decksize, landsindeck, l)
                * mulligan[&7]
                * mulligan[&6]
                * mulligan[&5],
        );
    }

    let mut spell_in_hand: BTreeMap<(usize, usize), f64> = BTreeMap::new();
    let mut probability_we_have_our_spell = 0.0;
    for (&(cards_in_hand, lands_in_hand), &weight) in &wekept {
        let nonlands_in_hand = cards_in_hand.saturating_sub(lands_in_hand);
        let mut our_spell_is_here = 0.0;
        for number in 1..=nonlands_in_hand {
            our_spell_is_here += hyper_at(
                nonlands_in_hand,
                decksize.saturating_sub(landsindeck),
                4,
                number,
            );
        }
        let prob = weight * our_spell_is_here;
        probability_we_have_our_spell += prob;
        spell_in_hand.insert((cards_in_hand, lands_in_hand), prob);
    }
    if probability_we_have_our_spell > 0.0 {
        for v in spell_in_hand.values_mut() {
            *v /= probability_we_have_our_spell;
        }
    }

    let mut castontime = BTreeMap::new();
    for cmc in 1usize..=5 {
        let mut value = 0.0;
        let additional = (cmc - 1) + if onthedraw { 1 } else { 0 };
        for (&(handsize, landsinhand), &weight) in &spell_in_hand {
            if weight == 0.0 {
                continue;
            }
            if cmc > landsinhand {
                let lands_needed = cmc - landsinhand;
                for additionallands in lands_needed..=additional {
                    value += weight
                        * hyper_at(
                            additional,
                            decksize.saturating_sub(handsize),
                            landsindeck.saturating_sub(landsinhand),
                            additionallands,
                        );
                }
            } else {
                value += weight;
            }
        }
        castontime.insert(cmc as u32, value);
    }
    (keep, castontime)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct BenchmarksOutput {
    pub deck_size: usize,
    pub lands: usize,
    pub mulligan_strategy: BTreeMap<String, Vec<usize>>,
    pub keep_probability: BTreeMap<String, f64>,
    pub on_the_play: BTreeMap<String, f64>,
    pub on_the_draw: BTreeMap<String, f64>,
}

pub fn build_benchmarks(deck_size: usize, lands: usize) -> Result<BenchmarksOutput, String> {
    if deck_size == 0 || lands > deck_size {
        return Err(format!(
            "invalid benchmark inputs: deck_size={deck_size} lands={lands}"
        ));
    }
    let (keep, play_cast) = baseline_percentages(deck_size, lands, false);
    let (_, draw_cast) = baseline_percentages(deck_size, lands, true);
    let mut strategy = BTreeMap::new();
    for hs in [4usize, 5, 6, 7] {
        strategy.insert(hs.to_string(), mulligan_land_filter(hs).to_vec());
    }
    let quantize = |v: f64| (v * 1e12).round() / 1e12;
    let keep_probability = keep
        .into_iter()
        .map(|(k, v)| (k.to_string(), quantize(v)))
        .collect();
    let on_the_play = play_cast
        .into_iter()
        .map(|(k, v)| (k.to_string(), quantize(v)))
        .collect();
    let on_the_draw = draw_cast
        .into_iter()
        .map(|(k, v)| (k.to_string(), quantize(v)))
        .collect();
    Ok(BenchmarksOutput {
        deck_size,
        lands,
        mulligan_strategy: strategy,
        keep_probability,
        on_the_play,
        on_the_draw,
    })
}

pub fn benchmarks_json(deck_size: usize, lands: usize) -> Result<String, String> {
    let out = build_benchmarks(deck_size, lands)?;
    let mut text = serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?;
    text.push('\n');
    Ok(text)
}

pub fn benchmarks_text(deck_size: usize, lands: usize) -> Result<String, String> {
    let out = build_benchmarks(deck_size, lands)?;
    let mut s = String::new();
    s.push_str(&format!(
        "Stats for a {} card deck that has {} basic lands.\n",
        deck_size, lands
    ));
    s.push_str("Mulligan strategy: we mulligan 7-card hands with 0, 1, 6, or 7 lands.\n");
    s.push_str("                   we mulligan 6-card hands with 0, 1, 5, or 6 lands.\n");
    s.push_str("                   we mulligan 5-card hands with 0 or 5 lands.\n");
    s.push_str("                   we never mulligan 4-card hands.\n\n");
    s.push_str("Our opening hand has    7 cards   6 cards   5 cards   4 cards:\n");
    s.push_str(&format!(
        "                        {:>5.1}%    {:>5.1}%    {:>5.1}%    {:>5.1}%\n\n",
        out.keep_probability["7"] * 100.0,
        out.keep_probability["6"] * 100.0,
        out.keep_probability["5"] * 100.0,
        out.keep_probability["4"] * 100.0
    ));
    s.push_str("Spells cast on time   On the Draw         On the Play:\n");
    for cmc in 1..=5 {
        let key = cmc.to_string();
        s.push_str(&format!(
            "              CMC {}:    {:>5.1}%               {:>5.1}%\n",
            cmc,
            out.on_the_draw[&key] * 100.0,
            out.on_the_play[&key] * 100.0
        ));
    }
    Ok(s)
}

// ---------------------------------------------------------------------------
// Simulation engine
// ---------------------------------------------------------------------------

fn default_trials() -> usize {
    1000
}
fn default_turns() -> usize {
    5
}
fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RunInput {
    pub code: String,
    #[serde(default = "default_trials", alias = "runs")]
    pub trials: usize,
    #[serde(default = "default_turns", alias = "max_turns", alias = "turns")]
    pub maxturns: usize,
    #[serde(default)]
    pub on_the_draw: bool,
    #[serde(default = "default_true")]
    pub mulligans: bool,
    #[serde(default)]
    pub seed: Option<u64>,
    #[serde(default)]
    pub deck_name: Option<String>,
    #[serde(default, alias = "verbose")]
    pub record_lines: bool,
}

impl Default for RunInput {
    fn default() -> Self {
        RunInput {
            code: String::new(),
            trials: default_trials(),
            maxturns: default_turns(),
            on_the_draw: false,
            mulligans: true,
            seed: None,
            deck_name: None,
            record_lines: false,
        }
    }
}

pub fn normalize_run_input(value: &Value) -> Result<RunInput, String> {
    let obj = value
        .as_object()
        .ok_or_else(|| "run request must be a JSON object".to_string())?;
    let code = obj
        .get("code")
        .or_else(|| obj.get("deck"))
        .or_else(|| obj.get("decklist"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if code.trim().is_empty() {
        return Err("code is required".to_string());
    }
    let trials = obj
        .get("trials")
        .or_else(|| obj.get("runs"))
        .and_then(|v| v.as_u64())
        .unwrap_or(1000) as usize;
    let maxturns = obj
        .get("maxturns")
        .or_else(|| obj.get("max_turns"))
        .or_else(|| obj.get("turns"))
        .and_then(|v| v.as_u64())
        .unwrap_or(5) as usize;
    if trials == 0 || trials > 200_000 {
        return Err("trials must be between 1 and 200000".to_string());
    }
    if maxturns == 0 || maxturns > 20 {
        return Err("maxturns must be between 1 and 20".to_string());
    }
    let mut on_the_draw = obj
        .get("on_the_draw")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if let Some(play) = obj.get("on_the_play").and_then(|v| v.as_bool()) {
        if obj.get("on_the_draw").is_none() {
            on_the_draw = !play;
        }
    }
    let mulligans = obj
        .get("mulligans")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let seed = obj.get("seed").and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()))
    });
    let deck_name = obj
        .get("deck_name")
        .or_else(|| obj.get("name"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let record_lines = obj
        .get("record_lines")
        .or_else(|| obj.get("verbose"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    Ok(RunInput {
        code,
        trials,
        maxturns,
        on_the_draw,
        mulligans,
        seed,
        deck_name,
        record_lines,
    })
}

struct Rng {
    state: u64,
}

impl Rng {
    fn new(seed: u64) -> Self {
        Rng {
            state: seed.wrapping_add(0x9E3779B97F4A7C15),
        }
    }
    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }
    fn shuffle(&mut self, items: &mut [String]) {
        if items.len() < 2 {
            return;
        }
        for i in (1..items.len()).rev() {
            let j = (self.next_u64() % (i as u64 + 1)) as usize;
            items.swap(i, j);
        }
    }
}

fn draw_hand(deck: &[String], hand_size: usize, rng: &mut Rng) -> (Vec<String>, Vec<String>) {
    let mut shuffled = deck.to_vec();
    rng.shuffle(&mut shuffled);
    let hand = shuffled[..hand_size.min(shuffled.len())].to_vec();
    let rest = shuffled[hand.len()..].to_vec();
    (hand, rest)
}

#[derive(Clone, Debug)]
struct LineState {
    hand: Vec<String>,
    deck: Vec<String>,
    plays: Vec<Vec<String>>,
}

impl LineState {
    fn has_played(&self, name: &str) -> bool {
        self.plays
            .iter()
            .flatten()
            .any(|p| strip_tapped(p) == name)
    }

    fn has_urborg(&self) -> bool {
        self.has_played("Urborg, Tomb of Yawgmoth")
    }

    fn has_courser(&self) -> bool {
        self.has_played("Courser of Kruphix")
    }

    fn mountain_in_play(&self, db: &CardDb) -> bool {
        self.plays.iter().flatten().any(|p| {
            db.get(strip_tapped(p))
                .map(|c| c.subtypes.iter().any(|s| s == "Mountain"))
                .unwrap_or(false)
        })
    }

    fn available_sources(&self, current_turn: usize, base: &ManaBase) -> Vec<String> {
        let mut out = Vec::new();
        for (turn_idx, plays) in self.plays.iter().enumerate() {
            let played_turn = turn_idx + 1;
            for play in plays {
                let tapped_prefix = play.starts_with("(Tapped) ");
                let name = strip_tapped(play);
                let Some(entry) = base.entries.get(name) else {
                    continue;
                };
                let available = if entry.is_land {
                    if played_turn == current_turn {
                        !(tapped_prefix
                            || (entry.text.contains("tapped")
                                && !entry.text.contains("you may pay 2 life")
                                && !entry.text.contains("unless you control")))
                    } else {
                        true
                    }
                } else if entry.is_creature {
                    played_turn < current_turn
                        || entry.text.contains("Haste")
                        || entry.text.contains("haste")
                } else {
                    true
                };
                if available && (entry.is_land || entry.can_produce_any()) {
                    out.push(name.to_string());
                }
            }
        }
        out
    }
}

fn source_can_pay(source: &str, symbol: &str, base: &ManaBase, urborg: bool) -> bool {
    if symbol.parse::<u32>().is_ok() {
        return true;
    }
    let color = symbol.chars().next().unwrap_or('?');
    if urborg && color == 'B' {
        return true;
    }
    base.entries
        .get(strip_tapped(source))
        .map(|e| e.can_produce(color))
        .unwrap_or(false)
}

fn check_symbols(
    symbols: &[String],
    sources: &[String],
    base: &ManaBase,
    urborg: bool,
) -> bool {
    if symbols.is_empty() {
        return true;
    }
    let needed: usize = symbols
        .iter()
        .map(|s| s.parse::<usize>().unwrap_or(1))
        .sum();
    if needed > sources.len() {
        return false;
    }
    if symbols.len() == 1 {
        let sym = &symbols[0];
        if let Ok(n) = sym.parse::<usize>() {
            return n <= sources.len();
        }
        return sources
            .iter()
            .any(|s| source_can_pay(s, sym, base, urborg));
    }
    let first = &symbols[0];
    if let Ok(n) = first.parse::<usize>() {
        if n > sources.len() {
            return false;
        }
        let mut remaining = sources.to_vec();
        for _ in 0..n {
            remaining.pop();
        }
        return check_symbols(&symbols[1..], &remaining, base, urborg);
    }
    let mut seen: HashSet<&str> = HashSet::new();
    for source_name in &base.mana_sources_order {
        if !seen.insert(source_name.as_str()) {
            continue;
        }
        if !sources.iter().any(|s| s == source_name) {
            continue;
        }
        if !source_can_pay(source_name, first, base, urborg) {
            continue;
        }
        let mut remaining = sources.to_vec();
        if let Some(pos) = remaining.iter().position(|s| s == source_name) {
            remaining.remove(pos);
        }
        if check_symbols(&symbols[1..], &remaining, base, urborg) {
            return true;
        }
    }
    false
}

/// Can `sources` pay `cost`? Every source produces at most one mana.
pub fn can_pay(cost: &ManaPool, sources: &[String], base: &ManaBase, urborg: bool) -> bool {
    let symbols = cost.symbols();
    if symbols.is_empty() {
        return true;
    }
    if cost.total() as usize > sources.len() {
        return false;
    }
    check_symbols(&symbols, sources, base, urborg)
}

fn spent_from_plays(plays: &[String], db: &CardDb) -> ManaPool {
    let mut spent = ManaPool::default();
    for play in plays {
        let name = strip_tapped(play);
        if db.is_land(name) {
            continue;
        }
        if let Some(card) = db.get(name) {
            spent = spent.add(&ManaPool::parse(&card.mana_cost));
        }
    }
    spent
}

fn apply_dig(state: &mut LineState, look: usize, db: &CardDb) {
    let n = look.min(state.deck.len());
    if n == 0 {
        return;
    }
    let window = state.deck[..n].to_vec();
    let found = window.iter().position(|name| db.is_land(name));
    if let Some(idx) = found {
        let land = state.deck.remove(idx);
        state.hand.push(land);
        let remove_rest = n.saturating_sub(1).min(state.deck.len());
        for _ in 0..remove_rest {
            state.deck.remove(0);
        }
    } else {
        for _ in 0..n {
            state.deck.remove(0);
        }
    }
}

fn cast_candidates(
    state: &LineState,
    base: &ManaBase,
    tracked: &BTreeSet<String>,
    db: &CardDb,
    turn: usize,
    cast_turns: &HashMap<String, usize>,
) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for card in &state.hand {
        let name = strip_tapped(card).to_string();
        if db.is_land(&name) {
            continue;
        }
        let is_producer = base.is_producer(&name);
        let is_special = base.is_special(&name);
        let is_tracked = tracked.contains(&name);
        if !(is_producer || is_special || is_tracked) {
            continue;
        }
        if is_tracked && !is_producer && !is_special {
            if let Some(&t) = cast_turns.get(&name) {
                if t <= turn {
                    continue;
                }
            }
        }
        if name == "Chained to the Rocks" && !state.mountain_in_play(db) {
            continue;
        }
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names.sort_by(|a, b| {
        let pa = base.is_special(a) || base.is_producer(a);
        let pb = base.is_special(b) || base.is_producer(b);
        let ca = db.get(a).map(|c| c.cmc).unwrap_or(0.0);
        let cb = db.get(b).map(|c| c.cmc).unwrap_or(0.0);
        (!pa, ca)
            .0
            .cmp(&(!pb, cb).0)
            .then_with(|| ca.partial_cmp(&cb).unwrap_or(std::cmp::Ordering::Equal))
            .then_with(|| a.cmp(b))
    });
    names
}

fn state_key(line: &LineState) -> String {
    let mut hand = line.hand.clone();
    hand.sort();
    let top: Vec<String> = line.deck.iter().take(4).cloned().collect();
    let mut plays = Vec::new();
    for (i, turn_plays) in line.plays.iter().enumerate() {
        let mut sorted = turn_plays.clone();
        sorted.sort();
        plays.push(format!("{}:{}", i + 1, sorted.join(",")));
    }
    format!(
        "H={:?}|D={}:{:?}|P={}",
        hand,
        line.deck.len(),
        top,
        plays.join(";")
    )
}

fn line_score(line: &LineState, base: &ManaBase) -> i64 {
    let mut score = 0i64;
    for play in line.plays.iter().flatten() {
        let name = strip_tapped(play);
        if let Some(entry) = base.entries.get(name) {
            if entry.is_land {
                score += 10;
                if play.starts_with("(Tapped) ") {
                    score -= 3;
                }
            } else if entry.can_produce_any() {
                score += 15;
            }
        }
        if name == "Chained to the Rocks" {
            score -= 4;
        }
        if name == "Courser of Kruphix" || name == "Satyr Wayfinder" {
            score += 6;
        }
    }
    score -= line.hand.len() as i64;
    score
}

fn dedupe_cap(lines: &mut Vec<LineState>, base: &ManaBase, cap: usize) {
    let mut seen = HashSet::new();
    let mut unique = Vec::new();
    for line in lines.drain(..) {
        if seen.insert(state_key(&line)) {
            unique.push(line);
        }
    }
    unique.sort_by_key(|l| std::cmp::Reverse(line_score(l, base)));
    unique.truncate(cap);
    *lines = unique;
}

fn cast_phase(
    line: &LineState,
    turn: usize,
    base: &ManaBase,
    db: &CardDb,
    tracked: &BTreeSet<String>,
    cast_turns: &mut HashMap<String, usize>,
) -> Vec<LineState> {
    let mut stack = vec![(line.clone(), 0usize)];
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    while let Some((state, depth)) = stack.pop() {
        if out.len() >= 48 {
            break;
        }
        if seen.insert(state_key(&state)) {
            out.push(state.clone());
        }
        if depth >= 6 {
            continue;
        }
        let spent = spent_from_plays(&state.plays[turn - 1], db);
        let sources = state.available_sources(turn, base);
        let urborg = state.has_urborg();
        let candidates = cast_candidates(&state, base, tracked, db, turn, cast_turns);
        for name in candidates {
            let Some(card) = db.get(&name) else { continue };
            let cost = ManaPool::parse(&card.mana_cost);
            let combined = cost.add(&spent);
            if !can_pay(&combined, &sources, base, urborg) {
                continue;
            }
            let mut child = state.clone();
            if let Some(pos) = child.hand.iter().position(|c| c == &name) {
                child.hand.remove(pos);
            } else {
                continue;
            }
            child.plays[turn - 1].push(name.clone());
            if let Some(SpellEffect::DigForLand(n)) = base.spell_effects.get(&name) {
                apply_dig(&mut child, *n, db);
            }
            if tracked.contains(&name) {
                cast_turns
                    .entry(name.clone())
                    .and_modify(|t| {
                        if turn < *t {
                            *t = turn;
                        }
                    })
                    .or_insert(turn);
            }
            stack.push((child, depth + 1));
        }
    }
    out.sort_by_key(|l| std::cmp::Reverse(line_score(l, base)));
    out.truncate(24);
    out
}

pub fn checkland_enters_tapped(entry: &ManaEntry, played: &[String], db: &CardDb) -> bool {
    if entry.checks.is_empty() {
        return false;
    }
    let controlled = entry.checks.iter().any(|sub| {
        played.iter().any(|p| {
            db.get(strip_tapped(p))
                .map(|c| c.subtypes.iter().any(|s| s == sub))
                .unwrap_or(false)
        })
    });
    !controlled
}

pub fn valid_fetch_targets(
    deck: &[String],
    entry: &ManaEntry,
    db: &CardDb,
) -> Vec<String> {
    let mut targets = Vec::new();
    for card in deck {
        if targets.contains(card) {
            continue;
        }
        let Some(card_info) = db.get(card) else {
            continue;
        };
        let mut ok = false;
        for color in &entry.fetches {
            let basic = fetch_basic_name(*color);
            if card_info.subtypes.iter().any(|s| s == basic) {
                ok = true;
            }
        }
        if entry.fetch_basic && card_info.supertypes.iter().any(|s| s == "Basic") {
            ok = true;
        }
        if ok {
            targets.push(card.clone());
        }
    }
    targets
}

fn land_drop_branches(
    line: &LineState,
    turn: usize,
    base: &ManaBase,
    db: &CardDb,
    maxturns: usize,
) -> Vec<LineState> {
    let mut candidates: Vec<String> = Vec::new();
    for card in &line.hand {
        if db.is_land(card) && !candidates.contains(card) {
            candidates.push(card.clone());
        }
    }
    let courser = line.has_courser();
    if courser {
        if let Some(top) = line.deck.first() {
            if db.is_land(top) {
                candidates.push("(Top of Deck)".to_string());
            }
        }
    }
    if candidates.is_empty() {
        return vec![line.clone()];
    }
    let mut out = Vec::new();
    for cand in candidates {
        let playing_top = cand == "(Top of Deck)";
        let card_name = if playing_top {
            line.deck.first().cloned().unwrap_or_default()
        } else {
            cand.clone()
        };
        let Some(entry) = base.entries.get(&card_name) else {
            continue;
        };
        if !entry.fetches.is_empty() || entry.fetch_basic {
            let targets = valid_fetch_targets(&line.deck, entry, db);
            for target in targets {
                let mut child = line.clone();
                if playing_top {
                    if child.deck.first().map(|s| s == &card_name).unwrap_or(false) {
                        child.deck.remove(0);
                    }
                    if let Some(pos) = child.deck.iter().rposition(|c| c == &target) {
                        child.deck.remove(pos);
                    }
                } else {
                    if let Some(pos) = child.hand.iter().position(|c| c == &card_name) {
                        child.hand.remove(pos);
                    }
                    if let Some(pos) = child.deck.iter().rposition(|c| c == &target) {
                        child.deck.remove(pos);
                    }
                }
                let played = if entry.fetch_basic {
                    format!("(Tapped) {target}")
                } else {
                    target.clone()
                };
                child.plays[turn - 1].push(played);
                out.push(child.clone());
                if courser && turn < maxturns && !child.deck.is_empty() {
                    let mut scry = child.clone();
                    let top = scry.deck.remove(0);
                    scry.deck.push(top);
                    out.push(scry);
                }
            }
            continue;
        }
        let mut child = line.clone();
        let mut card_to_play = card_name.clone();
        if playing_top {
            if !child.deck.is_empty() {
                child.deck.remove(0);
            }
        } else if let Some(pos) = child.hand.iter().position(|c| c == &card_name) {
            child.hand.remove(pos);
        }
        let played_before: Vec<String> = child.plays.iter().flatten().cloned().collect();
        let tapped = checkland_enters_tapped(entry, &played_before, db);
        if tapped {
            card_to_play = format!("(Tapped) {card_to_play}");
        }
        child.plays[turn - 1].push(card_to_play);
        out.push(child.clone());
        if entry.scry && turn < maxturns && !child.deck.is_empty() {
            let mut scry = child.clone();
            let top = scry.deck.remove(0);
            scry.deck.push(top);
            out.push(scry);
        }
    }
    if out.is_empty() {
        vec![line.clone()]
    } else {
        out
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CardReport {
    pub card: String,
    pub cmc: f64,
    pub drawn: usize,
    pub casts_by_turn: Vec<usize>,
    pub draws_by_turn: Vec<usize>,
    pub probabilities: Vec<Option<f64>>,
}

pub fn card_report(
    name: &str,
    cmc: f64,
    casts_by_turn: Vec<usize>,
    draws_by_turn: Vec<usize>,
) -> CardReport {
    let drawn = draws_by_turn.first().copied().unwrap_or(0);
    let probabilities = casts_by_turn
        .iter()
        .enumerate()
        .map(|(i, &casts)| {
            let draws = draws_by_turn.get(i).copied().unwrap_or(0);
            if draws > 0 {
                Some(casts as f64 / draws as f64)
            } else {
                None
            }
        })
        .collect();
    CardReport {
        card: name.to_string(),
        cmc,
        drawn,
        casts_by_turn,
        draws_by_turn,
        probabilities,
    }
}

pub fn sort_card_reports(cards: &mut Vec<CardReport>) {
    cards.sort_by(|a, b| {
        a.cmc
            .partial_cmp(&b.cmc)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.card.cmp(&b.card))
    });
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RunOutput {
    pub deck_name: Option<String>,
    pub deck_sha256: String,
    pub deck_size: usize,
    pub trials: usize,
    pub maxturns: usize,
    pub on_the_play: bool,
    pub on_the_draw: bool,
    pub mulligans: bool,
    pub seed: u64,
    pub hand_sizes: BTreeMap<u32, usize>,
    pub draws: BTreeMap<String, usize>,
    pub casts: Vec<BTreeMap<String, usize>>,
    pub cards: Vec<CardReport>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<String>,
}

impl RunOutput {
    pub fn report_view(&self) -> ReportView {
        ReportView {
            deck_name: self
                .deck_name
                .clone()
                .unwrap_or_else(|| "deck".to_string()),
            deck_sha256: self.deck_sha256.clone(),
            maxturns: self.maxturns,
            trials: self.trials,
            on_the_draw: self.on_the_draw,
            mulligans: self.mulligans,
            hand_sizes: self.hand_sizes.clone(),
            cards: self.cards.clone(),
            lines: self.lines.clone(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReportView {
    pub deck_name: String,
    pub deck_sha256: String,
    pub maxturns: usize,
    pub trials: usize,
    pub on_the_draw: bool,
    pub mulligans: bool,
    pub hand_sizes: BTreeMap<u32, usize>,
    pub cards: Vec<CardReport>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<String>,
}

pub fn run_simulation(input: &RunInput, db: &CardDb) -> Result<RunOutput, String> {
    let parsed = parse_decklist(&input.code, db)?;
    let base = ManaBase::from_deck(&parsed, db);
    let seed = input.seed.unwrap_or_else(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0)
    });
    let mut rng = Rng::new(seed);
    let maxturns = input.maxturns;
    let trials = input.trials;
    if trials == 0 || maxturns == 0 {
        return Err("trials and maxturns must be positive".to_string());
    }
    let mut nonland: Vec<String> = parsed
        .cards
        .iter()
        .filter(|c| !db.is_land(&c.name))
        .map(|c| c.name.clone())
        .collect();
    nonland.sort();
    let mut draws: BTreeMap<String, usize> =
        nonland.iter().map(|n| (n.clone(), 0)).collect();
    let mut casts: Vec<BTreeMap<String, usize>> = (0..maxturns)
        .map(|_| nonland.iter().map(|n| (n.clone(), 0)).collect())
        .collect();
    let mut hand_sizes: BTreeMap<u32, usize> =
        (4u32..=7).map(|k| (k, 0)).collect();
    let mut lines_log: Vec<String> = Vec::new();

    for trial_idx in 0..trials {
        let mut hand_size = 7usize.min(parsed.deck.len());
        let (mut hand, mut deck) = draw_hand(&parsed.deck, hand_size, &mut rng);
        if input.mulligans {
            loop {
                let lands = hand.iter().filter(|c| db.is_land(c)).count();
                if hand_size > 4 && hand_size <= 7 && should_mulligan(hand_size, lands) {
                    hand_size -= 1;
                    let (h, d) = draw_hand(&parsed.deck, hand_size, &mut rng);
                    hand = h;
                    deck = d;
                } else {
                    break;
                }
            }
        }
        *hand_sizes.entry(hand_size as u32).or_insert(0) += 1;

        let mut tracked: BTreeSet<String> = BTreeSet::new();
        for card in &hand {
            if !db.is_land(card) {
                let cmc = db.get(card).map(|c| c.cmc).unwrap_or(0.0);
                if base.has_ramp || cmc <= maxturns as f64 {
                    tracked.insert(card.clone());
                }
            }
        }
        for card in &tracked {
            if let Some(count) = draws.get_mut(card) {
                *count += 1;
            }
        }

        let mut cast_turns: HashMap<String, usize> = HashMap::new();
        let opening_hand = hand.clone();
        let mut lines = vec![LineState {
            hand: hand.clone(),
            deck: deck.clone(),
            plays: Vec::new(),
        }];
        for turn in 1..=maxturns {
            for line in &mut lines {
                line.plays.push(Vec::new());
            }
            if turn > 1 || input.on_the_draw {
                for line in &mut lines {
                    if !line.deck.is_empty() {
                        let card = line.deck.remove(0);
                        line.hand.push(card);
                    }
                }
            }
            let mut after_casts: Vec<LineState> = Vec::new();
            for line in &lines {
                let mut branches =
                    cast_phase(line, turn, &base, db, &tracked, &mut cast_turns);
                after_casts.append(&mut branches);
            }
            dedupe_cap(&mut after_casts, &base, 16);

            let mut after_land: Vec<LineState> = Vec::new();
            for line in &after_casts {
                let mut branches = land_drop_branches(line, turn, &base, db, maxturns);
                after_land.append(&mut branches);
            }
            dedupe_cap(&mut after_land, &base, 24);

            let mut after_second: Vec<LineState> = Vec::new();
            for line in &after_land {
                let mut branches =
                    cast_phase(line, turn, &base, db, &tracked, &mut cast_turns);
                after_second.append(&mut branches);
            }
            dedupe_cap(&mut after_second, &base, 16);
            lines = after_second;
            if lines.is_empty() {
                break;
            }
        }

        if input.record_lines && trial_idx == 0 {
            lines_log.push(format!("Opening hand: {}", opening_hand.join(", ")));
            lines_log.push(format!(
                "Kept {} cards (mulligans {})",
                hand_size,
                if input.mulligans { "on" } else { "off" }
            ));
            if let Some(best) = lines.iter().max_by_key(|l| line_score(l, &base)) {
                for (i, play) in best.plays.iter().enumerate() {
                    let text = if play.is_empty() {
                        "pass".to_string()
                    } else {
                        play.join("; ")
                    };
                    lines_log.push(format!("Turn {}: {}", i + 1, text));
                }
            }
            let mut tracked_vec: Vec<&String> = tracked.iter().collect();
            tracked_vec.sort();
            for card in tracked_vec {
                let cast = cast_turns
                    .get(card)
                    .map(|t| format!("turn {t}"))
                    .unwrap_or_else(|| "never".to_string());
                lines_log.push(format!("Cast {}: {}", card, cast));
            }
        }

        let mut tracked_vec: Vec<String> = tracked.iter().cloned().collect();
        tracked_vec.sort();
        for card in tracked_vec {
            if let Some(&t) = cast_turns.get(&card) {
                for turn_idx in (t - 1)..maxturns {
                    if let Some(row) = casts.get_mut(turn_idx) {
                        *row.entry(card.clone()).or_insert(0) += 1;
                    }
                }
            }
        }
    }

    let mut cards: Vec<CardReport> = Vec::new();
    for name in &nonland {
        let drawn = *draws.get(name).unwrap_or(&0);
        let casts_by_turn: Vec<usize> = (0..maxturns)
            .map(|i| *casts[i].get(name).unwrap_or(&0))
            .collect();
        let draws_by_turn: Vec<usize> = vec![drawn; maxturns];
        cards.push(card_report(
            name,
            db.get(name).map(|c| c.cmc).unwrap_or(0.0),
            casts_by_turn,
            draws_by_turn,
        ));
    }
    sort_card_reports(&mut cards);

    Ok(RunOutput {
        deck_name: input.deck_name.clone(),
        deck_sha256: sha256_hex(input.code.as_bytes()),
        deck_size: parsed.size,
        trials,
        maxturns,
        on_the_play: !input.on_the_draw,
        on_the_draw: input.on_the_draw,
        mulligans: input.mulligans,
        seed,
        hand_sizes,
        draws,
        casts,
        cards,
        lines: lines_log,
    })
}

// ---------------------------------------------------------------------------
// Report rendering
// ---------------------------------------------------------------------------

pub fn render_report_text(r: &ReportView) -> String {
    let order = if r.on_the_draw {
        "On the Draw"
    } else {
        "On the Play"
    };
    let mut out = String::new();
    out.push_str(&format!(
        "\nFinished running {} - {}. Ran {} trials.\n\n",
        r.deck_name, order, r.trials
    ));
    for (hs, kept) in r.hand_sizes.iter().rev() {
        let pct = if r.trials > 0 {
            *kept as f64 / r.trials as f64 * 100.0
        } else {
            0.0
        };
        out.push_str(&format!(
            "Kept {} hands with {} cards, {:>5.1}%\n",
            kept, hs, pct
        ));
    }
    out.push('\n');
    let maxlen = r.cards.iter().map(|c| c.card.len()).max().unwrap_or(4);
    for c in &r.cards {
        let mut line = format!("{:>width$}", c.card, width = maxlen);
        for i in 0..r.maxturns {
            let casts = *c.casts_by_turn.get(i).unwrap_or(&0);
            let draws = *c.draws_by_turn.get(i).unwrap_or(&0);
            if draws == 0 {
                continue;
            }
            let pct = casts as f64 / draws as f64;
            line.push_str(&format!("  Cast by {}: {:>5.1}%", i + 1, pct * 100.0));
            if let Some(err) = report_ci(casts, draws) {
                line.push_str(&format!("+-{:.1}%", err * 100.0));
            } else {
                line.push_str("        ");
            }
        }
        out.push_str(&line);
        out.push('\n');
    }
    out
}

fn drops_fail(draws: usize, casts: usize) -> f64 {
    draws.saturating_sub(casts) as f64
}

/// Normal-approximation 95% confidence half-width for a binomial proportion.
/// Mirrors the upstream printed uncertainty markers: only emitted when both
/// successes and failures are plentiful (and the rounded half-width is at least
/// 0.05%); otherwise the marker is omitted rather than printed as a placeholder.
fn report_ci(casts: usize, draws: usize) -> Option<f64> {
    if draws == 0 {
        return None;
    }
    let casts_f = casts as f64;
    let draws_f = draws as f64;
    let failures = drops_fail(draws, casts);
    let err = 1.96 * ((casts_f * failures) / draws_f.powi(3)).sqrt();
    if casts >= 5 && failures >= 5.0 && draws >= 30 && err >= 0.0005 {
        Some(err)
    } else {
        None
    }
}

pub fn render_report_html(r: &ReportView) -> String {
    let order = if r.on_the_draw {
        "On the Draw"
    } else {
        "On the Play"
    };
    let mut out = String::new();
    out.push_str(&format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Results for {}</title></head><body><h1>{} - {}</h1><p>Ran {} trials.</p><table><tr><th align=center scope=\"col\">Card</th>",
        escape_html(&r.deck_name),
        escape_html(&r.deck_name),
        order,
        r.trials
    ));
    for i in 1..=r.maxturns {
        out.push_str(&format!("<th align=center width=100 scope=\"col\">Turn{}</th>", i));
    }
    out.push_str("</tr>\n");
    for c in &r.cards {
        out.push_str(&format!("<tr><td align=right>{}</td>", escape_html(&c.card)));
        for i in 0..r.maxturns {
            let casts = *c.casts_by_turn.get(i).unwrap_or(&0);
            let draws = *c.draws_by_turn.get(i).unwrap_or(&0);
            if draws > 0 {
                let pct = (casts as f64 / draws as f64) * 100.0;
                if let Some(err) = report_ci(casts, draws) {
                    out.push_str(&format!(
                        "<td align=center>{:.1}%&plusmn;{:.1}%</td>",
                        pct,
                        err * 100.0
                    ));
                } else {
                    out.push_str(&format!("<td align=center>{:.1}%</td>", pct));
                }
            } else {
                out.push_str("<td align=center></td>");
            }
        }
        out.push_str("</tr>\n");
    }
    out.push_str("</table><hr></body></html>");
    out
}

pub fn render_report_reddit(r: &ReportView) -> String {
    let order = if r.on_the_draw {
        "On the Draw"
    } else {
        "On the Play"
    };
    let mut out = String::new();
    out.push_str(&format!(
        "\nFinished running {} - {}. Ran {} trials.\n\n Card ",
        r.deck_name, order, r.trials
    ));
    for i in 1..=r.maxturns {
        out.push_str(&format!(" | Turn {}", i));
    }
    out.push_str("\n ---");
    for _ in 0..r.maxturns {
        out.push_str("|----");
    }
    out.push('\n');
    for c in &r.cards {
        let mut line = format!(" {} ", c.card);
        for i in 0..r.maxturns {
            let casts = *c.casts_by_turn.get(i).unwrap_or(&0);
            let draws = *c.draws_by_turn.get(i).unwrap_or(&0);
            if draws > 0 {
                let pct = (casts as f64 / draws as f64) * 100.0;
                if let Some(err) = report_ci(casts, draws) {
                    line.push_str(&format!(" | {:.1}%±{:.1}%", pct, err * 100.0));
                } else {
                    line.push_str(&format!(" | {:.1}%", pct));
                }
            } else {
                line.push_str(" | ");
            }
        }
        out.push_str(&line);
        out.push('\n');
    }
    out
}

// ---------------------------------------------------------------------------
// On-curve deck comparison (upstream "Compare some decks that share spells")
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CompareSpell {
    pub card: String,
    pub cmc: f64,
    /// On-curve cast probability (turn == CMC) per deck, in report order.
    pub values: Vec<Option<f64>>,
    pub formatted: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CompareOutput {
    pub object: String,
    pub decks: Vec<String>,
    pub spells: Vec<CompareSpell>,
    pub reddit: String,
}

/// One comparison cell: probability of casting a spell on curve (the turn
/// matching its CMC), with the same ± half-width the upstream comparison table
/// prints. Missing when the spell has no cast-by-CMC data (e.g. CMC > maxturns).
fn compare_cell(card: &CardReport, maxturns: usize) -> (Option<f64>, String, Option<usize>, Option<usize>) {
    let cmc = card.cmc;
    if !cmc.is_finite() || cmc < 1.0 || (cmc.fract()).abs() > 1e-9 {
        return (None, String::new(), None, None);
    }
    let turn = cmc as usize;
    if turn > maxturns {
        return (None, String::new(), None, None);
    }
    let idx = turn - 1;
    let draws = card.draws_by_turn.get(idx).copied().unwrap_or(0);
    if draws == 0 {
        return (None, String::new(), None, None);
    }
    let casts = card.casts_by_turn.get(idx).copied().unwrap_or(0);
    let pct = (casts as f64 / draws as f64) * 100.0;
    let failures = draws.saturating_sub(casts) as f64;
    let err = 1.96 * ((casts as f64 * failures) / (draws as f64).powi(3)).sqrt() * 100.0;
    (
        Some(casts as f64 / draws as f64),
        format!("{:>5.1}%±{:.1}%", pct, err),
        Some(casts),
        Some(draws),
    )
}

/// Compare decks that share spells, reproducing the upstream Reddit-markdown
/// on-curve comparison table (intersection of non-land spell names, sorted by
/// CMC then name, one column per deck).
pub fn compare_decks(reports: &[ReportView]) -> CompareOutput {
    let decks: Vec<String> = reports.iter().map(|r| r.deck_name.clone()).collect();
    let mut spells: Vec<CompareSpell> = Vec::new();
    if reports.len() >= 2 {
        let first = &reports[0];
        for card in &first.cards {
            let in_all = reports[1..]
                .iter()
                .all(|r| r.cards.iter().any(|c| c.card == card.card));
            if !in_all {
                continue;
            }
            let mut values = Vec::new();
            let mut formatted = Vec::new();
            for r in reports {
                let entry = r.cards.iter().find(|c| c.card == card.card);
                let (prob, text) = match entry {
                    Some(c) => {
                        let (p, t, _, _) = compare_cell(c, r.maxturns);
                        (p, t)
                    }
                    None => (None, String::new()),
                };
                values.push(prob);
                formatted.push(text);
            }
            spells.push(CompareSpell {
                card: card.card.clone(),
                cmc: card.cmc,
                values,
                formatted,
            });
        }
        spells.sort_by(|a, b| {
            a.cmc
                .partial_cmp(&b.cmc)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.card.cmp(&b.card))
        });
    }
    let mut reddit = String::new();
    reddit.push_str("\nThe following percentages are for casts **on curve**, i.e. cast the turn of their CMC.\n\n");
    reddit.push_str("Spell");
    for deck in &decks {
        reddit.push_str(&format!(" | {}", deck));
    }
    reddit.push_str("\n----");
    for _ in &decks {
        reddit.push_str("|----");
    }
    reddit.push('\n');
    for spell in &spells {
        reddit.push_str(&spell.card);
        for cell in &spell.formatted {
            if cell.is_empty() {
                reddit.push_str(" | ");
            } else {
                reddit.push_str(&format!(" | {}", cell));
            }
        }
        reddit.push('\n');
    }
    reddit.push('\n');
    CompareOutput {
        object: "comparison".to_string(),
        decks,
        spells,
        reddit,
    }
}

pub fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests;
