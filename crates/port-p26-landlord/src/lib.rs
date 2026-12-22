//! P26 — clean-room landlord + mtgoncurve parity core.
//!
//! Single-binary behavior port of the user-visible MTG on-curve simulation:
//! Arena/text deck parsing with `#X`/`#T`/`#M` modifiers, embedded clean-room
//! card catalogue, London mulligan / draw simulation, spell castability
//! probabilities, land/mana-source statistics, shareable permalinks and
//! analysis/inspection reports. No upstream source or Scryfall bulk data is
//! copied; the embedded catalogue is a small authored fixture.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::hash::{Hash, Hasher};

pub const PORT_ID: &str = "p26-landlord";
pub const ATTRIBUTION: &str = "Clean-room behavior port of mtgoncurve/landlord and mtgoncurve.com (MIT upstream reference; no upstream code or data copied).";
pub const FIXTURE_CARDS: &str = include_str!("../fixtures/cards.json");
pub const FIXTURE_DECK: &str = include_str!("../fixtures/deck-sample.txt");
pub const FIXTURE_ADVANCED_DECK: &str = include_str!("../fixtures/deck-advanced.txt");
pub const FIXTURE_EXPECTED_PERMALINK: &str = include_str!("../fixtures/expected-permalink.json");
pub const MIGRATION_SQL: &str = include_str!("../migrations/0001_init.sql");

pub const ASSUMPTIONS: &[&str] = &[
    "The only card draw comes from the draw step at the beginning of each turn.",
    "Only lands in the Mana Sources table (plus cards forced with #M) pay mana costs.",
    "All mana sources enter untapped and are available the turn they are in hand.",
    "Cost-changing abilities such as convoke or delve are not simulated.",
    "Mulligan-altering abilities such as Serum Powder are not simulated.",
    "Starting-hand-size changes, extra opening cards, Phyrexian mana and Arena best-of-one hands are not simulated.",
    "The simulation models the London mulligan, multi-color costs, hybrid mana and lands that produce several colors.",
];

pub fn fixture_hashes() -> Vec<(String, String, usize)> {
    [
        ("fixtures/cards.json", FIXTURE_CARDS),
        ("fixtures/deck-sample.txt", FIXTURE_DECK),
        ("fixtures/deck-advanced.txt", FIXTURE_ADVANCED_DECK),
        ("fixtures/expected-permalink.json", FIXTURE_EXPECTED_PERMALINK),
        ("migrations/0001_init.sql", MIGRATION_SQL),
    ]
    .iter()
    .map(|(name, text)| {
        (
            name.to_string(),
            port_core::sha256_hex(text.as_bytes()),
            text.len(),
        )
    })
    .collect()
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeckError {
    pub code: &'static str,
    pub message: String,
}

impl DeckError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for DeckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for DeckError {}

// ---------------------------------------------------------------------------
// Mana costs and card kinds
// ---------------------------------------------------------------------------

/// Field order matches the upstream JSON schema: bits,r,w,b,u,g,c.
#[derive(Default, Debug, Clone, Copy, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ManaCost {
    pub bits: u8,
    pub r: u8,
    pub w: u8,
    pub b: u8,
    pub u: u8,
    pub g: u8,
    pub c: u8,
}

impl ManaCost {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_rgbuwc(r: u8, g: u8, b: u8, u: u8, w: u8, c: u8) -> Self {
        Self {
            bits: signature(r, g, b, u, w, c),
            r,
            w,
            b,
            u,
            g,
            c,
        }
    }

    pub fn cmc(self) -> u8 {
        self.r + self.w + self.b + self.u + self.g + self.c
    }

    pub fn update_bits(mut self) -> Self {
        self.bits = signature(self.r, self.g, self.b, self.u, self.w, self.c);
        self
    }

    pub fn pips(&self) -> Vec<u8> {
        // 0=R, 1=G, 2=B, 3=U, 4=W, 5=C (generic)
        let mut out = Vec::with_capacity(self.cmc() as usize);
        out.extend(std::iter::repeat(0).take(self.r as usize));
        out.extend(std::iter::repeat(1).take(self.g as usize));
        out.extend(std::iter::repeat(2).take(self.b as usize));
        out.extend(std::iter::repeat(3).take(self.u as usize));
        out.extend(std::iter::repeat(4).take(self.w as usize));
        out.extend(std::iter::repeat(5).take(self.c as usize));
        out
    }
}

fn signature(r: u8, g: u8, b: u8, u: u8, w: u8, c: u8) -> u8 {
    (std::cmp::min(1, r) << 0 & 0b0000_0001)
        | (std::cmp::min(1, g) << 1 & 0b0000_0010)
        | (std::cmp::min(1, b) << 2 & 0b0000_0100)
        | (std::cmp::min(1, u) << 3 & 0b0000_1000)
        | (std::cmp::min(1, w) << 4 & 0b0001_0000)
        | (std::cmp::min(1, c) << 5 & 0b0010_0000)
}

/// Parse a `{...}` mana cost into every valid color combination. Hybrid
/// symbols yield one cost per branch; `{X}` defaults to one colorless pip and
/// numeric symbols contribute that many colorless pips.
pub fn mana_costs_from_str(mana_cost_str: &str) -> Vec<ManaCost> {
    let symbols = mana_cost_symbols_from_str(mana_cost_str);
    let mut results = HashSet::new();
    mana_costs_from_str_recur(&mut results, ManaCost::new(), &symbols, 0);
    let mut out: Vec<ManaCost> = results.into_iter().collect();
    out.sort();
    out
}

fn mana_costs_from_str_recur(
    results: &mut HashSet<ManaCost>,
    current: ManaCost,
    symbols: &[(ManaCost, Option<ManaCost>)],
    idx: usize,
) {
    if symbols.len() <= idx {
        results.insert(current.update_bits());
        return;
    }
    let mut left = symbols[idx].0;
    left.r += current.r;
    left.g += current.g;
    left.b += current.b;
    left.u += current.u;
    left.w += current.w;
    left.c += current.c;
    mana_costs_from_str_recur(results, left, symbols, idx + 1);
    if let Some(mut right) = symbols[idx].1 {
        right.r += current.r;
        right.g += current.g;
        right.b += current.b;
        right.u += current.u;
        right.w += current.w;
        right.c += current.c;
        mana_costs_from_str_recur(results, right, symbols, idx + 1);
    }
}

fn color_pip(sigil: &str) -> ManaCost {
    let count = sigil.parse::<u8>().unwrap_or(1);
    let first = sigil.chars().next().unwrap_or('C');
    match first {
        'B' => ManaCost::from_rgbuwc(0, 0, count, 0, 0, 0),
        'U' => ManaCost::from_rgbuwc(0, 0, 0, count, 0, 0),
        'G' => ManaCost::from_rgbuwc(0, count, 0, 0, 0, 0),
        'R' => ManaCost::from_rgbuwc(count, 0, 0, 0, 0, 0),
        'W' => ManaCost::from_rgbuwc(0, 0, 0, 0, count, 0),
        _ => ManaCost::from_rgbuwc(0, 0, 0, 0, 0, count),
    }
}

fn mana_cost_symbols_from_str(mana_cost_str: &str) -> Vec<(ManaCost, Option<ManaCost>)> {
    let mut sigil = String::new();
    let mut symbols: Vec<(ManaCost, Option<ManaCost>)> = Vec::new();
    let mut right_pending = false;
    let mut idx = 0usize;
    for ch in mana_cost_str.chars() {
        match ch {
            '{' => {
                sigil.clear();
                symbols.push((ManaCost::new(), None));
                idx = symbols.len() - 1;
                right_pending = false;
            }
            '/' | '\\' => {
                symbols[idx].0 = color_pip(&sigil);
                right_pending = true;
                sigil.clear();
            }
            '}' => {
                let pip = color_pip(&sigil);
                if right_pending {
                    symbols[idx].1 = Some(pip);
                } else {
                    symbols[idx].0 = pip;
                }
                sigil.clear();
                right_pending = false;
            }
            c => sigil.push(c),
        }
    }
    symbols
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
pub enum CardKind {
    BasicLand,
    TapLand,
    CheckLand,
    ShockLand,
    OtherLand,
    ForcedLand,
    Creature,
    Spell,
    Enchantment,
    Instant,
    Planeswalker,
    Sorcery,
    Artifact,
    #[default]
    Unknown,
}

impl CardKind {
    pub fn is_land(self) -> bool {
        matches!(
            self,
            Self::BasicLand | Self::TapLand | Self::CheckLand | Self::ShockLand | Self::OtherLand | Self::ForcedLand
        )
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::BasicLand => "BasicLand",
            Self::TapLand => "TapLand",
            Self::CheckLand => "CheckLand",
            Self::ShockLand => "ShockLand",
            Self::OtherLand => "OtherLand",
            Self::ForcedLand => "ForcedLand",
            Self::Creature => "Creature",
            Self::Spell => "Spell",
            Self::Enchantment => "Enchantment",
            Self::Instant => "Instant",
            Self::Planeswalker => "Planeswalker",
            Self::Sorcery => "Sorcery",
            Self::Artifact => "Artifact",
            Self::Unknown => "Unknown",
        }
    }
}

