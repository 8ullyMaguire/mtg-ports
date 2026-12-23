//! P39 — clean-room single-binary parity port of Splizard/decker.
//!
//! `.deck` text parser (`N Name` / `Nx Name` / `xN Name`, comment lines, merged copy counts,
//! sorted names), game-header identify, Tabletop Simulator `DeckCustom` save export/load with
//! `tts_mismatch` validation, `decker-deck-v1` JSON deck save/load, deck editor/analysis with
//! SQLite under `--data-dir`, embedded migrations/fixtures and SHA-256 provenance.
//!
//! No upstream code or assets are copied; no network, scraping or external runtime is used.

use anyhow::{anyhow, bail, Context, Result};
use port_core::{open_db, record_provenance, sha256_hex, VERSION};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub const PORT_ID: &str = "p39-decker";
pub const DEFAULT_FACE_BASE: &str = "http://localhost:20002/";
pub const DECK_FORMAT: &str = "decker-deck-v1";
const DEFAULT_LIMIT: i64 = 100;
const MAX_LIMIT: i64 = 1000;

const FIXTURE_DECK: &[u8] = include_bytes!("../fixtures/decks/sample_magic.deck");
const FIXTURE_TTS: &[u8] = include_bytes!("../fixtures/tts/expected_sample.json");
const MIGRATION_INIT: &str = include_str!("../migrations/0001_init.sql");

pub fn fixture_hashes() -> Vec<(String, String, usize)> {
    [
        ("fixtures/decks/sample_magic.deck", FIXTURE_DECK),
        ("fixtures/tts/expected_sample.json", FIXTURE_TTS),
    ]
    .iter()
    .map(|(name, bytes)| (name.to_string(), sha256_hex(bytes), bytes.len()))
    .collect()
}

pub fn fixture_deck_bytes() -> &'static [u8] {
    FIXTURE_DECK
}

pub fn expected_tts_bytes() -> &'static [u8] {
    FIXTURE_TTS
}

// ---------------------------------------------------------------------------
// Deck model and .deck text parsing
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeckCard {
    pub name: String,
    pub copies: u32,
    #[serde(default)]
    pub image_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Deck {
    #[serde(default)]
    pub header: String,
    #[serde(default = "default_game")]
    pub game: String,
    pub cards: Vec<DeckCard>,
}

fn default_game() -> String {
    "none".to_string()
}

/// Identify a `.deck` header line the way the upstream header map does.
pub fn identify_header(line: &str) -> &'static str {
    match line.trim() {
        "Magic: The Gathering" | "Magic" | "MTG" => "magic",
        "Text" | "Superfight" => "text",
        "CUSTOM" | "Custom" => "custom",
        "Pokémon Trading Card Game" | "Pokemon Trading Card Game" | "Pokemon" => "pokemon",
        "Yu-Gi-Oh" | "Yugioh" | "yu-gi-oh" => "yugioh",
        "Cardfight!! Vanguard" | "Cardfight" | "Cardfight! Vanguard" => "cardfight",
        "World of Warcraft" | "WoW" | "WoWTCT" | "World of Warcraft TCG"
        | "World of Warcraft Trading Card Game" => "wow",
        _ => "none",
    }
}

/// Identify the game from the first line of a `.deck` text file.
pub fn identify_text(text: &str) -> &'static str {
    identify_header(text.lines().next().unwrap_or(""))
}

fn image_name_for(game: &str, name: &str) -> String {
    if game == "custom" {
        let path = name.split(['?', '#']).next().unwrap_or(name);
        let base = path.rsplit('/').next().unwrap_or(path);
        base.strip_suffix(".jpg")
            .or_else(|| base.strip_suffix(".JPG"))
            .unwrap_or(base)
            .to_string()
    } else {
        name.to_string()
    }
}

/// Parse one upstream card line (`N Name`, `Nx Name` or `xN Name`); comments/blank -> None.
fn parse_card_line(line: &str) -> Option<(String, u32)> {
    let line = line.trim();
    if line.is_empty() {
        return None;
    }
    let bytes = line.as_bytes();
    let mut i = 0usize;
    if bytes[i] == b'x' || bytes[i] == b'X' {
        i += 1;
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == start {
            return None;
        }
    } else if bytes[i].is_ascii_digit() {
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i < bytes.len() && (bytes[i] == b'x' || bytes[i] == b'X') {
            i += 1;
        }
    } else {
        return None;
    }
    if i >= bytes.len() || bytes[i] != b' ' {
        return None;
    }
    let numpart = &line[..i];
    let digits: String = numpart
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect();
    let count: u32 = digits.parse().ok()?;
    if count == 0 {
        return None;
    }
    let name = line[i..].split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return None;
    }
    Some((name, count))
}

/// Parse `.deck` text: first line game header, card lines merged by name, names sorted.
pub fn parse_deck_text(text: &str) -> Result<Deck> {
    let mut lines = text.lines();
    let header_line = lines.next().ok_or_else(|| anyhow!("bad_deck: empty deck file"))?;
    let header = header_line.trim().to_string();
    if header.is_empty() {
        bail!("bad_deck: deck file has no game header line");
    }
    let game = identify_header(&header).to_string();
    let mut map: BTreeMap<String, u32> = BTreeMap::new();
    for line in lines {
        if let Some((name, count)) = parse_card_line(line) {
            *map.entry(name).or_insert(0) += count;
        }
    }
    if map.is_empty() {
        bail!("bad_deck: deck has no card lines");
    }
    let cards = map
        .into_iter()
        .map(|(name, copies)| DeckCard {
            image_name: image_name_for(&game, &name),
            name,
            copies,
        })
        .collect();
    Ok(Deck { header, game, cards })
}

pub fn deck_total(deck: &Deck) -> u32 {
    deck.cards.iter().map(|c| c.copies).sum()
}

// ---------------------------------------------------------------------------
// URL / TTS export
// ---------------------------------------------------------------------------