// ---------------------------------------------------------------------------
// Card catalogue
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Card {
    pub name: String,
    pub oracle_id: String,
    pub mana_cost_string: String,
    pub image_uri: String,
    pub kind: CardKind,
    pub hash: u64,
    pub turn: u8,
    pub mana_cost: ManaCost,
    pub all_mana_costs: Vec<ManaCost>,
    pub arena_id: u64,
    pub rarity: String,
    pub set: String,
    pub is_face: bool,
}

impl Card {
    pub fn is_land(&self) -> bool {
        self.kind.is_land()
    }
}

pub fn name_hash(name: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    name.hash(&mut hasher);
    hasher.finish()
}

#[derive(Clone, Debug, Default)]
pub struct CardDb {
    cards: Vec<Card>,
    by_name: HashMap<String, usize>,
}

impl CardDb {
    pub fn from_cards(mut cards: Vec<Card>) -> Self {
        cards.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        // Keep the first occurrence of every card name, mirroring collection
        // binary-search lookup by lowercase name.
        let mut deduped: Vec<Card> = Vec::with_capacity(cards.len());
        let mut seen: HashSet<String> = HashSet::new();
        for card in cards {
            let key = card.name.to_lowercase();
            if seen.insert(key) {
                deduped.push(card);
            }
        }
        let mut by_name = HashMap::new();
        for (idx, card) in deduped.iter().enumerate() {
            let key = card.name.to_lowercase();
            by_name.insert(key.clone(), idx);
            if let Some((left, _)) = card.name.split_once("//") {
                let left_key = left.trim().to_lowercase();
                if !left_key.is_empty() {
                    by_name.entry(left_key).or_insert(idx);
                }
            }
        }
        Self {
            cards: deduped,
            by_name,
        }
    }

    pub fn embedded() -> Result<Self, String> {
        Ok(Self::from_cards(parse_scryfall_cards(FIXTURE_CARDS)?))
    }

    pub fn cards(&self) -> &[Card] {
        &self.cards
    }

    pub fn len(&self) -> usize {
        self.cards.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cards.is_empty()
    }

    pub fn card_from_name(&self, name: &str) -> Option<&Card> {
        let key = name.trim().to_lowercase();
        self.by_name.get(&key).map(|idx| &self.cards[*idx])
    }

    pub fn find(&self, name: &str) -> Option<&Card> {
        if let Some(card) = self.card_from_name(name) {
            return Some(card);
        }
        name.split_once("//")
            .and_then(|(left, _)| self.card_from_name(left.trim()))
    }
}

fn card_to_card(value: &Value, is_face: bool) -> Option<Card> {
    let name = value.get("name")?.as_str()?.trim().to_string();
    if name.is_empty() {
        return None;
    }
    if let Some(legalities) = value.get("legalities").and_then(|v| v.as_object()) {
        if !legalities.is_empty()
            && legalities
                .values()
                .all(|v| v.as_str().map(|s| s == "not_legal").unwrap_or(false))
        {
            return None;
        }
    }
    let mana_cost_string = value
        .get("mana_cost")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let type_line = value
        .get("type_line")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let oracle_text = value
        .get("oracle_text")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let oracle_lower = oracle_text.to_lowercase();
    let color_identity: Vec<String> = value
        .get("color_identity")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_ascii_uppercase()))
                .collect()
        })
        .unwrap_or_default();
    let is_land = type_line.contains("Land");
    let (kind, mana_cost, all_mana_costs) = if is_land {
        let any_color = oracle_lower.contains("add one mana of any color")
            && !oracle_lower.contains("spend this mana only");
        let prod = |c: &str| -> u8 {
            if color_identity.iter().any(|x| x == c)
                || (c == "C" && color_identity.is_empty())
                || any_color
            {
                1
            } else {
                0
            }
        };
        let cost = ManaCost::from_rgbuwc(
            prod("R"),
            prod("G"),
            prod("B"),
            prod("U"),
            prod("W"),
            prod("C"),
        );
        let is_shock = oracle_lower.contains("you may pay 2 life");
        let is_check = oracle_lower.contains("enters the battlefield tapped unless you control a")
            || oracle_lower.contains("enters tapped unless you control a");
        let is_tap = oracle_lower.contains("enters the battlefield tapped")
            || oracle_lower.contains("enters tapped");
        let is_basic = type_line.to_lowercase().contains("basic land");
        let kind = if is_shock {
            CardKind::ShockLand
        } else if is_check {
            CardKind::CheckLand
        } else if is_tap {
            CardKind::TapLand
        } else if is_basic {
            CardKind::BasicLand
        } else {
            CardKind::OtherLand
        };
        (kind, cost, vec![cost])
    } else {
        let costs = mana_costs_from_str(&mana_cost_string);
        let first = costs.first().copied().unwrap_or_default();
        let cost = ManaCost::from_rgbuwc(first.r, first.g, first.b, first.u, first.w, first.c);
        (CardKind::Unknown, cost, costs)
    };
    let turn = std::cmp::max(1, mana_cost.cmc());
    let image_uri = value
        .get("image_uris")
        .and_then(|v| v.get("normal"))
        .and_then(|v| v.as_str())
        .or_else(|| {
            value
                .get("card_faces")
                .and_then(|v| v.as_array())
                .and_then(|arr| arr.first())
                .and_then(|face| face.get("image_uris"))
                .and_then(|v| v.get("normal"))
                .and_then(|v| v.as_str())
        })
        .unwrap_or("")
        .to_string();
    Some(Card {
        hash: name_hash(&name),
        name,
        oracle_id: value
            .get("oracle_id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        mana_cost_string,
        image_uri,
        kind,
        turn,
        mana_cost,
        all_mana_costs,
        arena_id: value.get("arena_id").and_then(|v| v.as_u64()).unwrap_or(0),
        rarity: value
            .get("rarity")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string(),
        set: value
            .get("set")
            .and_then(|v| v.as_str())
            .unwrap_or("UNKNOWN")
            .to_string(),
        is_face,
    })
}

/// Parse a Scryfall bulk-Oracle-shaped JSON snapshot (array, or an object with
/// `data`/`cards` array). Token cards whose legalities are all `not_legal` are
/// filtered out; card faces are flattened with parent metadata, as upstream's
/// Scryfall converter does. No network access happens here.
pub fn parse_scryfall_cards(raw: &str) -> Result<Vec<Card>, String> {
    let value: Value = serde_json::from_str(raw).map_err(|e| format!("bad_cards_json: {e}"))?;
    let array = if let Some(arr) = value.as_array() {
        arr.clone()
    } else if let Some(arr) = value.get("data").and_then(|v| v.as_array()) {
        arr.clone()
    } else if let Some(arr) = value.get("cards").and_then(|v| v.as_array()) {
        arr.clone()
    } else if value.get("name").is_some() {
        vec![value.clone()]
    } else {
        return Err("bad_cards_json: expected an array of cards or {data:[...]}".to_string());
    };
    let mut out = Vec::new();
    for item in array {
        let Some(card) = card_to_card(&item, false) else {
            continue;
        };
        let parent_image = card.image_uri.clone();
        let parent_color_identity = item.get("color_identity").cloned();
        let parent_set = card.set.clone();
        let parent_oracle = card.oracle_id.clone();
        let parent_rarity = card.rarity.clone();
        out.push(card);
        if let Some(faces) = item.get("card_faces").and_then(|v| v.as_array()) {
            for face in faces {
                let mut face_value = face.clone();
                if let Some(obj) = face_value.as_object_mut() {
                    if !obj.contains_key("color_identity") {
                        if let Some(ci) = &parent_color_identity {
                            obj.insert("color_identity".to_string(), ci.clone());
                        }
                    }
                    if !obj.contains_key("set") {
                        obj.insert("set".to_string(), Value::String(parent_set.clone()));
                    }
                    if !obj.contains_key("oracle_id") {
                        obj.insert("oracle_id".to_string(), Value::String(parent_oracle.clone()));
                    }
                    if !obj.contains_key("rarity") {
                        obj.insert("rarity".to_string(), Value::String(parent_rarity.clone()));
                    }
                    if face
                        .get("image_uris")
                        .and_then(|v| v.get("normal"))
                        .and_then(|v| v.as_str())
                        .is_none()
                        && !parent_image.is_empty()
                    {
                        obj.insert(
                            "image_uris".to_string(),
                            serde_json::json!({"normal": parent_image}),
                        );
                    }
                }
                if let Some(face_card) = card_to_card(&face_value, true) {
                    if !out
                        .iter()
                        .any(|c| c.name.to_lowercase() == face_card.name.to_lowercase())
                    {
                        out.push(face_card);
                    }
                }
            }
        }
    }
    if out.is_empty() {
        return Err("bad_cards_json: no usable cards found".to_string());
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Deck parsing
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeckCard {
    pub card: Card,
    pub count: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Deck {
    pub cards: Vec<DeckCard>,
    pub card_count: usize,
}

impl Deck {
    pub fn len(&self) -> usize {
        self.card_count
    }

    pub fn is_empty(&self) -> bool {
        self.card_count == 0
    }
}

#[derive(Default, Debug, Clone)]
struct Modifiers {
    x: Option<u8>,
    t: Option<u8>,
    m: Option<String>,
}

fn parse_u8(text: &str, what: &str, line: &str) -> Result<u8, DeckError> {
    text.parse::<u8>()
        .map_err(|_| DeckError::new("bad_deckcode", format!("Cannot parse {what} value from deck list line: {line}")))
}

/// Split a card line into the name portion and the trailing `#X = n`,
/// `#T = n`, `#M = {..}` modifiers. Modifiers may appear with or without `#`.
fn extract_modifiers(rest: &str, original_line: &str) -> Result<(String, Modifiers), DeckError> {
    let bytes = rest.as_bytes();
    let len = bytes.len();
    let mut marker_start = None;
    let mut i = 0usize;
    while i < len {
        if !rest.is_char_boundary(i) {
            i += 1;
            continue;
        }
        let ch = bytes[i] as char;
        let is_hash = ch == '#';
        let mut j = if is_hash { i + 1 } else { i };
        if !is_hash {
            if !matches!(ch, 'x' | 'X' | 't' | 'T' | 'm' | 'M') {
                i += 1;
                continue;
            }
            let prev_boundary_ok = i == 0
                || rest[..i]
                    .chars()
                    .next_back()
                    .map(|c| c.is_whitespace())
                    .unwrap_or(true);
            if !prev_boundary_ok {
                i += 1;
                continue;
            }
        }
        while j < len && (bytes[j] as char).is_ascii_whitespace() {
            j += 1;
        }
        if j >= len {
            i += 1;
            continue;
        }
        let letter = (bytes[j] as char).to_ascii_uppercase();
        if !matches!(letter, 'X' | 'T' | 'M') {
            i += 1;
            continue;
        }
        j += 1;
        while j < len && (bytes[j] as char).is_ascii_whitespace() {
            j += 1;
        }
        if j < len && bytes[j] == b'=' {
            marker_start = Some(i);
            break;
        }
        i += 1;
    }

    let Some(start) = marker_start else {
        return Ok((rest.trim().to_string(), Modifiers::default()));
    };
    let name = rest[..start].trim().to_string();
    if name.is_empty() {
        return Err(DeckError::new(
            "bad_deckcode",
            format!("Cannot regex capture deck list line: {original_line}"),
        ));
    }
    let mut mods = Modifiers::default();
    let mut pos = start;
    while pos < len {
        while pos < len && (bytes[pos] as char).is_ascii_whitespace() {
            pos += 1;
        }
        if pos < len && bytes[pos] == b'#' {
            pos += 1;
            while pos < len && (bytes[pos] as char).is_ascii_whitespace() {
                pos += 1;
            }
        }
        if pos >= len {
            break;
        }
        let letter = (bytes[pos] as char).to_ascii_uppercase();
        if !matches!(letter, 'X' | 'T' | 'M') {
            return Err(DeckError::new(
                "bad_deckcode",
                format!("Cannot regex capture deck list line: {original_line}"),
            ));
        }
        pos += 1;
        while pos < len && (bytes[pos] as char).is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= len || bytes[pos] != b'=' {
            return Err(DeckError::new(
                "bad_deckcode",
                format!("Cannot regex capture deck list line: {original_line}"),
            ));
        }
        pos += 1;
        while pos < len && (bytes[pos] as char).is_ascii_whitespace() {
            pos += 1;
        }
        let value_start = pos;
        match letter {
            'X' | 'T' => {
                while pos < len && (bytes[pos] as char).is_ascii_digit() {
                    pos += 1;
                }
                let raw = &rest[value_start..pos];
                if raw.is_empty() {
                    return Err(DeckError::new(
                        "bad_deckcode",
                        format!("Cannot parse {letter}= value from deck list line: {original_line}"),
                    ));
                }
                let val = parse_u8(raw, &format!("{letter}="), original_line)?;
                if letter == 'X' {
                    mods.x = Some(val);
                } else {
                    mods.t = Some(val);
                }
            }
            'M' => {
                while pos < len {
                    let c = bytes[pos] as char;
                    if c.is_ascii_alphanumeric() || c == '{' || c == '}' {
                        pos += 1;
                    } else {
                        break;
                    }
                }
                let raw = &rest[value_start..pos];
                if raw.is_empty() {
                    return Err(DeckError::new(
                        "bad_deckcode",
                        format!("Cannot regex capture deck list line: {original_line}"),
                    ));
                }
                mods.m = Some(raw.to_string());
            }
            _ => unreachable!(),
        }
    }
    Ok((name, mods))
}

fn strip_set_collector(name: &str) -> (String, Option<String>) {
    let text = name.trim();
    if let Some(rp) = text.rfind(')') {
        if let Some(lp) = text[..rp].rfind('(') {
            let inside = text[lp + 1..rp].trim();
            let after = text[rp + 1..].trim();
            let set_ok = !inside.is_empty() && inside.chars().all(|c| c.is_ascii_alphanumeric());
            let collector_ok = after.is_empty() || after.chars().all(|c| c.is_ascii_digit());
            let prefix = text[..lp].trim();
            if set_ok && collector_ok && !prefix.is_empty() {
                return (prefix.to_string(), Some(inside.to_string()));
            }
        }
    }
    (text.to_string(), None)
}

fn parse_deck_line(line: &str, db: &CardDb) -> Result<(Card, usize), DeckError> {
    let trimmed = line.trim();
    let bytes = trimmed.as_bytes();
    let mut idx = 0usize;
    while idx < bytes.len() && (bytes[idx] as char).is_ascii_digit() {
        idx += 1;
    }
    if idx == 0 || idx >= bytes.len() || !(bytes[idx] as char).is_ascii_whitespace() {
        return Err(DeckError::new(
            "bad_deckcode",
            format!("Cannot regex capture deck list line: {line}"),
        ));
    }
    let amount = trimmed[..idx]
        .parse::<usize>()
        .map_err(|_| DeckError::new("bad_deckcode", format!("Cannot parse usize card amount from deck list line: {line}")))?;
    if amount == 0 {
        return Err(DeckError::new(
            "bad_deckcode",
            format!("Card amount must be positive on deck list line: {line}"),
        ));
    }
    let rest = trimmed[idx..].trim_start();
    let (name_with_set, mods) = extract_modifiers(rest, line)?;
    let (name, set) = strip_set_collector(&name_with_set);
    if name.is_empty() {
        return Err(DeckError::new(
            "bad_deckcode",
            format!("Cannot parse card name from deck list line: {line}"),
        ));
    }
    let lookup_name = name.split_once("//").map(|(left, _)| left.trim()).unwrap_or(name.as_str());
    let mut card = db
        .find(lookup_name)
        .or_else(|| db.find(&name))
        .ok_or_else(|| {
            DeckError::new(
                "bad_card_name",
                format!("Cannot find card named \"{name}\" in collection"),
            )
        })?
        .clone();
    if let Some(set_code) = set {
        card.set = set_code;
    }
    if let Some(x_val) = mods.x {
        if card.mana_cost_string.contains('X') || card.mana_cost_string.contains('x') {
            card.mana_cost.c = x_val;
            card.all_mana_costs.iter_mut().for_each(|cost| cost.c = x_val);
            card.mana_cost_string = card
                .mana_cost_string
                .replace('X', &x_val.to_string())
                .replace('x', &x_val.to_string());
            card.turn = card.mana_cost.cmc();
        }
    }
    if let Some(m_val) = mods.m {
        let costs = mana_costs_from_str(&m_val);
        let first = costs.first().copied().unwrap_or_default();
        if first.cmc() == 0 && !m_val.contains("{0}") {
            return Err(DeckError::new(
                "bad_deckcode",
                format!("Problematic mana cost ('M = ') specifed at line {line}"),
            ));
        }
        card.mana_cost = first;
        card.all_mana_costs = costs;
        card.turn = card.mana_cost.cmc();
        card.kind = CardKind::ForcedLand;
    }
    if let Some(t_val) = mods.t {
        card.turn = card.turn.saturating_add(t_val);
    }
    Ok((card, amount))
}

/// Parse an Arena/text deck list. Supports `4 Name (SET) 123` lines, comments,
/// `Deck`/`Commander`/`Companion`/`Sideboard`/`Maybeboard` headers, blank-line
/// main-deck termination, duplicate-name merging and `#X`/`#T`/`#M` modifiers.
pub fn parse_deck_list(list: &str, db: &CardDb) -> Result<Deck, DeckError> {
    if list.trim().is_empty() {
        return Err(DeckError::new("empty_deckcode", "Deck list is empty"));
    }
    let mut order: Vec<String> = Vec::new();
    let mut merged: HashMap<String, DeckCard> = HashMap::new();
    let mut looking_for_deck_line = false;
    for line in list.trim().lines() {
        let trimmed = line.trim();
        let lower = trimmed.to_lowercase();
        if lower == "deck" {
            looking_for_deck_line = false;
            continue;
        }
        if lower == "commander" || lower == "companion" {
            looking_for_deck_line = true;
            continue;
        }
        if lower == "sideboard" || lower == "maybeboard" {
            break;
        }
        if trimmed.starts_with('#') {
            continue;
        }
        if looking_for_deck_line {
            continue;
        }
        if trimmed.is_empty() {
            break;
        }
        let (card, count) = parse_deck_line(trimmed, db)?;
        let key = card.name.to_lowercase();
        if let Some(existing) = merged.get_mut(&key) {
            existing.count += count;
        } else {
            order.push(key.clone());
            merged.insert(key, DeckCard { card, count });
        }
    }
    let mut cards: Vec<DeckCard> = order
        .into_iter()
        .filter_map(|key| merged.remove(&key))
        .collect();
    cards.sort_by(|a, b| a.card.name.cmp(&b.card.name));
    let card_count = cards.iter().map(|c| c.count).sum();
    if card_count == 0 {
        return Err(DeckError::new("empty_deckcode", "Deck list is empty"));
    }
    Ok(Deck { cards, card_count })
}

pub fn parse_cards_to_keep(text: &str) -> Vec<Vec<String>> {
    let mut groups: Vec<Vec<String>> = Vec::new();
    let mut current: Vec<String> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if !current.is_empty() {
                groups.push(std::mem::take(&mut current));
            }
        } else {
            current.push(trimmed.to_string());
        }
    }
    if !current.is_empty() {
        groups.push(current);
    }
    groups
}

// ---------------------------------------------------------------------------
// Simulation
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SimCard {
    pub hash: u64,
    pub kind: CardKind,
    pub mana_cost: ManaCost,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Hand {
    pub opening: Vec<SimCard>,
    pub draws: Vec<SimCard>,
    pub starting_hand_size: usize,
    pub opening_hand_size: usize,
    pub mulligan_count: usize,
}

#[derive(Debug, Copy, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct AutoTapResult {
    pub paid: bool,
    pub cmc: bool,
    pub in_opening_hand: bool,
    pub in_draw_hand: bool,
}

impl Hand {
    pub fn from_opening_and_draws(opening: &[&Card], draws: &[&Card]) -> Self {
        let opening_cards = opening
            .iter()
            .map(|c| SimCard {
                hash: c.hash,
                kind: c.kind,
                mana_cost: c.mana_cost,
            })
            .collect();
        let draw_cards = draws
            .iter()
            .map(|c| SimCard {
                hash: c.hash,
                kind: c.kind,
                mana_cost: c.mana_cost,
            })
            .collect();
        Self {
            opening: opening_cards,
            draws: draw_cards,
            starting_hand_size: 7,
            opening_hand_size: opening.len(),
            mulligan_count: 7usize.saturating_sub(opening.len()),
        }
    }

    /// Attempt to pay `goal`'s mana cost by `turn` with the lands in opening
    /// hand plus draws available by that turn.
    pub fn auto_tap(&self, goal: &SimCard, turn: usize, on_the_play: bool) -> AutoTapResult {
        let draw_count = if on_the_play {
            turn.saturating_sub(1)
        } else {
            turn
        };
        let draw_slice = &self.draws[..std::cmp::min(draw_count, self.draws.len())];
        let in_opening_hand = self.opening.iter().any(|c| c.hash == goal.hash);
        let in_draw_hand = draw_slice.iter().any(|c| c.hash == goal.hash);
        let mut lands: Vec<&SimCard> = Vec::new();
        for card in &self.opening {
            if card.kind.is_land() {
                lands.push(card);
            }
        }
        for card in draw_slice {
            if card.kind.is_land() {
                lands.push(card);
            }
        }
        let pip_count = goal.mana_cost.cmc() as usize;
        if lands.len() < pip_count {
            return AutoTapResult {
                paid: false,
                cmc: false,
                in_opening_hand,
                in_draw_hand,
            };
        }
        let paid = can_pay_cost(&goal.mana_cost, &lands);
        AutoTapResult {
            paid,
            cmc: true,
            in_opening_hand,
            in_draw_hand,
        }
    }
}

fn can_pay_cost(cost: &ManaCost, lands: &[&SimCard]) -> bool {
    let pips = cost.pips();
    if pips.is_empty() {
        return true;
    }
    if lands.len() < pips.len() {
        return false;
    }
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); pips.len()];
    for (pi, color) in pips.iter().enumerate() {
        for (li, land) in lands.iter().enumerate() {
            let ok = match color {
                0 => land.mana_cost.r > 0,
                1 => land.mana_cost.g > 0,
                2 => land.mana_cost.b > 0,
                3 => land.mana_cost.u > 0,
                4 => land.mana_cost.w > 0,
                _ => true,
            };
            if ok {
                adj[pi].push(li);
            }
        }
    }
    let mut match_land: Vec<Option<usize>> = vec![None; lands.len()];
    let mut matched = 0usize;
    for pi in 0..pips.len() {
        let mut seen = vec![false; lands.len()];
        if augment(pi, &adj, &mut seen, &mut match_land) {
            matched += 1;
        }
    }
    matched == pips.len()
}