fn url_path_escape(input: &str) -> String {
    let mut out = String::new();
    for b in input.bytes() {
        let unreserved = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~');
        if unreserved {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn build_face_url(face_base: &str, image_name: &str) -> Result<String> {
    let image_name = image_name.trim();
    if image_name.is_empty() {
        bail!("bad_deck: card has an empty image name");
    }
    if image_name.starts_with("http://") || image_name.starts_with("https://") {
        return Ok(image_name.to_string());
    }
    let base = face_base.trim();
    if base.is_empty() {
        bail!("bad_query: face_base must not be empty");
    }
    let filename = if image_name.to_lowercase().ends_with(".jpg") {
        image_name.to_string()
    } else {
        format!("{image_name}.jpg")
    };
    Ok(format!(
        "{}/{}",
        base.trim_end_matches('/'),
        url_path_escape(&filename)
    ))
}

/// Classic decker 0.9.6 DeckCustom transform observed black-box.
fn tts_transform() -> Value {
    json!({
        "posX": 0, "posY": 0, "posZ": 0,
        "rotX": 0, "rotY": 180.0, "rotZ": 180.0,
        "scaleX": 1.0, "scaleY": 1.0, "scaleZ": 1.0
    })
}

/// Compact ContainedObjects Card transform observed in packaged decker 0.9.6 output.
fn card_transform() -> Value {
    json!({
        "posY": 4.0, "rotY": 180.000015, "rotZ": 180.000015,
        "scaleX": 1.0, "scaleY": 1.0, "scaleZ": 1.0
    })
}

/// Packaged decker 0.9.6 numbers physical card copies sequentially from 100.
pub const CLASSIC_CARD_ID_BASE: i64 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TtsShape {
    Save,
    Bare,
}

impl TtsShape {
    pub fn parse(value: &str) -> Result<Self> {
        match value.trim().to_lowercase().as_str() {
            "" | "save" | "objectstates" => Ok(TtsShape::Save),
            "bare" | "deckcustom" => Ok(TtsShape::Bare),
            other => bail!("bad_query: shape must be save or bare (got '{other}')"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct TtsOptions {
    pub face_base: String,
    pub back_url: Option<String>,
    pub shape: TtsShape,
}

impl Default for TtsOptions {
    fn default() -> Self {
        Self {
            face_base: DEFAULT_FACE_BASE.to_string(),
            back_url: None,
            shape: TtsShape::Save,
        }
    }
}

/// Export a deck as classic Tabletop Simulator `DeckCustom` JSON.
///
/// Matches the packaged Splizard/decker 0.9.6 output observed black-box: one
/// `CustomDeck` entry keyed `"1"` pointing at the rendered deck-sheet image,
/// sorted card stacks expanded into one `Card` per physical copy with sequential
/// `CardID`/`DeckIDs` from 100, empty DeckCustom `Nickname`, `BackURL: ""` by
/// default and no per-card `CustomDeck`/`BackIsHidden`/`NumWidth` extras.
/// The save wrapper is emitted as strict JSON (upstream 0.9.6 writes trailing
/// commas that are not RFC 8259 JSON; the loader accepts both).
pub fn export_tts(deck_name: &str, deck: &Deck, opts: &TtsOptions) -> Result<String> {
    let sheet = format!("{}.jpg", deck_name.trim());
    export_tts_with_sheet(deck_name, &sheet, deck, opts)
}

/// Classic export with an explicit deck-sheet image filename (upstream uses the
/// input `.deck` filename plus `.jpg`, e.g. `sample_magic.deck.jpg`).
pub fn export_tts_with_sheet(
    deck_name: &str,
    sheet_file: &str,
    deck: &Deck,
    opts: &TtsOptions,
) -> Result<String> {
    if deck_name.trim().is_empty() {
        bail!("bad_deck: TTS export needs a deck name");
    }
    if deck.cards.is_empty() {
        bail!("bad_deck: TTS export needs at least one card");
    }
    if sheet_file.trim().is_empty() {
        bail!("bad_deck: TTS export needs a deck-sheet filename");
    }
    let face = build_face_url(&opts.face_base, sheet_file.trim())?;
    let back = opts
        .back_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("")
        .to_string();
    let mut total: u32 = 0;
    for card in &deck.cards {
        if card.name.trim().is_empty() {
            bail!("bad_deck: TTS export has a card with an empty name");
        }
        if card.copies == 0 {
            bail!("bad_deck: TTS export card `{}` has quantity 0", card.name);
        }
        total = total
            .checked_add(card.copies)
            .ok_or_else(|| anyhow!("bad_deck: TTS export card copy count overflow"))?;
    }
    let mut deck_ids: Vec<Value> = Vec::with_capacity(total as usize);
    let mut contained: Vec<Value> = Vec::with_capacity(total as usize);
    let mut next_id = CLASSIC_CARD_ID_BASE;
    for card in &deck.cards {
        for _ in 0..card.copies {
            let card_id = next_id;
            next_id += 1;
            deck_ids.push(json!(card_id));
            contained.push(json!({
                "Name": "Card",
                "Transform": card_transform(),
                "Nickname": card.name,
                "Description": "",
                "CardID": card_id
            }));
        }
    }
    let mut custom: Map<String, Value> = Map::new();
    custom.insert(
        "1".to_string(),
        json!({
            "FaceURL": face,
            "BackURL": back
        }),
    );
    let obj = json!({
        "Name": "DeckCustom",
        "Transform": tts_transform(),
        "Nickname": "",
        "Description": "",
        "ColorDiffuse": {"r": 0.713239133, "g": 0.713239133, "b": 0.713239133},
        "Grid": true,
        "Locked": false,
        "SidewaysCard": false,
        "DeckIDs": deck_ids,
        "CustomDeck": Value::Object(custom),
        "ContainedObjects": contained
    });
    let root = match opts.shape {
        TtsShape::Bare => obj,
        TtsShape::Save => json!({
            "SaveName": "",
            "GameMode": "",
            "Date": "",
            "Table": "",
            "Sky": "",
            "Note": "",
            "Rules": "",
            "PlayerTurn": "",
            "ObjectStates": [obj]
        }),
    };
    serde_json::to_string_pretty(&sorted_json(&root))
        .map_err(|e| anyhow!("bad_deck: serialize TTS failed: {e}"))
}

/// Sort object keys recursively so TTS output is byte-stable regardless of
/// whether serde_json's `preserve_order` feature is unified on in the workspace.
fn sorted_json(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let mut out = serde_json::Map::new();
            for k in keys {
                out.insert(k.clone(), sorted_json(&map[k]));
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(sorted_json).collect()),
        other => other.clone(),
    }
}

// ---------------------------------------------------------------------------
// TTS load / validation (`tts_mismatch`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LoadedCard {
    pub name: String,
    pub copies: u32,
    pub face_url: String,
    pub back_url: Option<String>,
    pub card_id: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LoadedTts {
    pub name: String,
    pub cards: Vec<LoadedCard>,
    pub total: u32,
    pub distinct: usize,
    pub custom_decks: usize,
    pub back_is_hidden: bool,
    pub shape: String,
}

/// Remove trailing commas before `}`/`]` outside JSON strings so upstream
/// decker 0.9.6 save files (which emit `"CardID": 100,`) can be loaded.
fn strip_trailing_commas(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut in_string = false;
    let mut escape = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if in_string {
            out.push(c);
            if escape {
                escape = false;
            } else if c == '\\' {
                escape = true;
            } else if c == '"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if c == '"' {
            in_string = true;
            out.push(c);
            i += 1;
            continue;
        }
        if c == ',' {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && (chars[j] == '}' || chars[j] == ']') {
                i += 1;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Parse JSON, tolerating trailing commas observed in upstream decker 0.9.6 saves.
pub fn parse_json_tolerant(text: &str) -> Result<Value> {
    match serde_json::from_str(text) {
        Ok(value) => Ok(value),
        Err(first) => {
            let cleaned = strip_trailing_commas(text);
            if cleaned == text {
                return Err(anyhow!("bad_json: JSON is not valid: {first}"));
            }
            serde_json::from_str(&cleaned)
                .map_err(|e| anyhow!("bad_json: JSON is not valid: {e}"))
        }
    }
}

/// Percent-decode a URL path segment for deriving a deck name from upstream saves.
fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(v) = u8::from_str_radix(hex, 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// Derive a deck name from the single deck-sheet `CustomDeck[].FaceURL` when the
/// upstream-style save has an empty DeckCustom `Nickname`.
fn derive_sheet_name(custom: &Map<String, Value>) -> String {
    let mut keys: Vec<&String> = custom.keys().collect();
    keys.sort();
    for key in keys {
        if let Some(url) = custom[key].get("FaceURL").and_then(Value::as_str) {
            let path = url.split(['?', '#']).next().unwrap_or(url);
            let base = path.rsplit('/').next().unwrap_or(path);
            let decoded = percent_decode(base);
            let trimmed = decoded.trim();
            let stem = trimmed
                .strip_suffix(".jpg")
                .or_else(|| trimmed.strip_suffix(".JPG"))
                .unwrap_or(trimmed);
            if !stem.is_empty() {
                return stem.to_string();
            }
        }
    }
    String::new()
}

/// Load a TTS `DeckCustom` JSON (save wrapper or bare object) and validate it strictly.
pub fn parse_tts_json(text: &str) -> Result<LoadedTts> {
    let root: Value = parse_json_tolerant(text)
        .map_err(|e| anyhow!("{e}").context("bad_json: TTS file is not valid JSON"))?;
    let (obj, shape) = if let Some(states) = root.get("ObjectStates").and_then(Value::as_array) {
        let found = states
            .iter()
            .find(|v| v.get("Name").and_then(Value::as_str) == Some("DeckCustom"))
            .ok_or_else(|| anyhow!("bad_tts: ObjectStates has no DeckCustom object"))?;
        (found, "save")
    } else {
        (&root, "bare")
    };
    let name = obj.get("Name").and_then(Value::as_str).unwrap_or_default();
    if name != "DeckCustom" {
        bail!("bad_tts: TTS object Name is `{name}`, expected `DeckCustom`");
    }
    let nickname = obj
        .get("Nickname")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    let custom = obj
        .get("CustomDeck")
        .and_then(Value::as_object)
        .ok_or_else(|| anyhow!("bad_tts: TTS export has no CustomDeck object"))?;
    let deck_ids = obj
        .get("DeckIDs")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("bad_tts: TTS export has no DeckIDs array"))?;
    let contained = obj
        .get("ContainedObjects")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("bad_tts: TTS export has no ContainedObjects array"))?;
    if deck_ids.len() != contained.len() {
        bail!(
            "tts_mismatch: DeckIDs has {} entries but ContainedObjects has {}",
            deck_ids.len(),
            contained.len()
        );
    }
    let mut order: Vec<String> = Vec::new();
    let mut by_name: BTreeMap<String, LoadedCard> = BTreeMap::new();
    for (i, obj) in contained.iter().enumerate() {
        let card_id = obj.get("CardID").and_then(Value::as_i64).ok_or_else(|| {
            anyhow!("bad_tts: ContainedObjects[{i}] has no CardID")
        })?;
        let nickname = obj
            .get("Nickname")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| {
                anyhow!("bad_tts: ContainedObjects[{i}] has no Nickname")
            })?;
        let card_custom = obj.get("CustomDeck").and_then(Value::as_object);
        let (key, inner_entry) = match card_custom.filter(|m| !m.is_empty()) {
            Some(map) => {
                let key = map.keys().next().cloned().ok_or_else(|| {
                    anyhow!("bad_tts: ContainedObjects[{i}] CustomDeck is empty")
                })?;
                let key_i: i64 = key.parse().map_err(|_| {
                    anyhow!("tts_mismatch: ContainedObjects[{i}] CustomDeck key `{key}` is not an integer")
                })?;
                if card_id / 100 != key_i {
                    bail!(
                        "tts_mismatch: ContainedObjects[{i}] CardID {card_id} does not belong to CustomDeck key {key}"
                    );
                }
                let inner = map.get(&key);
                (key, inner)
            }
            // Classic decker 0.9.6 contained Cards carry no CustomDeck object;
            // the sheet key is implied by CardID / 100.
            None => ((card_id / 100).to_string(), None),
        };
        let root_entry = custom.get(&key).ok_or_else(|| {
            anyhow!("tts_mismatch: ContainedObjects[{i}] references CustomDeck key {key} missing from the root CustomDeck")
        })?;
        let face = root_entry
            .get("FaceURL")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| anyhow!("bad_tts: CustomDeck[{key}] has no FaceURL"))?;
        let back = root_entry
            .get("BackURL")
            .and_then(Value::as_str)
            .map(str::to_string);
        let inner_face = inner_entry
            .and_then(|v| v.get("FaceURL"))
            .and_then(Value::as_str);
        if let Some(inner) = inner_face {
            if inner != face {
                bail!("tts_mismatch: CustomDeck[{key}] FaceURL disagrees between root and contained object");
            }
        }
        let deck_id = deck_ids
            .get(i)
            .and_then(Value::as_i64)
            .ok_or_else(|| anyhow!("bad_tts: DeckIDs[{i}] is not an integer"))?;
        if deck_id != card_id {
            bail!("tts_mismatch: DeckIDs[{i}] = {deck_id} but ContainedObjects[{i}].CardID = {card_id}");
        }
        match by_name.get_mut(nickname) {
            Some(entry) => {
                // Original 0.9.6 emits one ContainedObject per physical copy with
                // its own sequential CardID for the same Nickname, so multiple
                // card_ids per nickname are valid as long as the face matches.
                if entry.face_url != face {
                    bail!("tts_mismatch: card `{nickname}` maps to more than one face image");
                }
                entry.copies += 1;
            }
            None => {
                order.push(nickname.to_string());
                by_name.insert(
                    nickname.to_string(),
                    LoadedCard {
                        name: nickname.to_string(),
                        copies: 1,
                        face_url: face.to_string(),
                        back_url: back,
                        card_id,
                    },
                );
            }
        }
    }
    let cards: Vec<LoadedCard> = order
        .iter()
        .filter_map(|n| by_name.get(n).cloned())
        .collect();
    let total: u32 = cards.iter().map(|c| c.copies).sum();
    if total as usize != contained.len() {
        bail!(
            "tts_mismatch: counted {total} cards but there are {} contained objects",
            contained.len()
        );
    }
    let back_is_hidden = !custom.is_empty()
        && custom
            .values()
            .all(|v| v.get("BackIsHidden").and_then(Value::as_bool).unwrap_or(false));
    let deck_name = if nickname.is_empty() {
        derive_sheet_name(custom)
    } else {
        nickname
    };
    Ok(LoadedTts {
        name: deck_name,
        cards,
        total,
        distinct: by_name.len(),
        custom_decks: custom.len(),
        back_is_hidden,
        shape: shape.to_string(),
    })
}

/// Convert a validated TTS load into a deck (preserving each face URL as its image reference).
pub fn deck_from_loaded_tts(loaded: &LoadedTts) -> Deck {
    let cards = loaded
        .cards
        .iter()
        .map(|c| DeckCard {
            name: c.name.clone(),
            copies: c.copies,
            image_name: c.face_url.clone(),
        })
        .collect();
    Deck {
        header: String::new(),
        game: "none".to_string(),
        cards,
    }
}

// ---------------------------------------------------------------------------
// Deck JSON (`decker-deck-v1`) save/load
// ---------------------------------------------------------------------------

pub fn deck_to_value(deck_name: &str, deck: &Deck) -> Value {
    json!({
        "format": DECK_FORMAT,
        "name": deck_name,
        "game": deck.game,
        "header": deck.header,
        "total_cards": deck_total(deck),
        "distinct_cards": deck.cards.len(),
        "cards": deck.cards.iter().map(|c| json!({
            "name": c.name,
            "copies": c.copies,
            "image_name": c.image_name
        })).collect::<Vec<_>>()
    })
}

pub fn deck_to_json(deck_name: &str, deck: &Deck) -> Result<String> {
    serde_json::to_string_pretty(&deck_to_value(deck_name, deck))
        .map_err(|e| anyhow!("bad_deck: serialize deck JSON failed: {e}"))
}

fn parse_deck_object(obj: &Map<String, Value>, fallback_name: Option<&str>) -> Result<(String, Deck)> {
    if let Some(format) = obj.get("format").and_then(Value::as_str) {
        if format != DECK_FORMAT {
            bail!("bad_json: unsupported deck format `{format}`");
        }
    }
    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(fallback_name)
        .ok_or_else(|| anyhow!("bad_json: deck JSON has no name"))?
        .to_string();
    let header = obj
        .get("header")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let game = obj
        .get("game")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| identify_header(&header).to_string());
    let cards_val = obj
        .get("cards")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("bad_json: deck JSON has no cards array"))?;
    let mut map: BTreeMap<String, (u32, String)> = BTreeMap::new();
    for (i, entry) in cards_val.iter().enumerate() {
        let cname = entry
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow!("bad_json: cards[{i}] has no name"))?
            .to_string();
        let copies = entry
            .get("copies")
            .and_then(Value::as_u64)
            .filter(|n| *n > 0 && *n <= 100_000)
            .ok_or_else(|| anyhow!("bad_json: cards[{i}] copies must be a positive integer"))?
            as u32;
        let image_name = entry
            .get("image_name")
            .and_then(Value::as_str)
            .map(str::to_string)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| image_name_for(&game, &cname));
        let e = map.entry(cname).or_insert((0, image_name.clone()));
        e.0 += copies;
    }
    if map.is_empty() {
        bail!("bad_json: deck JSON has no cards");
    }
    let cards: Vec<DeckCard> = map
        .into_iter()
        .map(|(name, (copies, image_name))| DeckCard {
            name,
            copies,
            image_name,
        })
        .collect();
    Ok((name, Deck { header, game, cards }))
}

/// Parse a `decker-deck-v1` JSON payload (single object, array, or `{decks:[...]}`).
pub fn parse_deck_json_payload(text: &str, fallback_name: Option<&str>) -> Result<Vec<(String, Deck)>> {
    let value: Value = serde_json::from_str(text)
        .map_err(|e| anyhow!("bad_json: deck file is not valid JSON: {e}"))?;
    let items: Vec<&Value> = match &value {
        Value::Array(arr) => arr.iter().collect(),
        Value::Object(obj) => {
            if let Some(decks) = obj.get("decks").and_then(Value::as_array) {
                decks.iter().collect()
            } else {
                vec![&value]
            }
        }
        _ => bail!("bad_json: deck JSON must be an object or array"),
    };
    if items.is_empty() {
        bail!("bad_json: deck JSON array is empty");
    }
    let mut out = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let obj = item
            .as_object()
            .ok_or_else(|| anyhow!("bad_json: decks[{i}] is not an object"))?;
        let fallback = if items.len() == 1 { fallback_name } else { fallback_name };
        out.push(parse_deck_object(obj, fallback)?);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// App: SQLite storage, seeding, editor, analysis, import/export
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct DeckRow {
    pub id: i64,
    pub name: String,
    pub game: String,
    pub header: String,
    pub cards: Vec<DeckCard>,
    pub source_name: String,
    pub source_sha256: String,
    pub deck_sha256: String,
    pub origin: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Default)]
pub struct ListQuery {
    pub q: Option<String>,
    pub game: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

pub struct App {
    pub data_dir: PathBuf,
    pub conn: Connection,
}

fn clamp_limit(limit: Option<i64>, default: i64) -> Result<i64> {
    match limit {
        None => Ok(default),
        Some(v) if v < 0 || v > MAX_LIMIT => {
            bail!("bad_query: limit must be between 0 and {MAX_LIMIT}")
        }
        Some(v) => Ok(v),
    }
}

fn clamp_offset(offset: Option<i64>) -> Result<i64> {
    match offset {
        None => Ok(0),
        Some(v) if v < 0 => bail!("bad_query: offset must be >= 0"),
        Some(v) => Ok(v),
    }
}

impl App {
    pub fn open(data_dir: &Path) -> Result<Self> {
        fs::create_dir_all(data_dir)
            .with_context(|| format!("create data dir {}", data_dir.display()))?;
        let _ = fs::set_permissions(data_dir, fs::Permissions::from_mode(0o700));
        let conn = open_db(data_dir, &[("0001_init", MIGRATION_INIT)])?;
        let app = App {
            data_dir: data_dir.to_path_buf(),
            conn,
        };
        app.seed_if_empty()?;
        Ok(app)
    }

    fn seed_if_empty(&self) -> Result<()> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM decks", [], |row| row.get(0))?;
        if count != 0 {
            return Ok(());
        }
        let text = std::str::from_utf8(FIXTURE_DECK)
            .context("embedded fixture deck is not UTF-8")?;
        let deck = parse_deck_text(text)?;
        let source_sha = sha256_hex(FIXTURE_DECK);
        self.insert_deck_row(
            "Sample Magic",
            &deck,
            "fixtures/decks/sample_magic.deck",
            &source_sha,
            "embedded",
            true,
        )?;
        record_provenance(
            &self.data_dir,
            "embedded:fixtures/decks/sample_magic.deck",
            &source_sha,
            FIXTURE_DECK.len(),
        )?;
        let tts_sha = sha256_hex(FIXTURE_TTS);
        record_provenance(
            &self.data_dir,
            "embedded:fixtures/tts/expected_sample.json",
            &tts_sha,
            FIXTURE_TTS.len(),
        )?;
        Ok(())
    }

    fn cards_json(deck: &Deck) -> Result<String> {
        serde_json::to_string(&deck.cards)
            .map_err(|e| anyhow!("bad_deck: serialize cards failed: {e}"))
    }

    fn deck_sha(deck: &Deck) -> Result<String> {
        Ok(sha256_hex(Self::cards_json(deck)?.as_bytes()))
    }

    fn insert_deck_row(
        &self,
        name: &str,
        deck: &Deck,
        source_name: &str,
        source_sha: &str,
        origin: &str,
        insert: bool,
    ) -> Result<i64> {
        let cards_json = Self::cards_json(deck)?;
        let total = deck_total(deck);
        let distinct = deck.cards.len();
        let deck_sha = Self::deck_sha(deck)?;
        if insert {
            self.conn.execute(
                "INSERT INTO decks(name, game, header, cards_json, total_cards, distinct_cards, source_name, source_sha256, deck_sha256, origin)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(name) DO UPDATE SET game=excluded.game, header=excluded.header, cards_json=excluded.cards_json,
                   total_cards=excluded.total_cards, distinct_cards=excluded.distinct_cards, source_name=excluded.source_name,
                   source_sha256=excluded.source_sha256, deck_sha256=excluded.deck_sha256, origin=excluded.origin,
                   updated_at=datetime('now')",
                params![
                    name, deck.game, deck.header, cards_json, total as i64, distinct as i64,
                    source_name, source_sha, deck_sha, origin
                ],
            )?;
        } else {
            self.conn.execute(
                "INSERT INTO decks(name, game, header, cards_json, total_cards, distinct_cards, source_name, source_sha256, deck_sha256, origin)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(name) DO UPDATE SET game=excluded.game, header=excluded.header, cards_json=excluded.cards_json,
                   total_cards=excluded.total_cards, distinct_cards=excluded.distinct_cards, source_name=excluded.source_name,
                   source_sha256=excluded.source_sha256, deck_sha256=excluded.deck_sha256, origin=excluded.origin,
                   updated_at=datetime('now')",
                params![
                    name, deck.game, deck.header, cards_json, total as i64, distinct as i64,
                    source_name, source_sha, deck_sha, origin
                ],
            )?;
        }
        let id: i64 = self
            .conn
            .query_row("SELECT id FROM decks WHERE name = ?1", [name], |row| row.get(0))?;
        Ok(id)
    }

    fn upsert_deck(
        &self,
        name: &str,
        deck: &Deck,
        source_name: &str,
        source_sha: &str,
        origin: &str,
    ) -> Result<(i64, bool)> {
        let existing: Option<i64> = self
            .conn
            .query_row("SELECT id FROM decks WHERE name = ?1", [name], |row| row.get(0))
            .optional()?;
        let id = self.insert_deck_row(name, deck, source_name, source_sha, origin, existing.is_none())?;
        Ok((id, existing.is_none()))
    }

    fn parse_cards_json(raw: &str) -> Result<Vec<DeckCard>> {
        serde_json::from_str(raw).with_context(|| format!("bad_db: corrupt cards_json {raw}"))
    }

    fn row_to_deck(&self, id: i64) -> Result<DeckRow> {
        let row = self
            .conn
            .query_row(
                "SELECT id, name, game, header, cards_json, source_name, source_sha256, deck_sha256, origin, created_at, updated_at FROM decks WHERE id = ?1",
                [id],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                        r.get::<_, String>(7)?,
                        r.get::<_, String>(8)?,
                        r.get::<_, String>(9)?,
                        r.get::<_, String>(10)?,
                    ))
                },
            )
            .optional()?
            .ok_or_else(|| anyhow!("not_found: deck id {id} not found"))?;
        let cards = Self::parse_cards_json(&row.4)?;
        Ok(DeckRow {
            id: row.0,
            name: row.1,
            game: row.2,
            header: row.3,
            cards,
            source_name: row.5,
            source_sha256: row.6,
            deck_sha256: row.7,
            origin: row.8,
            created_at: row.9,
            updated_at: row.10,
        })
    }

    pub fn resolve_id(&self, selector: &str) -> Result<i64> {
        let sel = selector.trim();
        if sel.is_empty() {
            bail!("bad_query: deck selector is empty");
        }
        if let Ok(id) = sel.parse::<i64>() {
            let found: Option<i64> = self
                .conn
                .query_row("SELECT id FROM decks WHERE id = ?1", [id], |r| r.get(0))
                .optional()?;
            return found.ok_or_else(|| anyhow!("not_found: deck {sel} not found"));
        }
        let found: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM decks WHERE name = ?1 COLLATE NOCASE",
                [sel],
                |r| r.get(0),
            )
            .optional()?;
        found.ok_or_else(|| anyhow!("not_found: deck `{sel}` not found"))
    }

    pub fn find_deck(&self, selector: &str) -> Result<DeckRow> {
        let id = self.resolve_id(selector)?;
        self.row_to_deck(id)
    }

    pub fn deck_of(row: &DeckRow) -> Deck {
        Deck {
            header: row.header.clone(),
            game: row.game.clone(),
            cards: row.cards.clone(),
        }
    }

    pub fn list_decks(&self, query: &ListQuery) -> Result<Value> {
        let limit = clamp_limit(query.limit, DEFAULT_LIMIT)?;
        let offset = clamp_offset(query.offset)?;
        let mut where_parts: Vec<String> = Vec::new();
        let mut args: Vec<String> = Vec::new();
        if let Some(q) = query.q.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            where_parts.push("(name LIKE ? OR game LIKE ? OR source_name LIKE ?)".to_string());
            let pat = format!("%{q}%");
            args.push(pat.clone());
            args.push(pat.clone());
            args.push(pat);
        }
        if let Some(game) = query.game.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            where_parts.push("game = ?".to_string());
            args.push(game.to_lowercase());
        }
        let where_sql = if where_parts.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", where_parts.join(" AND "))
        };
        let total: i64 = self.conn.query_row(
            &format!("SELECT COUNT(*) FROM decks {where_sql}"),
            rusqlite::params_from_iter(args.iter()),
            |r| r.get(0),
        )?;
        let mut stmt = self.conn.prepare(&format!(
            "SELECT id, name, game, header, total_cards, distinct_cards, source_name, origin, updated_at FROM decks {where_sql} ORDER BY id LIMIT ? OFFSET ?"
        ))?;
        let mut all_args: Vec<String> = args.clone();
        all_args.push(limit.to_string());
        all_args.push(offset.to_string());
        let rows = stmt.query_map(rusqlite::params_from_iter(all_args.iter()), |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "name": r.get::<_, String>(1)?,
                "game": r.get::<_, String>(2)?,
                "header": r.get::<_, String>(3)?,
                "total_cards": r.get::<_, i64>(4)?,
                "distinct_cards": r.get::<_, i64>(5)?,
                "source_name": r.get::<_, String>(6)?,
                "origin": r.get::<_, String>(7)?,
                "updated_at": r.get::<_, String>(8)?,
            }))
        })?;
        let mut decks = Vec::new();
        for row in rows {
            decks.push(row?);
        }
        Ok(json!({
            "total": total,
            "count": decks.len(),
            "limit": limit,
            "offset": offset,
            "decks": decks
        }))
    }

    pub fn deck_summary_value(row: &DeckRow) -> Value {
        let total = deck_total(&Deck {
            header: row.header.clone(),
            game: row.game.clone(),
            cards: row.cards.clone(),
        });
        json!({
            "id": row.id,
            "name": row.name,
            "game": row.game,
            "header": row.header,
            "total_cards": total,
            "distinct_cards": row.cards.len(),
            "source_name": row.source_name,
            "source_sha256": row.source_sha256,
            "deck_sha256": row.deck_sha256,
            "origin": row.origin,
            "updated_at": row.updated_at,
        })
    }

    pub fn deck_stats_value(row: &DeckRow) -> Value {
        let total = deck_total(&Deck {
            header: row.header.clone(),
            game: row.game.clone(),
            cards: row.cards.clone(),
        });
        let mut copies_map: Map<String, Value> = Map::new();
        let mut stacks = Vec::new();
        let mut max_copies = 0u32;
        for card in &row.cards {
            copies_map.insert(card.name.clone(), json!(card.copies));
            if card.copies > max_copies {
                max_copies = card.copies;
            }
            stacks.push(json!({"name": card.name, "copies": card.copies}));
        }
        let avg = if row.cards.is_empty() {
            0.0
        } else {
            total as f64 / row.cards.len() as f64
        };
        json!({
            "id": row.id,
            "name": row.name,
            "game": row.game,
            "total_cards": total,
            "distinct_cards": row.cards.len(),
            "stacks": stacks,
            "copies": copies_map,
            "max_stack": max_copies,
            "average_stack": (avg * 1000.0).round() / 1000.0,
            "card_names": row.cards.iter().map(|c| c.name.clone()).collect::<Vec<_>>()
        })
    }

    pub fn deck_detail(&self, selector: &str) -> Result<Value> {
        let row = self.find_deck(selector)?;
        let mut detail = Self::deck_summary_value(&row);
        if let Some(obj) = detail.as_object_mut() {
            obj.insert("cards".to_string(), json!(row.cards));
            obj.insert(
                "stats".to_string(),
                Self::deck_stats_value(&row),
            );
            obj.insert("created_at".to_string(), json!(row.created_at));
            obj.insert("editable".to_string(), json!(true));
        }
        Ok(detail)
    }

    pub fn deck_json_value(&self, selector: &str) -> Result<Value> {
        let row = self.find_deck(selector)?;
        let deck = Self::deck_of(&row);
        Ok(deck_to_value(&row.name, &deck))
    }

    pub fn deck_json_text(&self, selector: &str) -> Result<String> {
        let row = self.find_deck(selector)?;
        let deck = Self::deck_of(&row);
        deck_to_json(&row.name, &deck)
    }

    pub fn export_tts_text(&self, selector: &str, opts: &TtsOptions) -> Result<String> {
        let row = self.find_deck(selector)?;
        let deck = Self::deck_of(&row);
        export_tts(&row.name, &deck, opts)
    }

    pub fn create_deck(&self, name: &str, header: &str) -> Result<Value> {
        let name = name.trim();
        if name.is_empty() {
            bail!("bad_query: deck name must not be empty");
        }
        let header = if header.trim().is_empty() {
            "Magic: The Gathering".to_string()
        } else {
            header.trim().to_string()
        };
        let existing: Option<i64> = self
            .conn
            .query_row("SELECT id FROM decks WHERE name = ?1", [name], |r| r.get(0))
            .optional()?;
        if existing.is_some() {
            bail!("conflict: deck `{name}` already exists");
        }
        let deck = Deck {
            game: identify_header(&header).to_string(),
            header,
            cards: Vec::new(),
        };
        let source_sha = sha256_hex(name.as_bytes());
        let id = self.insert_deck_row(name, &deck, "editor:create", &source_sha, "user", true)?;
        record_provenance(&self.data_dir, "editor:create", &source_sha, name.len())?;
        self.row_to_json(id)
    }

    fn row_to_json(&self, id: i64) -> Result<Value> {
        let row = self.row_to_deck(id)?;
        let mut v = Self::deck_summary_value(&row);
        if let Some(obj) = v.as_object_mut() {
            obj.insert("cards".to_string(), json!(row.cards));
            obj.insert("stats".to_string(), Self::deck_stats_value(&row));
        }
        Ok(v)
    }

    pub fn add_card(&self, selector: &str, card_name: &str, copies: u32) -> Result<Value> {
        let card_name = card_name.trim();
        if card_name.is_empty() {
            bail!("bad_query: card name must not be empty");
        }
        if copies == 0 || copies > 100_000 {
            bail!("bad_query: copies must be between 1 and 100000");
        }
        let mut row = self.find_deck(selector)?;
        let mut cards = row.cards.clone();
        if let Some(entry) = cards.iter_mut().find(|c| c.name.eq_ignore_ascii_case(card_name)) {
            entry.copies = entry.copies.saturating_add(copies);
        } else {
            cards.push(DeckCard {
                image_name: image_name_for(&row.game, card_name),
                name: card_name.to_string(),
                copies,
            });
            cards.sort_by(|a, b| a.name.cmp(&b.name));
        }
        row.cards = cards;
        let deck = Self::deck_of(&row);
        let source_sha = sha256_hex(Self::cards_json(&deck)?.as_bytes());
        self.insert_deck_row(&row.name, &deck, &row.source_name, &row.source_sha256, &row.origin, false)?;
        record_provenance(&self.data_dir, "editor:add_card", &source_sha, card_name.len())?;
        let id = self.resolve_id(&row.name)?;
        self.row_to_json(id)
    }

    pub fn remove_card(
        &self,
        selector: &str,
        card_name: &str,
        copies: Option<u32>,
    ) -> Result<Value> {
        let card_name = card_name.trim();
        if card_name.is_empty() {
            bail!("bad_query: card name must not be empty");
        }
        let mut row = self.find_deck(selector)?;
        let mut cards = row.cards.clone();
        let idx = cards
            .iter()
            .position(|c| c.name.eq_ignore_ascii_case(card_name))
            .ok_or_else(|| anyhow!("not_found: card `{card_name}` is not in deck `{}`", row.name))?;
        let desired = copies.unwrap_or(cards[idx].copies);
        if desired == 0 {
            bail!("bad_query: copies must be >= 1");
        }
        if desired >= cards[idx].copies {
            cards.remove(idx);
        } else {
            cards[idx].copies -= desired;
        }
        row.cards = cards;
        let deck = Self::deck_of(&row);
        let source_sha = sha256_hex(Self::cards_json(&deck)?.as_bytes());
        self.insert_deck_row(&row.name, &deck, &row.source_name, &row.source_sha256, &row.origin, false)?;
        record_provenance(&self.data_dir, "editor:remove_card", &source_sha, card_name.len())?;
        let id = self.resolve_id(&row.name)?;
        self.row_to_json(id)
    }

    pub fn delete_deck(&self, selector: &str) -> Result<Value> {
        let row = self.find_deck(selector)?;
        self.conn.execute("DELETE FROM decks WHERE id = ?1", [row.id])?;
        record_provenance(
            &self.data_dir,
            "editor:delete_deck",
            &sha256_hex(row.name.as_bytes()),
            row.name.len(),
        )?;
        Ok(json!({"deleted": true, "id": row.id, "name": row.name}))
    }

    /// Detect and import TTS JSON, `decker-deck-v1` deck JSON (object/array), or `.deck` text.
    pub fn import_payload(
        &self,
        raw: &str,
        source: &str,
        fallback_name: Option<&str>,
    ) -> Result<Value> {
        let sha = sha256_hex(raw.as_bytes());
        let trimmed = raw.trim_start();
        let (kind, decks): (&str, Vec<(String, Deck)>) = if trimmed.starts_with('{')
            || trimmed.starts_with('[')
        {
            let value: Value = parse_json_tolerant(trimmed)?;
            let is_tts = value
                .get("ObjectStates")
                .map(Value::is_array)
                .unwrap_or(false)
                || value.get("DeckIDs").is_some()
                || (value.get("Name").and_then(Value::as_str) == Some("DeckCustom"));
            if is_tts {
                let loaded = parse_tts_json(trimmed)?;
                let deck = deck_from_loaded_tts(&loaded);
                let name = if loaded.name.trim().is_empty() {
                    fallback_name
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("Imported TTS Deck")
                        .to_string()
                } else {
                    loaded.name
                };
                ("tts", vec![(name, deck)])
            } else {
                ("deckjson", parse_deck_json_payload(trimmed, fallback_name)?)
            }
        } else {
            let deck = parse_deck_text(raw).map_err(|e| {
                let msg = format!("{e:#}");
                if msg.starts_with("bad_deck:") || msg.starts_with("bad_json:") {
                    anyhow!("bad_request: {msg}")
                } else {
                    anyhow!("bad_request: invalid deck text: {msg}")
                }
            })?;
            let name = fallback_name
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Imported Deck")
                .to_string();
            ("decktext", vec![(name, deck)])
        };
        if decks.is_empty() {
            bail!("bad_request: import contains no decks");
        }
        let mut inserted = 0i64;
        let mut updated = 0i64;
        let mut ids = Vec::new();
        for (name, deck) in &decks {
            if name.trim().is_empty() {
                bail!("bad_request: imported deck has an empty name");
            }
            let (id, was_inserted) =
                self.upsert_deck(name, deck, source, &sha, "import")?;
            if was_inserted {
                inserted += 1;
            } else {
                updated += 1;
            }
            ids.push(id);
        }
        let imported = decks.len() as i64;
        record_provenance(&self.data_dir, source, &sha, raw.len())?;
        self.conn.execute(
            "INSERT INTO imports(source, sha256, bytes, kind, imported, inserted, updated) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![source, sha, raw.len() as i64, kind, imported, inserted, updated],
        )?;
        Ok(json!({
            "imported": imported,
            "inserted": inserted,
            "updated": updated,
            "skipped": 0,
            "kind": kind,
            "decks": ids,
            "sha256": sha,
            "bytes": raw.len(),
            "provenance_recorded": true
        }))
    }

    /// Save an already-parsed deck (used by the positional upstream `decker file.deck` CLI).
    pub fn save_parsed_deck(
        &self,
        name: &str,
        deck: &Deck,
        source: &str,
        source_sha: &str,
    ) -> Result<Value> {
        let (id, inserted) =
            self.upsert_deck(name, deck, source, source_sha, "user")?;
        record_provenance(&self.data_dir, source, source_sha, source.len())?;
        Ok(json!({
            "id": id,
            "name": name,
            "inserted": inserted,
            "updated": !inserted,
            "provenance_recorded": true
        }))
    }

    pub fn import_file(&self, path: &Path, source_override: Option<&str>) -> Result<Value> {
        let bytes = fs::read(path).with_context(|| format!("read {}", path.display()))?;
        let raw = std::str::from_utf8(&bytes)
            .map_err(|_| anyhow!("bad_request: import file must be UTF-8"))?;
        let source = source_override
            .map(str::to_string)
            .unwrap_or_else(|| format!("import:cli:{}", path.display()));
        let fallback = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(str::to_string);
        self.import_payload(raw, &source, fallback.as_deref())
    }

    pub fn export_all_deckjson(&self) -> Result<Value> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM decks ORDER BY id")?;
        let ids: Vec<i64> = stmt
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut decks = Vec::new();
        for id in ids {
            let row = self.row_to_deck(id)?;
            let deck = Self::deck_of(&row);
            decks.push(deck_to_value(&row.name, &deck));
        }
        Ok(Value::Array(decks))
    }

    pub fn export_all_tts(&self, opts: &TtsOptions) -> Result<Value> {
        let mut stmt = self.conn.prepare("SELECT id FROM decks ORDER BY id")?;
        let ids: Vec<i64> = stmt
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut out = Vec::new();
        for id in ids {
            let row = self.row_to_deck(id)?;
            let deck = Self::deck_of(&row);
            let text = export_tts(&row.name, &deck, opts)?;
            let value: Value = serde_json::from_str(&text)
                .map_err(|e| anyhow!("bad_deck: exported TTS is not JSON: {e}"))?;
            out.push(json!({"id": row.id, "name": row.name, "tts": value}));
        }
        Ok(Value::Array(out))
    }

    pub fn status_summary(&self) -> Result<Value> {
        let decks: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM decks", [], |r| r.get(0))?;
        let cards: i64 = self
            .conn
            .query_row("SELECT COALESCE(SUM(total_cards), 0) FROM decks", [], |r| r.get(0))?;
        let imports: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM imports", [], |r| r.get(0))?;
        Ok(json!({
            "port": PORT_ID,
            "version": VERSION,
            "runtime": "rust-single-binary",
            "decks": decks,
            "cards": cards,
            "imports": imports,
            "fixtures": fixture_hashes().iter().map(|(name, sha, bytes)| json!({"name": name, "sha256": sha, "bytes": bytes})).collect::<Vec<_>>(),
            "upstream": "Splizard/decker",
            "upstream_license": "GPL-2.0-only (behavior reference; no code/data copied)",
            "source_policy": {
                "runtime": "rust-single-binary",
                "network": false,
                "scraping": false,
                "external_tts_runtime": false,
                "image_magick": false,
                "bundled_card_art": false,
                "invented_data": false,
                "clean_room": true
            },
            "data_dir": self.data_dir.display().to_string()
        }))
    }

    pub fn health_extra(&self) -> Result<Value> {
        let decks: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM decks", [], |r| r.get(0))?;
        let cards: i64 = self
            .conn
            .query_row("SELECT COALESCE(SUM(total_cards), 0) FROM decks", [], |r| r.get(0))?;
        Ok(json!({
            "decks": decks,
            "cards": cards,
            "fixtures": fixture_hashes().len(),
            "api": "/api",
            "upstream": "Splizard/decker"
        }))
    }
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn sample_deck() -> Deck {
        parse_deck_text(std::str::from_utf8(FIXTURE_DECK).unwrap()).unwrap()
    }

    #[test]
    fn p39_parse_counts_names_sorted_and_merged() {
        let deck = sample_deck();
        assert_eq!(deck.header, "Magic: The Gathering");
        assert_eq!(deck.game, "magic");
        let names: Vec<&str> = deck.cards.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["Goblin Guide", "Lightning Bolt", "Lightning Strike", "Mountain", "Shivan Dragon"]
        );
        let copies: BTreeMap<&str, u32> = deck
            .cards
            .iter()
            .map(|c| (c.name.as_str(), c.copies))
            .collect();
        assert_eq!(copies["Goblin Guide"], 3, "2 + 1x lines merge");
        assert_eq!(copies["Lightning Bolt"], 4);
        assert_eq!(copies["Lightning Strike"], 2, "x2 prefix parsed");
        assert_eq!(copies["Mountain"], 13);
        assert_eq!(copies["Shivan Dragon"], 1);
        assert_eq!(deck_total(&deck), 23);
        assert_eq!(deck.cards.len(), 5);
        // Comments, blank lines and separators ignored; duplicate names sorted/merged.
        let d = parse_deck_text("Text\n\n# comment\n2  Foo   Bar\n3x Foo Bar\nx1 Baz\n").unwrap();
        assert_eq!(d.game, "text");
        assert_eq!(d.cards[0].name, "Baz");
        assert_eq!(d.cards[0].copies, 1);
        assert_eq!(d.cards[1].name, "Foo Bar");
        assert_eq!(d.cards[1].copies, 5);
        assert!(parse_deck_text("").is_err());
        assert!(parse_deck_text("Magic: The Gathering\nonly comments\n").is_err());
        assert!(parse_deck_text("Magic: The Gathering\nnot a card\n").is_err());
    }

    #[test]
    fn p39_identify_headers() {
        assert_eq!(identify_header("Magic: The Gathering"), "magic");
        assert_eq!(identify_header(" Magic "), "magic");
        assert_eq!(identify_header("Magic"), "magic");
        assert_eq!(identify_header("MTG"), "magic");
        assert_eq!(identify_header("Text"), "text");
        assert_eq!(identify_header("Superfight"), "text");
        assert_eq!(identify_header("Custom"), "custom");
        assert_eq!(identify_header("CUSTOM"), "custom");
        assert_eq!(identify_header("Pokemon"), "pokemon");
        assert_eq!(identify_header("Pokemon Trading Card Game"), "pokemon");
        assert_eq!(identify_header("Pokémon Trading Card Game"), "pokemon");
        assert_eq!(identify_header("Yu-Gi-Oh"), "yugioh");
        assert_eq!(identify_header("Yugioh"), "yugioh");
        assert_eq!(identify_header("yu-gi-oh"), "yugioh");
        assert_eq!(identify_header("Yu-Gi-Oh!"), "none");
        assert_eq!(identify_header("Cardfight!! Vanguard"), "cardfight");
        assert_eq!(identify_header("WoWTCT"), "wow");
        assert_eq!(identify_header("World of Warcraft"), "wow");
        assert_eq!(identify_header("Unknown Game"), "none");
        assert_eq!(identify_text("MTG\n4 Bolt\n"), "magic");
    }

    #[test]
    fn p39_tts_export_classic_deckcustom_shape_and_ids() {
        let deck = sample_deck();
        let opts = TtsOptions {
            face_base: DEFAULT_FACE_BASE.to_string(),
            back_url: Some("https://example.invalid/cardback.jpg".to_string()),
            shape: TtsShape::Save,
        };
        let text = export_tts("Sample Magic", &deck, &opts).unwrap();
        // Local export is strict RFC 8259 JSON (upstream 0.9.6 writes trailing commas).
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["SaveName"], "");
        assert_eq!(value["GameMode"], "");
        assert_eq!(value["PlayerTurn"], "");
        assert_eq!(value["ObjectStates"].as_array().unwrap().len(), 1);
        let obj = &value["ObjectStates"][0];
        assert_eq!(obj["Name"], "DeckCustom");
        assert_eq!(obj["Nickname"], "", "upstream DeckCustom Nickname is empty");
        assert_eq!(obj["Description"], "");
        assert_eq!(obj["Grid"], true);
        assert_eq!(obj["Locked"], false);
        assert_eq!(obj["SidewaysCard"], false);
        assert_eq!(obj["Transform"]["rotY"], 180.0);
        assert_eq!(obj["Transform"]["rotZ"], 180.0);
        assert_eq!(obj["ColorDiffuse"]["r"], 0.713239133);
        let deck_ids = obj["DeckIDs"].as_array().unwrap();
        assert_eq!(deck_ids.len(), 23);
        for (i, id) in deck_ids.iter().enumerate() {
            assert_eq!(id.as_i64().unwrap(), 100 + i as i64);
        }
        // One CustomDeck entry keyed "1" pointing at the single deck-sheet image.
        let custom = obj["CustomDeck"].as_object().unwrap();
        assert_eq!(custom.len(), 1);
        let sheet = &obj["CustomDeck"]["1"];
        assert_eq!(
            sheet["FaceURL"],
            "http://localhost:20002/Sample%20Magic.jpg"
        );
        assert_eq!(sheet["BackURL"], "https://example.invalid/cardback.jpg");
        for legacy in ["BackIsHidden", "UniqueBack", "NumWidth", "NumHeight", "Type"] {
            assert!(sheet.get(legacy).is_none(), "unexpected legacy field {legacy}");
        }
        let contained = obj["ContainedObjects"].as_array().unwrap();
        assert_eq!(contained.len(), 23);
        let mut counts: BTreeMap<String, u32> = BTreeMap::new();
        let mut first_ids: BTreeMap<String, i64> = BTreeMap::new();
        for (i, card) in contained.iter().enumerate() {
            let card_id = card["CardID"].as_i64().unwrap();
            assert_eq!(card_id, 100 + i as i64);
            assert_eq!(deck_ids[i], card_id);
            assert_eq!(card["Name"], "Card");
            assert_eq!(card["Description"], "");
            assert_eq!(card["Transform"]["posY"], 4.0);
            assert!(card.get("CustomDeck").is_none(), "classic contained cards omit CustomDeck");
            let nick = card["Nickname"].as_str().unwrap().to_string();
            first_ids.entry(nick.clone()).or_insert(card_id);
            *counts.entry(nick).or_insert(0) += 1;
        }
        assert_eq!(counts["Goblin Guide"], 3);
        assert_eq!(counts["Lightning Bolt"], 4);
        assert_eq!(counts["Lightning Strike"], 2);
        assert_eq!(counts["Mountain"], 13);
        assert_eq!(counts["Shivan Dragon"], 1);
        assert_eq!(first_ids["Goblin Guide"], 100);
        assert_eq!(first_ids["Lightning Bolt"], 103);
        assert_eq!(first_ids["Shivan Dragon"], 122);
        // Sorted stacks expand in order: Goblin Guide, Bolt, Strike, Mountain, Dragon.
        assert_eq!(contained[0]["Nickname"], "Goblin Guide");
        assert_eq!(contained[22]["Nickname"], "Shivan Dragon");
        // Default options: BackURL empty (observed upstream), sheet from deck name.
        let default = export_tts("Sample Magic", &deck, &TtsOptions::default()).unwrap();
        let dv: Value = serde_json::from_str(&default).unwrap();
        assert_eq!(dv["ObjectStates"][0]["CustomDeck"]["1"]["BackURL"], "");
        assert_eq!(
            dv["ObjectStates"][0]["CustomDeck"]["1"]["FaceURL"],
            "http://localhost:20002/Sample%20Magic.jpg"
        );
        // Explicit sheet filename used by positional CLI (input file name + .jpg).
        let pos = export_tts_with_sheet(
            "sample_magic",
            "sample_magic.deck.jpg",
            &deck,
            &TtsOptions::default(),
        )
        .unwrap();
        let pv: Value = serde_json::from_str(&pos).unwrap();
        assert_eq!(
            pv["ObjectStates"][0]["CustomDeck"]["1"]["FaceURL"],
            "http://localhost:20002/sample_magic.deck.jpg"
        );
        // Bare shape has no save wrapper.
        let bare = export_tts(
            "Sample Magic",
            &deck,
            &TtsOptions {
                shape: TtsShape::Bare,
                ..TtsOptions::default()
            },
        )
        .unwrap();
        let bare_v: Value = serde_json::from_str(&bare).unwrap();
        assert_eq!(bare_v["Name"], "DeckCustom");
        assert!(bare_v.get("ObjectStates").is_none());
        assert_eq!(bare_v["ContainedObjects"].as_array().unwrap().len(), 23);
    }

    #[test]
    fn p39_tts_export_matches_committed_fixture_byte_for_byte() {
        let deck = sample_deck();
        let text = export_tts("Sample Magic", &deck, &TtsOptions::default()).unwrap();
        assert_eq!(text.as_bytes(), FIXTURE_TTS);
    }

    #[test]
    fn p39_tts_load_roundtrip_and_tts_mismatch_validation() {
        let deck = sample_deck();
        let text = export_tts("Sample Magic", &deck, &TtsOptions::default()).unwrap();
        let loaded = parse_tts_json(&text).unwrap();
        // Nickname is empty in upstream saves; deck name is derived from the sheet FaceURL.
        assert_eq!(loaded.name, "Sample Magic");
        assert_eq!(loaded.total, 23);
        assert_eq!(loaded.distinct, 5);
        assert_eq!(loaded.custom_decks, 1);
        assert!(!loaded.back_is_hidden, "classic saves carry no BackIsHidden flag");
        assert_eq!(loaded.shape, "save");
        assert_eq!(loaded.cards.len(), 5);
        let g = loaded.cards.iter().find(|c| c.name == "Goblin Guide").unwrap();
        assert_eq!(g.copies, 3);
        assert_eq!(g.card_id, 100);
        assert_eq!(g.face_url, "http://localhost:20002/Sample%20Magic.jpg");
        // Bare wrapper accepted too.
        let bare = export_tts(
            "Sample Magic",
            &deck,
            &TtsOptions {
                shape: TtsShape::Bare,
                ..TtsOptions::default()
            },
        )
        .unwrap();
        assert_eq!(parse_tts_json(&bare).unwrap().total, 23);

        let v: Value = serde_json::from_str(&text).unwrap();
        // Tamper: drop one DeckID -> tts_mismatch.
        let mut t1 = v.clone();
        t1["ObjectStates"][0]["DeckIDs"].as_array_mut().unwrap().pop();
        let err = parse_tts_json(&t1.to_string()).unwrap_err().to_string();
        assert!(err.contains("tts_mismatch"), "{err}");
        // Tamper: change one CardID to another sheet key absent from root CustomDeck.
        let mut t2 = v.clone();
        t2["ObjectStates"][0]["ContainedObjects"][0]["CardID"] = json!(999);
        let err = parse_tts_json(&t2.to_string()).unwrap_err().to_string();
        assert!(err.contains("tts_mismatch"), "{err}");
        // Tamper: DeckIDs disagrees with ContainedObjects CardID -> tts_mismatch.
        let mut t3 = v.clone();
        t3["ObjectStates"][0]["DeckIDs"][0] = json!(102);
        let err = parse_tts_json(&t3.to_string()).unwrap_err().to_string();
        assert!(err.contains("tts_mismatch"), "{err}");
        // A contained CustomDeck key that disagrees with CardID -> tts_mismatch.
        let mut t4 = v.clone();
        t4["ObjectStates"][0]["ContainedObjects"][0]["CustomDeck"] =
            json!({"2": {"FaceURL": "http://localhost:20002/Sample%20Magic.jpg"}});
        let err = parse_tts_json(&t4.to_string()).unwrap_err().to_string();
        assert!(err.contains("tts_mismatch"), "{err}");
        // Contained inner FaceURL disagrees with root -> tts_mismatch.
        let mut t5 = v.clone();
        t5["ObjectStates"][0]["ContainedObjects"][0]["CustomDeck"] =
            json!({"1": {"FaceURL": "http://x/other.jpg"}});
        let err = parse_tts_json(&t5.to_string()).unwrap_err().to_string();
        assert!(err.contains("tts_mismatch"), "{err}");
        // Missing root CustomDeck key for a more-than-100 CardID -> tts_mismatch.
        let mut t6 = v.clone();
        t6["ObjectStates"][0]["ContainedObjects"][0]["CardID"] = json!(201);
        t6["ObjectStates"][0]["DeckIDs"][0] = json!(201);
        let err = parse_tts_json(&t6.to_string()).unwrap_err().to_string();
        assert!(err.contains("tts_mismatch"), "{err}");
        // Modern per-face TTS shapes still accepted when contained CustomDeck agrees.
        let mut modern = v.clone();
        modern["ObjectStates"][0]["ContainedObjects"][0]["CustomDeck"] =
            json!({"1": {"FaceURL": "http://localhost:20002/Sample%20Magic.jpg", "BackIsHidden": true}});
        assert_eq!(parse_tts_json(&modern.to_string()).unwrap().total, 23);
        // Upstream 0.9.6 trailing commas tolerated (strict JSON fails, tolerant parse succeeds).
        let lenient = r#"{
  "Name": "DeckCustom", "Nickname": "",
  "CustomDeck": {"1": {"FaceURL": "http://localhost:20002/x.jpg", "BackURL": "",}},
  "DeckIDs": [100, 101,],
  "ContainedObjects": [
    {"Name": "Card", "Nickname": "A", "CardID": 100,},
    {"Name": "Card", "Nickname": "B", "CardID": 101,},
  ],
}"#;
        assert!(serde_json::from_str::<Value>(lenient).is_err());
        let lt = parse_tts_json(lenient).unwrap();
        assert_eq!(lt.total, 2);
        assert_eq!(lt.name, "x");
        // Wrong object name / invalid JSON.
        let wrong = json!({"Name": "Card", "Nickname": "x", "CustomDeck": {}, "DeckIDs": [], "ContainedObjects": []});
        assert!(parse_tts_json(&wrong.to_string()).unwrap_err().to_string().contains("bad_tts"));
        assert!(parse_tts_json("{nope").unwrap_err().to_string().contains("bad_json"));
    }

    #[test]
    fn p39_deck_json_roundtrip_and_validation() {
        let deck = sample_deck();
        let text = deck_to_json("Sample Magic", &deck).unwrap();
        let parsed = parse_deck_json_payload(&text, None).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].0, "Sample Magic");
        assert_eq!(parsed[0].1.header, "Magic: The Gathering");
        assert_eq!(parsed[0].1.game, "magic");
        assert_eq!(parsed[0].1.cards, deck.cards);
        // Array payload and duplicate-merge.
        let arr = json!([
            {"format": DECK_FORMAT, "name": "A", "header": "MTG", "cards": [{"name": "Bolt", "copies": 2}, {"name": "Bolt", "copies": 1}]},
            {"format": DECK_FORMAT, "name": "B", "game": "text", "header": "Text", "cards": [{"name": "Baz", "copies": 1, "image_name": "baz"}]}
        ]);
        let parsed = parse_deck_json_payload(&arr.to_string(), None).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].1.game, "magic");
        assert_eq!(parsed[0].1.cards[0].copies, 3);
        assert_eq!(parsed[1].1.cards[0].image_name, "baz");
        assert!(parse_deck_json_payload("{\"foo\":1}", None).is_err());
        assert!(parse_deck_json_payload("{\"format\":\"other\",\"name\":\"x\",\"cards\":[]}", None).is_err());
        assert!(parse_deck_json_payload("{\"name\":\"x\",\"cards\":[{\"name\":\"a\",\"copies\":0}]}", None).is_err());
    }

    #[test]
    fn p39_app_seed_persistence_provenance_and_permissions() {
        let dir = tempdir().unwrap();
        let data = dir.path().join("data");
        let app = App::open(&data).unwrap();
        let status = app.status_summary().unwrap();
        assert_eq!(status["decks"], 1);
        assert_eq!(status["cards"], 23);
        assert_eq!(status["port"], PORT_ID);
        let list = app.list_decks(&ListQuery::default()).unwrap();
        assert_eq!(list["total"], 1);
        assert_eq!(list["decks"][0]["name"], "Sample Magic");
        let detail = app.deck_detail("Sample Magic").unwrap();
        assert_eq!(detail["total_cards"], 23);
        assert_eq!(detail["distinct_cards"], 5);
        assert_eq!(detail["stats"]["copies"]["Mountain"], 13);
        assert_eq!(detail["stats"]["max_stack"], 13);
        assert_eq!(detail["stats"]["card_names"][0], "Goblin Guide");
        assert_eq!(app.find_deck("1").unwrap().name, "Sample Magic");
        assert!(app.deck_detail("No Such Deck").unwrap_err().to_string().contains("not_found"));
        // Provenance recorded once; reopen does not duplicate/seed again.
        let prov = fs::read_to_string(data.join("provenance.jsonl")).unwrap();
        assert!(prov.contains(&sha256_hex(FIXTURE_DECK)), "{prov}");
        assert!(prov.contains(&sha256_hex(FIXTURE_TTS)), "{prov}");
        let lines = prov.lines().count();
        drop(app);
        let app2 = App::open(&data).unwrap();
        assert_eq!(app2.list_decks(&ListQuery::default()).unwrap()["total"], 1);
        assert_eq!(
            fs::read_to_string(data.join("provenance.jsonl")).unwrap().lines().count(),
            lines
        );
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&data).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(
            fs::metadata(data.join("port.sqlite3")).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn p39_app_editor_import_export_and_errors() {
        let dir = tempdir().unwrap();
        let app = App::open(&dir.path().join("data")).unwrap();
        // Editor create/add/remove/delete.
        let created = app.create_deck("Edited", "Magic: The Gathering").unwrap();
        let id = created["id"].as_i64().unwrap();
        assert_eq!(created["total_cards"], 0);
        assert!(app.create_deck("Edited", "Magic: The Gathering").unwrap_err().to_string().contains("conflict"));
        let added = app.add_card("Edited", "Lightning Bolt", 4).unwrap();
        assert_eq!(added["total_cards"], 4);
        let added = app.add_card(&id.to_string(), "lightning bolt", 2).unwrap();
        assert_eq!(added["stats"]["copies"]["Lightning Bolt"], 6);
        let added = app.add_card("Edited", "Mountain", 3).unwrap();
        assert_eq!(added["distinct_cards"], 2);
        let removed = app.remove_card("Edited", "Lightning Bolt", Some(2)).unwrap();
        assert_eq!(removed["stats"]["copies"]["Lightning Bolt"], 4);
        let removed = app.remove_card("Edited", "Mountain", None).unwrap();
        assert_eq!(removed["distinct_cards"], 1);
        assert!(app.remove_card("Edited", "Nothing", None).unwrap_err().to_string().contains("not_found"));
        assert!(app.add_card("Edited", "", 1).is_err());
        assert!(app.add_card("Edited", "X", 0).is_err());
        // Empty deck cannot export to TTS.
        let empty = app.create_deck("Empty", "MTG").unwrap();
        assert_eq!(empty["total_cards"], 0);
        assert!(app.export_tts_text("Empty", &TtsOptions::default()).unwrap_err().to_string().contains("bad_deck"));
        let deleted = app.delete_deck("Empty").unwrap();
        assert_eq!(deleted["deleted"], true);
        assert!(app.deck_detail("Empty").unwrap_err().to_string().contains("not_found"));
        // Import deck JSON array updates/inserts + provenance; re-import updates.
        let imported = app
            .import_payload(
                &json!([{"format": DECK_FORMAT, "name": "Imported A", "header": "Magic", "cards": [{"name": "Island", "copies": 2}]}]).to_string(),
                "test:import",
                None,
            )
            .unwrap();
        assert_eq!(imported["imported"], 1);
        assert_eq!(imported["inserted"], 1);
        assert_eq!(imported["updated"], 0);
        assert_eq!(imported["kind"], "deckjson");
        assert_eq!(imported["provenance_recorded"], true);
        let again = app
            .import_payload(
                &json!([{"format": DECK_FORMAT, "name": "Imported A", "header": "Magic", "cards": [{"name": "Island", "copies": 2}]}]).to_string(),
                "test:import2",
                None,
            )
            .unwrap();
        assert_eq!(again["imported"], 1);
        assert_eq!(again["inserted"], 0);
        assert_eq!(again["updated"], 1);
        // Import TTS JSON.
        let tts = app.export_tts_text("Sample Magic", &TtsOptions::default()).unwrap();
        let imp_tts = app.import_payload(&tts, "test:tts", None).unwrap();
        assert_eq!(imp_tts["kind"], "tts");
        assert_eq!(imp_tts["imported"], 1);
        assert_eq!(imp_tts["updated"], 1);
        // Import .deck text with fallback name.
        let imp_text = app
            .import_payload("MTG\n4 Bolt\n1 Island\n", "test:text", Some("Text Import"))
            .unwrap();
        assert_eq!(imp_text["kind"], "decktext");
        assert_eq!(app.find_deck("Text Import").unwrap().game, "magic");
        // Bad imports.
        assert!(app.import_payload("{\"foo\":1}", "test:bad", None).is_err());
        assert!(app.import_payload("{}", "test:bad", None).is_err());
        assert!(app.import_payload("not a deck\n", "test:bad", None).is_err());
        // Export all.
        let all = app.export_all_deckjson().unwrap();
        assert!(all.as_array().unwrap().len() >= 4);
        let all_tts = app.export_all_tts(&TtsOptions::default()).unwrap();
        assert!(all_tts.as_array().unwrap().len() >= 2);
        // Search and pagination.
        assert_eq!(app.list_decks(&ListQuery { q: Some("Sample".into()), ..Default::default() }).unwrap()["total"], 1);
        assert!(app.list_decks(&ListQuery { game: Some("magic".into()), ..Default::default() }).unwrap()["total"].as_i64().unwrap() >= 3);
        let page = app.list_decks(&ListQuery { limit: Some(1), offset: Some(1), ..Default::default() }).unwrap();
        assert_eq!(page["count"], 1);
        assert_eq!(page["offset"], 1);
        assert!(app.list_decks(&ListQuery { limit: Some(-1), ..Default::default() }).is_err());
        assert!(app.list_decks(&ListQuery { offset: Some(-1), ..Default::default() }).is_err());
    }
}