fn augment(
    pip: usize,
    adj: &[Vec<usize>],
    seen: &mut [bool],
    match_land: &mut [Option<usize>],
) -> bool {
    for &land in &adj[pip] {
        if seen[land] {
            continue;
        }
        seen[land] = true;
        if match_land[land].is_none() || augment(match_land[land].unwrap(), adj, seen, match_land) {
            match_land[land] = Some(pip);
            return true;
        }
    }
    false
}

struct Rng64 {
    state: u64,
}

impl Rng64 {
    fn new(seed: u64) -> Self {
        Self {
            state: seed.wrapping_add(0x9E37_79B9_7F4A_7C15),
        }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn gen_range(&mut self, n: u64) -> u64 {
        if n <= 1 {
            return 0;
        }
        let zone = u64::MAX - (u64::MAX % n);
        loop {
            let v = self.next_u64();
            if v < zone {
                return v % n;
            }
        }
    }
}

fn entropy_seed() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x1234_5678);
    let c = COUNTER.fetch_add(1, Ordering::Relaxed);
    nanos ^ (c.wrapping_mul(0x9E37_79B9_7F4A_7C15)) ^ 0xA5A5_5A5A_1357_2468
}

fn london_simulate(
    norm: &NormalizedRun,
    rng: &mut Rng64,
    flat_deck: &[SimCard],
    draws: usize,
) -> Hand {
    let deck_size = flat_deck.len();
    let starting_hand_size = std::cmp::min(norm.initial_hand_size, deck_size);
    let mulligan_down_to = std::cmp::min(norm.mulligan_down_to, starting_hand_size);
    let max_mulligan_rounds = starting_hand_size.saturating_sub(mulligan_down_to) + 1;
    let cards_to_draw = std::cmp::min(
        starting_hand_size + draws + max_mulligan_rounds,
        deck_size,
    );
    let land_filter: HashSet<usize> = norm.mulligan_on_lands.iter().copied().collect();

    for round in 0..max_mulligan_rounds {
        // Sample a uniformly random ordered subset of `cards_to_draw` cards.
        let mut indices: Vec<usize> = (0..deck_size).collect();
        let mut shuffled: Vec<SimCard> = Vec::with_capacity(cards_to_draw);
        for i in 0..cards_to_draw {
            let j = i + rng.gen_range((deck_size - i) as u64) as usize;
            indices.swap(i, j);
            shuffled.push(flat_deck[indices[i]].clone());
        }
        let starting_hand = &shuffled[..starting_hand_size];
        let is_last_round = round == max_mulligan_rounds - 1;
        let land_count = starting_hand.iter().filter(|c| c.kind.is_land()).count();
        let sufficient_land_count = !land_filter.contains(&land_count);
        if !is_last_round && !sufficient_land_count {
            continue;
        }

        let found_acceptable_hand = if norm.acceptable_hands.is_empty() {
            false
        } else {
            norm.acceptable_hands.iter().any(|required| {
                let present: HashSet<u64> = starting_hand.iter().map(|c| c.hash).collect();
                required.iter().all(|h| present.contains(h))
            })
        };
        let disregard_acceptable = norm.acceptable_hands.is_empty();
        let keep = is_last_round
            || (sufficient_land_count && (disregard_acceptable || found_acceptable_hand));
        if !keep {
            continue;
        }

        let opening_hand_size = starting_hand_size - round;
        let mut must_keep: Vec<usize> = Vec::new();
        if !disregard_acceptable {
            let mut seen_hashes: HashSet<u64> = HashSet::new();
            for acceptable in &norm.acceptable_hands {
                must_keep.clear();
                seen_hashes.clear();
                for (i, card) in starting_hand.iter().enumerate() {
                    if seen_hashes.contains(&card.hash) {
                        continue;
                    }
                    if acceptable.contains(&card.hash) {
                        must_keep.push(i);
                    }
                    seen_hashes.insert(card.hash);
                }
                if must_keep.len() == acceptable.len() {
                    break;
                }
            }
        }
        let mut lands_saved = 0usize;
        for (i, card) in starting_hand.iter().enumerate() {
            if !card.kind.is_land() {
                continue;
            }
            let need_more_lands =
                land_filter.contains(&lands_saved) && lands_saved < opening_hand_size;
            if need_more_lands {
                must_keep.push(i);
                lands_saved += 1;
            } else {
                break;
            }
        }
        must_keep.sort_unstable();
        must_keep.dedup();
        for (i, keep_i) in must_keep.iter().enumerate() {
            if i <= *keep_i && *keep_i < shuffled.len() {
                shuffled.swap(i, *keep_i);
            }
        }
        for (discard_count, i) in (opening_hand_size..starting_hand_size).enumerate() {
            let tail = cards_to_draw - 1 - discard_count;
            if i < shuffled.len() && tail < shuffled.len() {
                shuffled.swap(i, tail);
            }
        }
        return Hand {
            opening: shuffled[..opening_hand_size].to_vec(),
            draws: shuffled[opening_hand_size..].to_vec(),
            starting_hand_size,
            opening_hand_size,
            mulligan_count: starting_hand_size - opening_hand_size,
        };
    }
    unreachable!()
}

#[derive(Clone, Debug)]
pub struct NormalizedRun {
    pub code: String,
    pub deck: Deck,
    pub runs: usize,
    pub on_the_play: bool,
    pub initial_hand_size: usize,
    pub mulligan_down_to: usize,
    pub mulligan_on_lands: Vec<usize>,
    pub acceptable_hands: Vec<Vec<u64>>,
    pub seed: u64,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct RunInput {
    #[serde(default)]
    pub code: String,
    #[serde(default = "default_runs")]
    pub runs: usize,
    #[serde(default = "default_true")]
    pub on_the_play: bool,
    #[serde(default = "default_initial_hand_size")]
    pub initial_hand_size: usize,
    #[serde(default = "default_mulligan_down_to")]
    pub mulligan_down_to: usize,
    #[serde(default = "default_mulligan_on_lands")]
    pub mulligan_on_lands: Vec<usize>,
    #[serde(default)]
    pub acceptable_hand_list: Vec<Vec<String>>,
    #[serde(default)]
    pub cards_to_keep: Option<String>,
    #[serde(default)]
    pub seed: Option<u64>,
    #[serde(default)]
    pub strategy: Option<String>,
}

fn default_runs() -> usize {
    10_000
}
fn default_true() -> bool {
    true
}
fn default_initial_hand_size() -> usize {
    7
}
fn default_mulligan_down_to() -> usize {
    5
}
fn default_mulligan_on_lands() -> Vec<usize> {
    vec![0, 1, 6, 7]
}

impl Default for RunInput {
    fn default() -> Self {
        Self {
            code: String::new(),
            runs: default_runs(),
            on_the_play: true,
            initial_hand_size: default_initial_hand_size(),
            mulligan_down_to: default_mulligan_down_to(),
            mulligan_on_lands: default_mulligan_on_lands(),
            acceptable_hand_list: Vec::new(),
            cards_to_keep: None,
            seed: None,
            strategy: None,
        }
    }
}

pub fn normalize_run(input: &RunInput, db: &CardDb) -> Result<NormalizedRun, DeckError> {
    if input.code.trim().is_empty() {
        return Err(DeckError::new("empty_deckcode", "Deck list is empty"));
    }
    if input.runs == 0 {
        return Err(DeckError::new("bad_query", "runs must be greater than 0"));
    }
    if input.runs > 1_000_000 {
        return Err(DeckError::new("bad_query", "runs must be at most 1000000"));
    }
    if input.initial_hand_size < 1 || input.initial_hand_size > 7 {
        return Err(DeckError::new(
            "bad_query",
            "initial_hand_size must be between 1 and 7",
        ));
    }
    let deck = parse_deck_list(&input.code, db)?;
    let strategy = input
        .strategy
        .as_deref()
        .unwrap_or("london")
        .to_ascii_lowercase();
    let mut initial_hand_size = input.initial_hand_size;
    if initial_hand_size == 0 {
        initial_hand_size = 7;
    }
    let (mulligan_down_to, mulligan_on_lands, use_acceptable) = match strategy.as_str() {
        "london" => (
            input.mulligan_down_to,
            input.mulligan_on_lands.clone(),
            true,
        ),
        "never" => (initial_hand_size, Vec::new(), false),
        "always" => (
            input.mulligan_down_to,
            (0..=initial_hand_size).collect::<Vec<_>>(),
            false,
        ),
        other => {
            return Err(DeckError::new(
                "bad_query",
                format!("unknown mulligan strategy: {other}"),
            ))
        }
    };
    let mut acceptable_hands: Vec<Vec<u64>> = Vec::new();
    if use_acceptable {
        let mut groups = input.acceptable_hand_list.clone();
        if groups.is_empty() {
            if let Some(text) = &input.cards_to_keep {
                if !text.trim().is_empty() {
                    groups = parse_cards_to_keep(text);
                }
            }
        }
        for (row, group) in groups.iter().enumerate() {
            let mut hashes = Vec::new();
            for card_name in group {
                if card_name.trim().is_empty() {
                    continue;
                }
                let card = db.find(card_name.trim()).ok_or_else(|| {
                    DeckError::new(
                        "bad_card_name",
                        format!("BadCardNameInRow({row}, \"{card_name}\")"),
                    )
                })?;
                hashes.push(card.hash);
            }
            if !hashes.is_empty() {
                acceptable_hands.push(hashes);
            }
        }
    }
    let seed = input.seed.unwrap_or_else(entropy_seed);
    Ok(NormalizedRun {
        code: input.code.clone(),
        deck,
        runs: input.runs,
        on_the_play: input.on_the_play,
        initial_hand_size,
        mulligan_down_to,
        mulligan_on_lands,
        acceptable_hands,
        seed,
    })
}

// ---------------------------------------------------------------------------
// Output schema
// ---------------------------------------------------------------------------

#[derive(Default, Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct Observations {
    pub mana: usize,
    pub cmc: usize,
    pub play: usize,
    pub in_opening_hand: usize,
    pub total_runs: usize,
}

impl Observations {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn p_mana(&self) -> f64 {
        if self.total_runs == 0 {
            0.0
        } else {
            self.mana as f64 / self.total_runs as f64
        }
    }

    pub fn p_mana_given_cmc(&self) -> f64 {
        if self.cmc == 0 {
            0.0
        } else {
            self.mana as f64 / self.cmc as f64
        }
    }

    pub fn p_play(&self) -> f64 {
        if self.total_runs == 0 {
            0.0
        } else {
            self.play as f64 / self.total_runs as f64
        }
    }
}

#[derive(Default, Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MtgOnCurveCard {
    pub name: String,
    pub mana_cost_string: String,
    pub image_uri: String,
    pub kind: CardKind,
    pub hash: u64,
    pub turn: u8,
    pub mana_cost: ManaCost,
}

impl From<&Card> for MtgOnCurveCard {
    fn from(card: &Card) -> Self {
        Self {
            name: card.name.clone(),
            mana_cost_string: card.mana_cost_string.clone(),
            image_uri: card.image_uri.clone(),
            kind: card.kind,
            hash: card.hash,
            turn: card.turn,
            mana_cost: card.mana_cost,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CardObservation {
    pub card: MtgOnCurveCard,
    pub cmc: u8,
    pub card_count: usize,
    pub observations: Observations,
}

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
pub struct ManaColorCount {
    pub total: usize,
    pub c: usize,
    pub w: usize,
    pub u: usize,
    pub b: usize,
    pub r: usize,
    pub g: usize,
    pub wu: usize,
    pub wb: usize,
    pub ub: usize,
    pub ur: usize,
    pub br: usize,
    pub bg: usize,
    pub rg: usize,
    pub rw: usize,
    pub gw: usize,
    pub gu: usize,
}

impl ManaColorCount {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn count(&mut self, card: &ManaCost) {
        self.total += 1;
        self.u += card.u as usize;
        self.r += card.r as usize;
        self.b += card.b as usize;
        self.g += card.g as usize;
        self.w += card.w as usize;
        self.c += card.c as usize;
        match (card.r, card.g, card.b, card.u, card.w) {
            (1, 1, 0, 0, 0) => self.rg += 1,
            (1, 0, 1, 0, 0) => self.br += 1,
            (1, 0, 0, 1, 0) => self.ur += 1,
            (1, 0, 0, 0, 1) => self.rw += 1,
            (0, 1, 1, 0, 0) => self.bg += 1,
            (0, 1, 0, 1, 0) => self.gu += 1,
            (0, 1, 0, 0, 1) => self.gw += 1,
            (0, 0, 1, 1, 0) => self.ub += 1,
            (0, 0, 1, 0, 1) => self.wb += 1,
            (0, 0, 0, 1, 1) => self.wu += 1,
            _ => {}
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Output {
    pub card_observations: Vec<CardObservation>,
    pub land_counts: Vec<CardObservation>,
    pub deck_size: usize,
    pub accumulated_opening_hand_size: usize,
    pub accumulated_opening_hand_land_count: usize,
    pub deck_average_cmc: f64,
    pub total_land_counts: ManaColorCount,
    pub basic_land_counts: ManaColorCount,
    pub tap_land_counts: ManaColorCount,
    pub check_land_counts: ManaColorCount,
    pub shock_land_counts: ManaColorCount,
    pub other_land_counts: ManaColorCount,
    pub non_land_counts: ManaColorCount,
}

impl Default for Output {
    fn default() -> Self {
        Self {
            card_observations: Vec::new(),
            land_counts: Vec::new(),
            deck_size: 0,
            accumulated_opening_hand_size: 0,
            accumulated_opening_hand_land_count: 0,
            deck_average_cmc: 0.0,
            total_land_counts: ManaColorCount::new(),
            basic_land_counts: ManaColorCount::new(),
            tap_land_counts: ManaColorCount::new(),
            check_land_counts: ManaColorCount::new(),
            shock_land_counts: ManaColorCount::new(),
            other_land_counts: ManaColorCount::new(),
            non_land_counts: ManaColorCount::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnRow {
    pub turn: usize,
    pub draws: usize,
    pub expected_lands: f64,
    pub p_at_least_turn_lands: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Simulated {
    pub output: Output,
    pub turn_table: Vec<TurnRow>,
}

pub fn simulate_detailed(norm: &NormalizedRun) -> Simulated {
    let mut rng = Rng64::new(norm.seed);
    let mut flat: Vec<SimCard> = Vec::with_capacity(norm.deck.card_count);
    for dc in &norm.deck.cards {
        for _ in 0..dc.count {
            flat.push(SimCard {
                hash: dc.card.hash,
                kind: dc.card.kind,
                mana_cost: dc.card.mana_cost,
            });
        }
    }
    let highest_turn = norm
        .deck
        .cards
        .iter()
        .map(|dc| dc.card.turn as usize)
        .max()
        .unwrap_or(1)
        .max(1);
    let nonlands: Vec<&DeckCard> = norm.deck.cards.iter().filter(|dc| !dc.card.is_land()).collect();
    let mut obs: Vec<Observations> = vec![Observations::new(); nonlands.len()];
    for o in obs.iter_mut() {
        o.total_runs = norm.runs;
    }
    let mut opening_size_sum = 0usize;
    let mut opening_land_sum = 0usize;
    let mut turn_land_sums = vec![0usize; highest_turn + 1];
    let mut turn_ge_sums = vec![0usize; highest_turn + 1];

    for _ in 0..norm.runs {
        let hand = london_simulate(norm, &mut rng, &flat, highest_turn);
        opening_size_sum += hand.opening.len();
        opening_land_sum += hand.opening.iter().filter(|c| c.kind.is_land()).count();
        for turn in 1..=highest_turn {
            let draw_count = if norm.on_the_play { turn - 1 } else { turn };
            let draws = &hand.draws[..std::cmp::min(draw_count, hand.draws.len())];
            let lands = hand.opening.iter().filter(|c| c.kind.is_land()).count()
                + draws.iter().filter(|c| c.kind.is_land()).count();
            turn_land_sums[turn] += lands;
            if lands >= turn {
                turn_ge_sums[turn] += 1;
            }
        }
        for (idx, dc) in nonlands.iter().enumerate() {
            let card = &dc.card;
            let goal_base = SimCard {
                hash: card.hash,
                kind: card.kind,
                mana_cost: card.mana_cost,
            };
            let mut result = AutoTapResult::default();
            for cost in &card.all_mana_costs {
                let goal = SimCard {
                    mana_cost: *cost,
                    ..goal_base.clone()
                };
                result = hand.auto_tap(&goal, card.turn as usize, norm.on_the_play);
                if result.paid {
                    break;
                }
            }
            if result.in_opening_hand {
                obs[idx].in_opening_hand += 1;
            }
            if !result.cmc {
                continue;
            }
            obs[idx].cmc += 1;
            if result.paid {
                obs[idx].mana += 1;
                if result.in_opening_hand || result.in_draw_hand {
                    obs[idx].play += 1;
                }
            }
        }
    }

    let mut output = Output::default();
    output.accumulated_opening_hand_size = opening_size_sum;
    output.accumulated_opening_hand_land_count = opening_land_sum;
    output.card_observations = nonlands
        .iter()
        .enumerate()
        .map(|(idx, dc)| CardObservation {
            card: MtgOnCurveCard::from(&dc.card),
            cmc: dc.card.mana_cost.cmc(),
            card_count: dc.count,
            observations: obs[idx],
        })
        .collect();
    output
        .card_observations
        .sort_by(|a, b| a.card.name.cmp(&b.card.name));
    output
        .card_observations
        .sort_by(|a, b| a.card.mana_cost.cmc().cmp(&b.card.mana_cost.cmc()));
    output.land_counts = norm
        .deck
        .cards
        .iter()
        .filter(|dc| dc.card.is_land())
        .map(|dc| CardObservation {
            card: MtgOnCurveCard::from(&dc.card),
            cmc: dc.card.mana_cost.cmc(),
            card_count: dc.count,
            observations: Observations::new(),
        })
        .collect();
    output
        .land_counts
        .sort_by(|a, b| a.card.name.cmp(&b.card.name));
    output
        .land_counts
        .sort_by(|a, b| a.card.kind.cmp(&b.card.kind));
    output.deck_size = norm.deck.card_count;
    let nonland_count: usize = norm
        .deck
        .cards
        .iter()
        .filter(|dc| !dc.card.is_land())
        .map(|dc| dc.count)
        .sum();
    output.deck_average_cmc = if nonland_count == 0 {
        0.0
    } else {
        let total: usize = norm
            .deck
            .cards
            .iter()
            .filter(|dc| !dc.card.is_land())
            .map(|dc| dc.count * dc.card.mana_cost.cmc() as usize)
            .sum();
        total as f64 / nonland_count as f64
    };
    for dc in &norm.deck.cards {
        for _ in 0..dc.count {
            let card = &dc.card;
            if card.is_land() {
                output.total_land_counts.count(&card.mana_cost);
            }
            match card.kind {
                CardKind::BasicLand => output.basic_land_counts.count(&card.mana_cost),
                CardKind::CheckLand => output.check_land_counts.count(&card.mana_cost),
                CardKind::TapLand => output.tap_land_counts.count(&card.mana_cost),
                CardKind::ShockLand => output.shock_land_counts.count(&card.mana_cost),
                CardKind::OtherLand => output.other_land_counts.count(&card.mana_cost),
                _ => output.non_land_counts.count(&card.mana_cost),
            }
        }
    }
    let mut turn_table = Vec::with_capacity(highest_turn);
    for turn in 1..=highest_turn {
        let draws = if norm.on_the_play { turn - 1 } else { turn };
        turn_table.push(TurnRow {
            turn,
            draws,
            expected_lands: turn_land_sums[turn] as f64 / norm.runs as f64,
            p_at_least_turn_lands: turn_ge_sums[turn] as f64 / norm.runs as f64,
        });
    }
    Simulated { output, turn_table }
}

pub fn simulate(norm: &NormalizedRun) -> Output {
    simulate_detailed(norm).output
}

#[derive(Clone, Debug)]
pub struct RunOutcome {
    pub output: Output,
    pub normalized: NormalizedRun,
}

pub fn run_simulation(input: &RunInput, db: &CardDb) -> Result<RunOutcome, DeckError> {
    let normalized = normalize_run(input, db)?;
    let output = simulate(&normalized);
    Ok(RunOutcome { output, normalized })
}

// ---------------------------------------------------------------------------
// Analysis, inspection and charts
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TableRow {
    pub name: String,
    pub count: usize,
    pub mana_cost_string: String,
    pub cmc: u8,
    pub turn: u8,
    pub turn_offset: i16,
    pub p_mana_cmc: f64,
    pub p_mana: f64,
    pub p_play: f64,
    pub highlighted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LandRow {
    pub name: String,
    pub count: usize,
    pub kind: CardKind,
    pub mana_cost_string: String,
    pub mana_cost: ManaCost,
    pub image_uri: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatSummary {
    pub deck_size: usize,
    pub lands: usize,
    pub spells: usize,
    pub average_cmc: f64,
    pub average_opening_hand_size: f64,
    pub average_lands_in_opening_hand: f64,
    pub recommended_land_count: f64,
    pub total_land_counts: ManaColorCount,
    pub non_land_counts: ManaColorCount,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bar {
    pub name: String,
    pub count: usize,
    pub value: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Charts {
    pub metric: String,
    pub bars: Vec<Bar>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Analysis {
    pub object: String,
    pub output: Output,
    pub table: Vec<TableRow>,
    pub turn_table: Vec<TurnRow>,
    pub lands: Vec<LandRow>,
    pub statistics: StatSummary,
    pub charts: Charts,
    pub assumptions: Vec<String>,
}

pub fn recommended_land_count(cmc: f64, deck_size: usize) -> f64 {
    let result = if cmc < 0.8 {
        18.0
    } else if cmc < 1.12 {
        19.0
    } else if cmc < 1.44 {
        20.0
    } else if cmc < 1.76 {
        21.0
    } else if cmc < 2.08 {
        22.0
    } else if cmc < 2.4 {
        23.0
    } else if cmc < 2.72 {
        24.0
    } else if cmc < 3.04 {
        25.0
    } else if cmc < 3.36 {
        26.0
    } else if cmc < 3.68 {
        27.0
    } else {
        28.0
    };
    (deck_size as f64 / 60.0) * result
}

pub fn build_analysis(norm: &NormalizedRun) -> Analysis {
    let simulated = simulate_detailed(norm);
    let output = simulated.output;
    let table: Vec<TableRow> = output
        .card_observations
        .iter()
        .map(|row| {
            let p_mana_cmc = row.observations.p_mana_given_cmc() * 100.0;
            TableRow {
                name: row.card.name.clone(),
                count: row.card_count,
                mana_cost_string: row.card.mana_cost_string.clone(),
                cmc: row.cmc,
                turn: row.card.turn,
                turn_offset: row.card.turn as i16 - row.cmc as i16,
                p_mana_cmc,
                p_mana: row.observations.p_mana() * 100.0,
                p_play: row.observations.p_play() * 100.0,
                highlighted: p_mana_cmc >= 90.0,
            }
        })
        .collect();
    let lands: Vec<LandRow> = output
        .land_counts
        .iter()
        .map(|row| LandRow {
            name: row.card.name.clone(),
            count: row.card_count,
            kind: row.card.kind,
            mana_cost_string: row.card.mana_cost_string.clone(),
            mana_cost: row.card.mana_cost,
            image_uri: row.card.image_uri.clone(),
        })
        .collect();
    let land_total: usize = output.land_counts.iter().map(|r| r.card_count).sum();
    let runs = norm.runs.max(1) as f64;
    let statistics = StatSummary {
        deck_size: output.deck_size,
        lands: land_total,
        spells: output.deck_size.saturating_sub(land_total),
        average_cmc: output.deck_average_cmc,
        average_opening_hand_size: output.accumulated_opening_hand_size as f64 / runs,
        average_lands_in_opening_hand: output.accumulated_opening_hand_land_count as f64 / runs,
        recommended_land_count: recommended_land_count(output.deck_average_cmc, output.deck_size),
        total_land_counts: output.total_land_counts.clone(),
        non_land_counts: output.non_land_counts.clone(),
    };
    let charts = Charts {
        metric: "p_mana_cmc".to_string(),
        bars: table
            .iter()
            .map(|row| Bar {
                name: row.name.clone(),
                count: row.count,
                value: row.p_mana_cmc,
            })
            .collect(),
    };
    Analysis {
        object: "analysis".to_string(),
        output,
        table,
        turn_table: simulated.turn_table,
        lands,
        statistics,
        charts,
        assumptions: ASSUMPTIONS.iter().map(|s| s.to_string()).collect(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InspectCard {
    pub count: usize,
    pub name: String,
    pub mana_cost_string: String,
    pub cmc: u8,
    pub turn: u8,
    pub turn_offset: i16,
    pub kind: CardKind,
    pub is_land: bool,
    pub pips: ManaCost,
    pub all_mana_costs: Vec<ManaCost>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InspectReport {
    pub object: String,
    pub deck_size: usize,
    pub average_cmc: f64,
    pub cards: Vec<InspectCard>,
    pub lands: Vec<InspectCard>,
    pub play_lines: Vec<String>,
}

pub fn inspect_deck(code: &str, db: &CardDb) -> Result<InspectReport, DeckError> {
    let deck = parse_deck_list(code, db)?;
    let nonland_count: usize = deck
        .cards
        .iter()
        .filter(|dc| !dc.card.is_land())
        .map(|dc| dc.count)
        .sum();
    let cmc_total: usize = deck
        .cards
        .iter()
        .filter(|dc| !dc.card.is_land())
        .map(|dc| dc.count * dc.card.mana_cost.cmc() as usize)
        .sum();
    let average_cmc = if nonland_count == 0 {
        0.0
    } else {
        cmc_total as f64 / nonland_count as f64
    };
    let to_inspect = |dc: &DeckCard| InspectCard {
        count: dc.count,
        name: dc.card.name.clone(),
        mana_cost_string: dc.card.mana_cost_string.clone(),
        cmc: dc.card.mana_cost.cmc(),
        turn: dc.card.turn,
        turn_offset: dc.card.turn as i16 - dc.card.mana_cost.cmc() as i16,
        kind: dc.card.kind,
        is_land: dc.card.is_land(),
        pips: dc.card.mana_cost,
        all_mana_costs: dc.card.all_mana_costs.clone(),
    };
    let cards: Vec<InspectCard> = deck
        .cards
        .iter()
        .filter(|dc| !dc.card.is_land())
        .map(to_inspect)
        .collect();
    let lands: Vec<InspectCard> = deck
        .cards
        .iter()
        .filter(|dc| dc.card.is_land())
        .map(to_inspect)
        .collect();
    let mut play_lines = Vec::new();
    for dc in &deck.cards {
        let card = &dc.card;
        if card.is_land() {
            play_lines.push(format!(
                "{} {} | land {} | mana R:{} G:{} B:{} U:{} W:{} C:{} | turn {}",
                dc.count,
                card.name,
                card.kind.label(),
                card.mana_cost.r,
                card.mana_cost.g,
                card.mana_cost.b,
                card.mana_cost.u,
                card.mana_cost.w,
                card.mana_cost.c,
                card.turn
            ));
        } else {
            play_lines.push(format!(
                "{} {} | cost {} | turn {} ({:+}) | pips R:{} G:{} B:{} U:{} W:{} C:{}",
                dc.count,
                card.name,
                card.mana_cost_string,
                card.turn,
                card.turn as i16 - card.mana_cost.cmc() as i16,
                card.mana_cost.r,
                card.mana_cost.g,
                card.mana_cost.b,
                card.mana_cost.u,
                card.mana_cost.w,
                card.mana_cost.c
            ));
        }
    }
    Ok(InspectReport {
        object: "inspect".to_string(),
        deck_size: deck.card_count,
        average_cmc,
        cards,
        lands,
        play_lines,
    })
}

// ---------------------------------------------------------------------------
// Shareable permalink (base64 JSON, `?v0=` query parameter)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PermalinkInputs {
    pub code: String,
    pub on_the_play: bool,
    pub initial_hand_size: usize,
    pub mulligan_down_to: usize,
    pub mulligan_on_lands: Vec<usize>,
    pub cards_to_keep: String,
}

impl PermalinkInputs {
    pub fn from_run_input(input: &RunInput) -> Self {
        Self {
            code: input.code.clone(),
            on_the_play: input.on_the_play,
            initial_hand_size: input.initial_hand_size,
            mulligan_down_to: input.mulligan_down_to,
            mulligan_on_lands: input.mulligan_on_lands.clone(),
            cards_to_keep: input.cards_to_keep.clone().unwrap_or_default(),
        }
    }

    pub fn to_run_input(&self) -> RunInput {
        RunInput {
            code: self.code.clone(),
            runs: default_runs(),
            on_the_play: self.on_the_play,
            initial_hand_size: self.initial_hand_size,
            mulligan_down_to: self.mulligan_down_to,
            mulligan_on_lands: self.mulligan_on_lands.clone(),
            acceptable_hand_list: Vec::new(),
            cards_to_keep: if self.cards_to_keep.is_empty() {
                None
            } else {
                Some(self.cards_to_keep.clone())
            },
            seed: None,
            strategy: None,
        }
    }
}

const B64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    let mut i = 0usize;
    while i < bytes.len() {
        let b0 = bytes[i] as u32;
        let b1 = if i + 1 < bytes.len() { bytes[i + 1] as u32 } else { 0 };
        let b2 = if i + 2 < bytes.len() { bytes[i + 2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64_ALPHABET[((n >> 18) & 63) as usize] as char);
        out.push(B64_ALPHABET[((n >> 12) & 63) as usize] as char);
        if i + 1 < bytes.len() {
            out.push(B64_ALPHABET[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if i + 2 < bytes.len() {
            out.push(B64_ALPHABET[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
        i += 3;
    }
    out
}

pub fn base64_decode(text: &str) -> Result<Vec<u8>, String> {
    let cleaned: Vec<u8> = text
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if cleaned.is_empty() {
        return Ok(Vec::new());
    }
    let mut vals: Vec<u8> = Vec::with_capacity(cleaned.len());
    let mut padding = 0usize;
    for b in &cleaned {
        if *b == b'=' {
            padding += 1;
            vals.push(0);
            continue;
        }
        let v = match *b {
            b'A'..=b'Z' => *b - b'A',
            b'a'..=b'z' => *b - b'a' + 26,
            b'0'..=b'9' => *b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(format!("bad_base64: invalid character '{}'", *b as char)),
        };
        if padding > 0 {
            return Err("bad_base64: data after padding".to_string());
        }
        vals.push(v);
    }
    if vals.len() % 4 != 0 {
        return Err("bad_base64: length must be a multiple of 4".to_string());
    }
    if padding > 2 {
        return Err("bad_base64: too much padding".to_string());
    }
    let expected_len = vals.len() / 4 * 3 - padding;
    let mut out = Vec::with_capacity(expected_len);
    for chunk in vals.chunks(4) {
        let n = ((chunk[0] as u32) << 18)
            | ((chunk[1] as u32) << 12)
            | ((chunk[2] as u32) << 6)
            | (chunk[3] as u32);
        out.push(((n >> 16) & 0xff) as u8);
        out.push(((n >> 8) & 0xff) as u8);
        out.push((n & 0xff) as u8);
    }
    out.truncate(expected_len);
    Ok(out)
}

pub fn encode_permalink(inputs: &PermalinkInputs) -> Result<String, String> {
    let json = serde_json::to_string(inputs).map_err(|e| e.to_string())?;
    Ok(base64_encode(json.as_bytes()))
}

pub fn decode_permalink(v0: &str) -> Result<PermalinkInputs, String> {
    let bytes = base64_decode(v0.trim())?;
    let text = String::from_utf8(bytes).map_err(|_| "bad_permalink: payload is not utf-8".to_string())?;
    let inputs: PermalinkInputs =
        serde_json::from_str(&text).map_err(|e| format!("bad_permalink: {e}"))?;
    if inputs.initial_hand_size == 0 || inputs.initial_hand_size > 7 {
        return Err("bad_permalink: initial_hand_size must be 1..7".to_string());
    }
    Ok(inputs)
}

// ---------------------------------------------------------------------------
// Misc helpers
// ---------------------------------------------------------------------------

pub fn card_list_value(db: &CardDb) -> Value {
    let cards: Vec<Value> = db
        .cards()
        .iter()
        .map(|c| {
            serde_json::json!({
                "name": c.name,
                "mana_cost_string": c.mana_cost_string,
                "kind": c.kind,
                "turn": c.turn,
                "mana_cost": c.mana_cost,
                "all_mana_costs": c.all_mana_costs,
                "set": c.set,
                "rarity": c.rarity,
                "image_uri": c.image_uri,
                "hash": c.hash,
            })
        })
        .collect();
    serde_json::json!({"count": cards.len(), "cards": cards})
}

#[cfg(test)]
mod tests;
