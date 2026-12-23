//! P46 — clean-room MTG-To-XMage parity port.
//!
//! Pure domain logic for the four upstream public-deck sources (Moxfield,
//! MTGGoldfish, Archidekt, TappedOut), XMage `.dck` conversion, per-source
//! output layout, legacy `config.json` handling, state export/import and
//! provenance fixtures. No network client, no scraping and no Python runtime.

use anyhow::{anyhow, bail, Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

pub const PORT_ID: &str = "p46-mtg-to-xmage";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const ATTRIBUTION: &str = "Clean-room behavior port of thebear132/MTG-To-XMage (no upstream licence; behaviour study only) over authored clean-room fixtures; no upstream code, scraped data or runtime Python is used.";
pub const STATE_SCHEMA: &str = "p46-state-v1";
pub const FIXTURE_USERNAME: &str = "fixture_mage";
pub const MIGRATION_SQL: &str = include_str!("../migrations/0001_init.sql");
pub const SOURCES: &[&str] = &["moxfield", "mtggoldfish", "archidekt", "tappedout"];
pub const CONFIG_KEYS: &[&str] = &["folder", "moxfield", "mtggoldfish", "archidekt", "tappedout"];

pub const FIXTURE_MOXFIELD_USER: &str = include_str!("../fixtures/moxfield/user_decks.json");
pub const FIXTURE_MOXFIELD_1: &str =
    include_str!("../fixtures/moxfield/decks/arcades-aggro.json");
pub const FIXTURE_MOXFIELD_2: &str =
    include_str!("../fixtures/moxfield/decks/fixture-modern.json");
pub const FIXTURE_GOLDFISH_USER: &str = include_str!("../fixtures/mtggoldfish/user_decks.html");
pub const FIXTURE_GOLDFISH_1: &str =
    include_str!("../fixtures/mtggoldfish/decks/1234567.html");
pub const FIXTURE_ARCHIDEKT_USER: &str = include_str!("../fixtures/archidekt/user_decks.json");
pub const FIXTURE_ARCHIDEKT_1: &str = include_str!("../fixtures/archidekt/decks/101.json");
pub const FIXTURE_TAPPEDOUT_USER: &str = include_str!("../fixtures/tappedout/user_decks.html");
pub const FIXTURE_TAPPEDOUT_1: &str =
    include_str!("../fixtures/tappedout/decks/fixture-tappedout-deck.html");

pub fn legacy_help_text(bin: &str) -> String {
    format!(
        "usage: {bin} [-h] [-moxfield username] [-mtggoldfish username] [-archidekt username] [-tappedout username] [-o path]\n                  [-v] [-vv]\n\nMTG-To-Xmage | Download your online MTG decks to the XMage format\n\noptions:\n  -h, --help            show this help message and exit\n  -moxfield username    Your username for Moxfield\n  -mtggoldfish username\n                        Your username for MtgGoldfish\n  -archidekt username   Your username for Archidekt\n  -tappedout username   Your username for Tappedout\n  -o path               Path to the folder to download your decks to\n  -v                    Verbose mode\n  -vv                   Super Verbose mode\n"
    )
}

pub fn normalize_source(raw: &str) -> Result<&'static str> {
    let norm = raw.trim().to_ascii_lowercase().replace(['-', '_', ' '], "");
    match norm.as_str() {
        "moxfield" => Ok("moxfield"),
        "mtggoldfish" | "goldfish" | "mtgg" => Ok("mtggoldfish"),
        "archidekt" | "archideckt" => Ok("archidekt"),
        "tappedout" | "tapped" => Ok("tappedout"),
        other => bail!(
            "bad_source: unknown source '{other}' (expected moxfield, mtggoldfish, archidekt or tappedout)"
        ),
    }
}

/// Output subfolder for each source, preserving upstream's layout:
/// Moxfield writes directly under `<folder>/<format>/`, the other three under
/// `<folder>/<source-folder>/<format>/`.
pub fn source_folder(source: &str) -> Option<&'static str> {
    match source {
        "moxfield" => None,
        "mtggoldfish" => Some("MtgGoldfish"),
        "archidekt" => Some("Archidekt"),
        "tappedout" => Some("Tappedout"),
        _ => None,
    }
}

pub fn public_only_note(source: &str) -> Option<&'static str> {
    match source {
        "moxfield" => Some("Only public decks are searchable in Moxfield"),
        "mtggoldfish" => Some("Only legal decks are searchable in MtgGoldfish"),
        "archidekt" => Some("Only public decks are searchable in Archidekt"),
        "tappedout" => Some("Only public decks are searchable in Tappedout"),
        _ => None,
    }
}

pub fn legacy_start_message(source: &str, username: &str) -> String {
    let label = match source {
        "moxfield" => "Moxfield",
        "mtggoldfish" => "MtgGoldfish",
        "archidekt" => "Archidekt",
        "tappedout" => "Tappedout",
        _ => source,
    };
    format!("Starting {label} | {username}")
}

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

pub fn fixture_entries() -> Vec<(&'static str, &'static [u8])> {
    vec![
        ("fixtures/moxfield/user_decks.json", FIXTURE_MOXFIELD_USER.as_bytes()),
        ("fixtures/moxfield/decks/arcades-aggro.json", FIXTURE_MOXFIELD_1.as_bytes()),
        ("fixtures/moxfield/decks/fixture-modern.json", FIXTURE_MOXFIELD_2.as_bytes()),
        ("fixtures/mtggoldfish/user_decks.html", FIXTURE_GOLDFISH_USER.as_bytes()),
        ("fixtures/mtggoldfish/decks/1234567.html", FIXTURE_GOLDFISH_1.as_bytes()),
        ("fixtures/archidekt/user_decks.json", FIXTURE_ARCHIDEKT_USER.as_bytes()),
        ("fixtures/archidekt/decks/101.json", FIXTURE_ARCHIDEKT_1.as_bytes()),
        ("fixtures/tappedout/user_decks.html", FIXTURE_TAPPEDOUT_USER.as_bytes()),
        (
            "fixtures/tappedout/decks/fixture-tappedout-deck.html",
            FIXTURE_TAPPEDOUT_1.as_bytes(),
        ),
    ]
}

/// `(name, sha256, bytes)` for every embedded fixture, sorted by name.
pub fn fixture_hashes() -> Vec<(String, String, usize)> {
    let mut out: Vec<(String, String, usize)> = fixture_entries()
        .into_iter()
        .map(|(name, bytes)| {
            (
                name.to_string(),
                port_core::sha256_hex(bytes),
                bytes.len(),
            )
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

pub fn embedded_fixture(path: &str) -> Option<&'static str> {
    fixture_entries()
        .into_iter()
        .find(|(name, _)| *name == path)
        .and_then(|(_, bytes)| std::str::from_utf8(bytes).ok())
}

// ---------------------------------------------------------------------------
// Deck model
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeckCard {
    pub quantity: u32,
    pub name: String,
    pub set: String,
    pub set_nr: String,
    pub layout: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Deck {
    pub source: String,
    pub username: String,
    pub deck_id: String,
    pub name: String,
    pub format: String,
    pub public_url: Option<String>,
    #[serde(default)]
    pub commanders: Vec<DeckCard>,
    #[serde(default)]
    pub companions: Vec<DeckCard>,
    #[serde(default)]
    pub mainboard: Vec<DeckCard>,
    #[serde(default)]
    pub sideboard: Vec<DeckCard>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct UserDeckRef {
    pub deck_id: String,
    pub name: String,
    pub public_url: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Conversion {
    pub content: String,
    pub problematic: Vec<String>,
}

pub fn card_count(deck: &Deck) -> u32 {
    let side = if deck.format == "commander" {
        &deck.commanders
    } else {
        &deck.sideboard
    };
    deck.mainboard
        .iter()
        .chain(side.iter())
        .map(|c| c.quantity)
        .sum()
}

fn json_str<'a>(v: &'a Value, key: &str, ctx: &str) -> Result<&'a str> {
    v.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("bad_payload: {ctx} missing string field '{key}'"))
}

fn json_u32(v: &Value, ctx: &str) -> Result<u32> {
    if let Some(n) = v.as_u64() {
        return u32::try_from(n).map_err(|_| anyhow!("bad_payload: {ctx} quantity out of range"));
    }
    if let Some(s) = v.as_str() {
        return s
            .trim()
            .parse::<u32>()
            .map_err(|_| anyhow!("bad_payload: {ctx} quantity '{s}' is not an integer"));
    }
    bail!("bad_payload: {ctx} quantity must be an integer")
}

fn parse_json_object(raw: &str, ctx: &str) -> Result<Value> {
    let value: Value =
        serde_json::from_str(raw).map_err(|e| anyhow!("bad_payload: {ctx} is not valid JSON: {e}"))?;
    if !value.is_object() {
        bail!("bad_payload: {ctx} must be a JSON object");
    }
    Ok(value)
}

// ---------------------------------------------------------------------------
// Moxfield
// ---------------------------------------------------------------------------

pub fn parse_moxfield_user_list(raw: &str) -> Result<Vec<UserDeckRef>> {
    let v = parse_json_object(raw, "Moxfield user deck list")?;
    let data = v
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("bad_payload: Moxfield user deck list missing 'data' array"))?;
    let mut out = Vec::new();
    for (idx, entry) in data.iter().enumerate() {
        let ctx = format!("Moxfield user deck[{idx}]");
        let deck_id = json_str(entry, "publicId", &ctx)?.to_string();
        let name = json_str(entry, "name", &ctx)?.to_string();
        let public_url = entry
            .get("publicUrl")
            .and_then(Value::as_str)
            .map(str::to_string);
        out.push(UserDeckRef {
            deck_id,
            name,
            public_url,
        });
    }
    Ok(out)
}

fn parse_moxfield_section(value: Option<&Value>, ctx: &str) -> Result<Vec<DeckCard>> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    if value.is_null() {
        return Ok(Vec::new());
    }
    let map = value
        .as_object()
        .ok_or_else(|| anyhow!("bad_payload: Moxfield {ctx} must be an object"))?;
    let mut out = Vec::new();
    for (key, entry) in map {
        let card = entry
            .get("card")
            .ok_or_else(|| anyhow!("bad_payload: Moxfield {ctx} card '{key}' missing 'card'"))?;
        let quantity = entry
            .get("quantity")
            .ok_or_else(|| anyhow!("bad_payload: Moxfield {ctx} card '{key}' missing 'quantity'"))?;
        let quantity = json_u32(quantity, &format!("Moxfield {ctx} card '{key}'"))?;
        let name = json_str(card, "name", &format!("Moxfield {ctx} card '{key}'"))?;
        let set_raw = json_str(card, "set", &format!("Moxfield {ctx} card '{key}'"))?;
        let cn = json_str(card, "cn", &format!("Moxfield {ctx} card '{key}'"))?;
        let layout = card
            .get("layout")
            .and_then(Value::as_str)
            .unwrap_or("normal")
            .to_string();
        // Upstream promo/collector-number preservation rules.
        let mut set = set_raw.to_ascii_uppercase();
        let mut set_nr = cn.to_string();
        if set_nr
            .chars()
            .last()
            .map(|c| c.is_alphabetic())
            .unwrap_or(false)
        {
            set_nr.pop();
            if set.is_empty() {
                bail!("bad_payload: Moxfield {ctx} card '{key}' has empty set after promo strip");
            }
            set = set[1..].to_string();
        }
        if set == "PLST" {
            let (new_set, new_nr) = set_nr.split_once('-').ok_or_else(|| {
                anyhow!("bad_card: PLST collector number '{set_nr}' for '{key}' has no '-'")
            })?;
            set = new_set.to_string();
            set_nr = new_nr.to_string();
        }
        out.push(DeckCard {
            quantity,
            name: name.to_string(),
            set,
            set_nr,
            layout,
        });
    }
    Ok(out)
}

pub fn parse_moxfield_deck(
    raw: &str,
    username: &str,
    fallback_id: &str,
    fallback_name: Option<&str>,
) -> Result<Deck> {
    let v = parse_json_object(raw, "Moxfield deck")?;
    let deck_id = v
        .get("publicId")
        .and_then(Value::as_str)
        .unwrap_or(fallback_id)
        .to_string();
    let name = fallback_name
        .map(str::to_string)
        .or_else(|| v.get("name").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_else(|| deck_id.clone());
    let format = v
        .get("format")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("bad_payload: Moxfield deck '{deck_id}' missing format"))?;
    let commanders = parse_moxfield_section(v.get("commanders"), "commanders")?;
    let companions = parse_moxfield_section(v.get("companions"), "companions")?;
    let mainboard = parse_moxfield_section(v.get("mainboard"), "mainboard")?;
    if mainboard.is_empty() {
        bail!("bad_payload: Moxfield deck '{deck_id}' has no mainboard cards");
    }
    let sideboard = parse_moxfield_section(v.get("sideboard"), "sideboard")?;
    let public_url = v
        .get("publicUrl")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| Some(format!("https://www.moxfield.com/decks/{deck_id}")));
    Ok(Deck {
        source: "moxfield".to_string(),
        username: username.to_string(),
        deck_id,
        name,
        format,
        public_url,
        commanders,
        companions,
        mainboard,
        sideboard,
    })
}

// ---------------------------------------------------------------------------
// HTML helpers + MTGGoldfish
// ---------------------------------------------------------------------------

pub fn html_unescape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'&' {
            if let Some(rel) = input[i..].find(';') {
                let end = i + rel;
                if rel <= 12 {
                    let entity = &input[i + 1..end];
                    let decoded = match entity {
                        "amp" => Some("&".to_string()),
                        "lt" => Some("<".to_string()),
                        "gt" => Some(">".to_string()),
                        "quot" => Some("\"".to_string()),
                        "apos" | "#39" | "#x27" => Some("'".to_string()),
                        "nbsp" => Some(" ".to_string()),
                        _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                            u32::from_str_radix(&entity[2..], 16)
                                .ok()
                                .and_then(char::from_u32)
                                .map(|c| c.to_string())
                        }
                        _ if entity.starts_with('#') => entity[1..]
                            .parse::<u32>()
                            .ok()
                            .and_then(char::from_u32)
                            .map(|c| c.to_string()),
                        _ => None,
                    };
                    if let Some(d) = decoded {
                        out.push_str(&d);
                        i = end + 1;
                        continue;
                    }
                }
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn strip_tags(input: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

fn html_title_name(raw: &str) -> Option<String> {
    let start = raw.find("<title>")? + "<title>".len();
    let end = raw[start..].find("</title>")? + start;
    let title = html_unescape(raw[start..end].trim());
    let name = title.split(" - ").next().unwrap_or(&title).trim();
    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

pub fn parse_mtggoldfish_user_list(raw: &str) -> Result<Vec<UserDeckRef>> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while let Some(rel) = raw[pos..].find("href=\"/deck/") {
        let start = pos + rel + "href=\"/deck/".len();
        let tail = &raw[start..];
        let digits: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.len() != 7 {
            pos = start;
            continue;
        }
        let after_id = start + digits.len();
        let rest = &raw[after_id..];
        if !rest.starts_with("\">") {
            pos = after_id;
            continue;
        }
        let name_start = after_id + 2;
        let Some(end_rel) = raw[name_start..].find("</a>") else {
            break;
        };
        let name = html_unescape(&strip_tags(&raw[name_start..name_start + end_rel]))
            .trim()
            .to_string();
        if name.is_empty() {
            pos = name_start + end_rel + 4;
            continue;
        }
        out.push(UserDeckRef {
            deck_id: digits.clone(),
            name,
            public_url: Some(format!("https://www.mtggoldfish.com/deck/{digits}")),
        });
        pos = name_start + end_rel + 4;
    }
    Ok(out)
}

fn parse_goldfish_cards(section: &str, ctx: &str) -> Result<Vec<DeckCard>> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while let Some(rel) = section[pos..].find("data-card-id=\"") {
        let attr_start = pos + rel;
        let value_start = attr_start + "data-card-id=\"".len();
        let Some(end_rel) = section[value_start..].find('"') else {
            bail!("bad_payload: MTGGoldfish {ctx} has unterminated data-card-id");
        };
        let value = &section[value_start..value_start + end_rel];
        let Some(open_rel) = value.rfind('[') else {
            bail!("bad_payload: MTGGoldfish {ctx} card id '{value}' missing [SET]");
        };
        if !value.ends_with(']') {
            bail!("bad_payload: MTGGoldfish {ctx} card id '{value}' has malformed set suffix");
        }
        let raw_name = &value[..open_rel];
        let set = value[open_rel + 1..value.len() - 1].trim().to_string();
        let mut name = html_unescape(raw_name).trim().to_string();
        if let Some(cut) = name.find('<') {
            name = name[..cut].trim().to_string();
        }
        if name.is_empty() || set.is_empty() {
            bail!("bad_payload: MTGGoldfish {ctx} card id '{value}' has empty name or set");
        }
        let before = &section[..attr_start];
        let Some(q_marker) = before.rfind("<td class='text-right'>") else {
            bail!("bad_payload: MTGGoldfish {ctx} card '{name}' missing quantity cell");
        };
        let q_tail = &before[q_marker + "<td class='text-right'>".len()..];
        let q_text: String = q_tail
            .trim_start()
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if q_text.is_empty() {
            bail!("bad_payload: MTGGoldfish {ctx} card '{name}' missing quantity");
        }
        let quantity: u32 = q_text
            .parse()
            .map_err(|_| anyhow!("bad_payload: MTGGoldfish {ctx} bad quantity '{q_text}'"))?;
        out.push(DeckCard {
            quantity,
            name,
            set,
            set_nr: "-1".to_string(),
            layout: "normal".to_string(),
        });
        pos = value_start + end_rel + 1;
    }
    Ok(out)
}

fn goldfish_input_value(raw: &str, id: &str) -> Option<String> {
    let marker = format!("id=\"{id}\"");
    let idx = raw.find(&marker)? + marker.len();
    let tail = &raw[idx..];
    let tag_end = tail.find('>')?;
    let tag = &tail[..tag_end];
    let v_idx = tag.find("value=\"")? + "value=\"".len();
    let v_rest = &tag[v_idx..];
    let v_end = v_rest.find('"')?;
    Some(html_unescape(&v_rest[..v_end]).trim().to_string())
}

pub fn parse_mtggoldfish_deck(
    raw: &str,
    username: &str,
    fallback_id: &str,
    fallback_name: Option<&str>,
) -> Result<Deck> {
    let fmt_idx = raw
        .find("Format: ")
        .ok_or_else(|| anyhow!("bad_payload: MTGGoldfish deck missing 'Format:'"))?;
    let fmt_rest = &raw[fmt_idx + "Format: ".len()..];
    let format_line = fmt_rest.split(['\n', '\r']).next().unwrap_or("");
    let format = strip_tags(format_line).trim().to_ascii_lowercase();
    if format.is_empty() {
        bail!("bad_payload: MTGGoldfish deck has empty Format value");
    }
    let main_commander = goldfish_input_value(raw, "deck_input_commander").unwrap_or_default();
    let alt_commander = goldfish_input_value(raw, "deck_input_commander_alt").unwrap_or_default();
    let divider = "<th colspan='4'>\nSideboard";
    let (main_section, side_section) = if let Some(idx) = raw.find(divider) {
        (&raw[..idx], &raw[idx + divider.len()..])
    } else {
        (raw, "")
    };
    let mut commanders = Vec::new();
    let mut mainboard = Vec::new();
    for card in parse_goldfish_cards(main_section, "mainboard")? {
        if !main_commander.is_empty() && card.name == main_commander
            || !alt_commander.is_empty() && card.name == alt_commander
        {
            commanders.push(card);
        } else {
            mainboard.push(card);
        }
    }
    if mainboard.is_empty() {
        bail!("bad_payload: MTGGoldfish deck '{fallback_id}' has no mainboard cards");
    }
    let sideboard = parse_goldfish_cards(side_section, "sideboard")?;
    let name = fallback_name
        .map(str::to_string)
        .or_else(|| html_title_name(raw))
        .unwrap_or_else(|| fallback_id.to_string());
    Ok(Deck {
        source: "mtggoldfish".to_string(),
        username: username.to_string(),
        deck_id: fallback_id.to_string(),
        name,
        format,
        public_url: Some(format!("https://www.mtggoldfish.com/deck/{fallback_id}")),
        commanders,
        companions: Vec::new(),
        mainboard,
        sideboard,
    })
}

// ---------------------------------------------------------------------------
// Archidekt
// ---------------------------------------------------------------------------

pub fn parse_archidekt_user_list(raw: &str) -> Result<Vec<UserDeckRef>> {
    let v = parse_json_object(raw, "Archidekt user deck list")?;
    let results = v
        .get("results")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("bad_payload: Archidekt user list missing 'results' array"))?;
    let mut out = Vec::new();
    for (idx, entry) in results.iter().enumerate() {
        let ctx = format!("Archidekt user deck[{idx}]");
        let id = entry
            .get("id")
            .and_then(|x| {
                x.as_str()
                    .map(str::to_string)
                    .or_else(|| x.as_u64().map(|n| n.to_string()))
            })
            .ok_or_else(|| anyhow!("bad_payload: {ctx} missing id"))?;
        let name = json_str(entry, "name", &ctx)?.to_string();
        out.push(UserDeckRef {
            deck_id: id.clone(),
            name,
            public_url: Some(format!("https://archidekt.com/decks/{id}")),
        });
    }
    Ok(out)
}

pub fn archidekt_format(value: &Value) -> Result<&'static str> {
    let n = if let Some(n) = value.as_i64() {
        n
    } else if let Some(s) = value.as_str() {
        s.trim()
            .parse::<i64>()
            .map_err(|_| anyhow!("unknown_format: Archidekt deckFormat '{s}' is not numeric"))?
    } else {
        bail!("bad_payload: Archidekt deckFormat must be an integer");
    };
    match n {
        1 => Ok("idk1"),
        3 => Ok("commander"),
        15 => Ok("pioneer"),
        16 => Ok("historic"),
        other => bail!("unknown_format: unsupported Archidekt deckFormat {other}"),
    }
}

pub fn parse_archidekt_deck(
    raw: &str,
    username: &str,
    fallback_id: &str,
    fallback_name: Option<&str>,
) -> Result<Deck> {
    let v = parse_json_object(raw, "Archidekt deck")?;
    let format = archidekt_format(
        v.get("deckFormat")
            .ok_or_else(|| anyhow!("bad_payload: Archidekt deck missing 'deckFormat'"))?,
    )?
    .to_string();
    let cards = v
        .get("cards")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("bad_payload: Archidekt deck missing 'cards' array"))?;
    let mut commanders = Vec::new();
    let mut companions = Vec::new();
    let mut mainboard = Vec::new();
    let mut sideboard = Vec::new();
    for (idx, entry) in cards.iter().enumerate() {
        let ctx = format!("Archidekt card[{idx}]");
        let quantity = json_u32(
            entry
                .get("quantity")
                .ok_or_else(|| anyhow!("bad_payload: {ctx} missing quantity"))?,
            &ctx,
        )?;
        let card = entry
            .get("card")
            .ok_or_else(|| anyhow!("bad_payload: {ctx} missing card"))?;
        let name = json_str(
            card.get("oracleCard")
                .ok_or_else(|| anyhow!("bad_payload: {ctx} missing oracleCard"))?,
            "name",
            &ctx,
        )?;
        let edition = card
            .get("edition")
            .ok_or_else(|| anyhow!("bad_payload: {ctx} missing edition"))?;
        let set = json_str(edition, "editioncode", &ctx)?.to_ascii_uppercase();
        let categories = entry
            .get("categories")
            .and_then(Value::as_array)
            .ok_or_else(|| anyhow!("bad_payload: {ctx} missing categories array"))?;
        let first = categories
            .first()
            .and_then(Value::as_str)
            .unwrap_or("");
        let deck_card = DeckCard {
            quantity,
            name: name.to_string(),
            set,
            set_nr: "-1".to_string(),
            layout: "normal".to_string(),
        };
        match first {
            "Commander" => commanders.push(deck_card),
            "Companion" => companions.push(deck_card),
            "Sideboard" => sideboard.push(deck_card),
            _ => mainboard.push(deck_card),
        }
    }
    if mainboard.is_empty() {
        bail!("bad_payload: Archidekt deck '{fallback_id}' has no mainboard cards");
    }
    let deck_id = v
        .get("id")
        .and_then(|x| {
            x.as_str()
                .map(str::to_string)
                .or_else(|| x.as_u64().map(|n| n.to_string()))
        })
        .unwrap_or_else(|| fallback_id.to_string());
    let name = fallback_name
        .map(str::to_string)
        .or_else(|| v.get("name").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_else(|| deck_id.clone());
    Ok(Deck {
        source: "archidekt".to_string(),
        username: username.to_string(),
        deck_id: deck_id.clone(),
        name,
        format,
        public_url: Some(format!("https://archidekt.com/decks/{deck_id}")),
        commanders,
        companions,
        mainboard,
        sideboard,
    })
}

// ---------------------------------------------------------------------------
// TappedOut
// ---------------------------------------------------------------------------

pub fn parse_tappedout_user_list(raw: &str) -> Result<Vec<UserDeckRef>> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    let marker = "title=\"mtg decks - ";
    while let Some(rel) = raw[pos..].find(marker) {
        let name_start = pos + rel + marker.len();
        let Some(name_end_rel) = raw[name_start..].find('"') else {
            break;
        };
        let name = html_unescape(&raw[name_start..name_start + name_end_rel])
            .trim()
            .to_string();
        let after_title = name_start + name_end_rel + 1;
        let Some(href_rel) = raw[after_title..].find("href=\"/mtg-decks/") else {
            break;
        };
        let id_start = after_title + href_rel + "href=\"/mtg-decks/".len();
        let Some(id_end_rel) = raw[id_start..].find("/\">") else {
            break;
        };
        let deck_id = raw[id_start..id_start + id_end_rel].trim().to_string();
        if !name.is_empty() && !deck_id.is_empty() {
            out.push(UserDeckRef {
                deck_id: deck_id.clone(),
                name,
                public_url: Some(format!("https://tappedout.net/mtg-decks/{deck_id}/")),
            });
        }
        pos = id_start + id_end_rel + 3;
    }
    Ok(out)
}

fn tappedout_legendary_names(raw: &str) -> (String, String, String) {
    let mut main_commander = String::new();
    let mut alt_commander = String::new();
    let mut companion = String::new();
    let mut pos = 0usize;
    while let Some(rel) = raw[pos..].find("<h3") {
        let h3_start = pos + rel;
        let Some(open_end_rel) = raw[h3_start..].find('>') else {
            break;
        };
        let content_start = h3_start + open_end_rel + 1;
        let Some(close_rel) = raw[content_start..].find("</h3>") else {
            break;
        };
        let heading = strip_tags(&raw[content_start..content_start + close_rel])
            .trim()
            .to_ascii_lowercase();
        let section_start = content_start + close_rel + "</h3>".len();
        let section_end = raw[section_start..]
            .find("<h3")
            .map(|i| section_start + i)
            .unwrap_or(raw.len());
        let section = &raw[section_start..section_end];
        let mut names = Vec::new();
        let mut p = 0usize;
        while let Some(nrel) = section[p..].find("card-type-legendary") {
            let idx = p + nrel;
            let tag_end = section[idx..].find('>').map(|i| idx + i).unwrap_or(section.len());
            let tag_and_rest = &section[idx..];
            let anchor_end = tag_end.min(section.len());
            let tag_slice = &section[idx..anchor_end];
            if let Some(d_rel) = tag_slice.find("data-name=\"") {
                let ds = idx + d_rel + "data-name=\"".len();
                if let Some(de) = section[ds..].find('"') {
                    names.push(html_unescape(&section[ds..ds + de]).trim().to_string());
                }
            }
            let _ = tag_and_rest;
            p = idx + "card-type-legendary".len();
        }
        if heading.contains("commander") {
            if let Some(n) = names.first() {
                main_commander = n.clone();
            }
            if let Some(n) = names.get(1) {
                alt_commander = n.clone();
            }
        } else if heading.contains("companion") {
            if let Some(n) = names.first() {
                companion = n.clone();
            }
        }
        pos = section_start;
    }
    (main_commander, alt_commander, companion)
}

fn parse_tappedout_line(line: &str) -> Option<DeckCard> {
    let line = line.trim();
    if line.is_empty() {
        return None;
    }
    let (qty_str, rest) = line.split_once(' ')?;
    if qty_str.is_empty() || qty_str.len() > 2 || !qty_str.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let quantity: u32 = qty_str.parse().ok()?;
    let open_idx = rest.rfind(" (")?;
    let name = rest[..open_idx].trim().to_string();
    let after = &rest[open_idx + 2..];
    let close_idx = after.find(')')?;
    let set = after[..close_idx].trim().to_string();
    if name.is_empty()
        || set.is_empty()
        || set.len() > 6
        || !set.chars().all(|c| c.is_ascii_alphanumeric())
    {
        return None;
    }
    let collector = after[close_idx + 1..].trim();
    if collector.is_empty()
        || collector.len() > 4
        || !collector.chars().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    Some(DeckCard {
        quantity,
        name,
        set,
        set_nr: collector.to_string(),
        layout: "normal".to_string(),
    })
}

pub fn parse_tappedout_deck(
    raw: &str,
    username: &str,
    fallback_id: &str,
    fallback_name: Option<&str>,
) -> Result<Deck> {
    let marker = "<a class=\"btn btn-success btn-xs\"";
    let idx = raw
        .find(marker)
        .ok_or_else(|| anyhow!("bad_payload: TappedOut deck missing format button"))?;
    let after_marker = &raw[idx + marker.len()..];
    let gt = after_marker
        .find('>')
        .ok_or_else(|| anyhow!("bad_payload: TappedOut deck malformed format button"))?;
    let fmt_rest = &after_marker[gt + 1..];
    let fmt_raw = fmt_rest
        .split(['\n', '\r', '<'])
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if fmt_raw.is_empty() {
        bail!("bad_payload: TappedOut deck has empty format label");
    }
    let format = if fmt_raw.contains("commander") || fmt_raw.contains("edh") {
        "commander".to_string()
    } else {
        fmt_raw.replacen('*', "", 2).trim().to_string()
    };
    let (main_commander, alt_commander, main_companion) = tappedout_legendary_names(raw);
    let ta_marker = raw
        .find("id=\"mtga-textarea\"")
        .map(|i| (i, true))
        .or_else(|| raw.find("id='mtga-textarea'").map(|i| (i, false)));
    let Some((ta_idx, _)) = ta_marker else {
        bail!("bad_payload: TappedOut deck missing mtga-textarea");
    };
    let Some(open_rel) = raw[ta_idx..].find('>') else {
        bail!("bad_payload: TappedOut deck malformed mtga-textarea");
    };
    let content_start = ta_idx + open_rel + 1;
    let content_end = raw[content_start..]
        .find("</textarea>")
        .map(|i| content_start + i)
        .unwrap_or(raw.len());
    let cards_text = html_unescape(&strip_tags(&raw[content_start..content_end]));
    let (main_text, side_text) = if let Some(idx) = cards_text.find("\n\n") {
        (&cards_text[..idx], &cards_text[idx + 2..])
    } else {
        (&cards_text[..], "")
    };
    let mut commanders = Vec::new();
    let mut mainboard = Vec::new();
    for line in main_text.lines() {
        let Some(card) = parse_tappedout_line(line) else {
            continue;
        };
        if (!main_commander.is_empty() && card.name == main_commander)
            || (!alt_commander.is_empty() && card.name == alt_commander)
        {
            commanders.push(card);
        } else {
            mainboard.push(card);
        }
    }
    let mut companions = Vec::new();
    let mut sideboard = Vec::new();
    for line in side_text.lines() {
        let Some(card) = parse_tappedout_line(line) else {
            continue;
        };
        if !main_companion.is_empty() && card.name == main_companion {
            companions.push(card);
        } else {
            sideboard.push(card);
        }
    }
    if mainboard.is_empty() {
        bail!("bad_payload: TappedOut deck '{fallback_id}' has no mainboard cards");
    }
    let name = fallback_name
        .map(str::to_string)
        .or_else(|| html_title_name(raw))
        .unwrap_or_else(|| fallback_id.to_string());
    Ok(Deck {
        source: "tappedout".to_string(),
        username: username.to_string(),
        deck_id: fallback_id.to_string(),
        name,
        format,
        public_url: Some(format!("https://tappedout.net/mtg-decks/{fallback_id}/")),
        commanders,
        companions,
        mainboard,
        sideboard,
    })
}

// ---------------------------------------------------------------------------
// Embedded fixture fetch
// ---------------------------------------------------------------------------

pub fn fixture_decks(source: &str, username: &str) -> Result<Vec<Deck>> {
    let source = normalize_source(source)?;
    if username != FIXTURE_USERNAME {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    match source {
        "moxfield" => {
            for entry in parse_moxfield_user_list(FIXTURE_MOXFIELD_USER)? {
                let path = format!("fixtures/moxfield/decks/{}.json", entry.deck_id);
                let raw = embedded_fixture(&path)
                    .ok_or_else(|| anyhow!("not_found: embedded fixture missing {path}"))?;
                let mut deck = parse_moxfield_deck(
                    raw,
                    username,
                    &entry.deck_id,
                    Some(&entry.name),
                )?;
                deck.public_url = entry.public_url.or(deck.public_url);
                out.push(deck);
            }
        }
        "mtggoldfish" => {
            for entry in parse_mtggoldfish_user_list(FIXTURE_GOLDFISH_USER)? {
                let path = format!("fixtures/mtggoldfish/decks/{}.html", entry.deck_id);
                let raw = embedded_fixture(&path)
                    .ok_or_else(|| anyhow!("not_found: embedded fixture missing {path}"))?;
                let mut deck = parse_mtggoldfish_deck(
                    raw,
                    username,
                    &entry.deck_id,
                    Some(&entry.name),
                )?;
                deck.public_url = entry.public_url.or(deck.public_url);
                out.push(deck);
            }
        }
        "archidekt" => {
            for entry in parse_archidekt_user_list(FIXTURE_ARCHIDEKT_USER)? {
                let path = format!("fixtures/archidekt/decks/{}.json", entry.deck_id);
                let raw = embedded_fixture(&path)
                    .ok_or_else(|| anyhow!("not_found: embedded fixture missing {path}"))?;
                let mut deck = parse_archidekt_deck(
                    raw,
                    username,
                    &entry.deck_id,
                    Some(&entry.name),
                )?;
                deck.public_url = entry.public_url.or(deck.public_url);
                out.push(deck);
            }
        }
        "tappedout" => {
            for entry in parse_tappedout_user_list(FIXTURE_TAPPEDOUT_USER)? {
                let path = format!("fixtures/tappedout/decks/{}.html", entry.deck_id);
                let raw = embedded_fixture(&path)
                    .ok_or_else(|| anyhow!("not_found: embedded fixture missing {path}"))?;
                let mut deck = parse_tappedout_deck(
                    raw,
                    username,
                    &entry.deck_id,
                    Some(&entry.name),
                )?;
                deck.public_url = entry.public_url.or(deck.public_url);
                out.push(deck);
            }
        }
        _ => unreachable!(),
    }
    Ok(out)
}

/// Parse a single user-supplied deck payload (permission-mode import).
pub fn parse_deck_payload(
    source: &str,
    raw: &str,
    username: &str,
    deck_id: &str,
    name_override: Option<&str>,
) -> Result<Deck> {
    let source = normalize_source(source)?;
    match source {
        "moxfield" => parse_moxfield_deck(raw, username, deck_id, name_override),
        "mtggoldfish" => parse_mtggoldfish_deck(raw, username, deck_id, name_override),
        "archidekt" => parse_archidekt_deck(raw, username, deck_id, name_override),
        "tappedout" => parse_tappedout_deck(raw, username, deck_id, name_override),
        _ => unreachable!(),
    }
}

// ---------------------------------------------------------------------------
// Conversion + XMage writer
// ---------------------------------------------------------------------------

pub fn clean_card_name(name: &str, layout: &str) -> (String, bool) {
    if name.contains("//") && layout != "split" {
        let idx = name.find("//").unwrap_or(0);
        let cut = idx.saturating_sub(1);
        let short = name[..cut].trim_end().to_string();
        (short, true)
    } else {
        (name.to_string(), false)
    }
}

pub fn convert_deck_to_xmage(deck: &Deck) -> Conversion {
    let mainboard = &deck.mainboard;
    let sideboard: Vec<DeckCard> = if deck.format == "commander" {
        deck.commanders.clone()
    } else {
        deck.sideboard.clone()
    };
    let mut content = String::new();
    let mut problematic = Vec::new();
    for card in mainboard {
        let (name, was_problematic) = clean_card_name(&card.name, &card.layout);
        if was_problematic {
            problematic.push(card.name.clone());
        }
        content.push_str(&format!(
            "{} [{}:{}] {}\n",
            card.quantity, card.set, card.set_nr, name
        ));
    }
    for card in &sideboard {
        let (name, was_problematic) = clean_card_name(&card.name, &card.layout);
        if was_problematic {
            problematic.push(card.name.clone());
        }
        content.push_str(&format!(
            "SB: {} [{}:{}] {}\n",
            card.quantity, card.set, card.set_nr, name
        ));
    }
    Conversion {
        content,
        problematic,
    }
}

pub fn problematic_message(count: usize) -> String {
    format!("     [!] {count} card(s) might not have been imported incorrectly, check your deck.")
}

pub fn sanitize_component(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .filter(|c| !matches!(c, '\\' | '/' | ':' | '*' | '?' | '<' | '>' | '|'))
        .collect();
    if cleaned.trim().is_empty() {
        "deck".to_string()
    } else {
        cleaned
    }
}

pub fn output_path(out_dir: &Path, source: &str, deck_name: &str, format: &str) -> PathBuf {
    let mut base = out_dir.to_path_buf();
    if let Some(folder) = source_folder(source) {
        base = base.join(folder);
    }
    let fmt = sanitize_component(format.trim());
    base = base.join(fmt);
    base.join(format!("{}.dck", sanitize_component(deck_name)))
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DckWrite {
    pub path: PathBuf,
    pub content: String,
    pub problematic: Vec<String>,
    pub bytes: usize,
}

pub fn write_dck(out_dir: &Path, deck: &Deck) -> Result<DckWrite> {
    let conversion = convert_deck_to_xmage(deck);
    let path = output_path(out_dir, &deck.source, &deck.name, &deck.format);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("create output dir {}", parent.display()))?;
    }
    fs::write(&path, conversion.content.as_bytes())
        .with_context(|| format!("write {}", path.display()))?;
    Ok(DckWrite {
        bytes: conversion.content.len(),
        path,
        content: conversion.content,
        problematic: conversion.problematic,
    })
}

// ---------------------------------------------------------------------------
// Legacy config.json + wrappers
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct LegacyConfig {
    pub folder: String,
    pub moxfield: String,
    pub mtggoldfish: String,
    pub archidekt: String,
    pub tappedout: String,
}

impl Default for LegacyConfig {
    fn default() -> Self {
        Self {
            folder: String::new(),
            moxfield: String::new(),
            mtggoldfish: String::new(),
            archidekt: String::new(),
            tappedout: String::new(),
        }
    }
}

/// Saved usernames in the order upstream walks its sources, skipping blanks.
/// Used by the no-flag run mode (`program.py` / shortcut launchers reuse
/// `config.json` when invoked without source flags).
pub fn legacy_saved_pairs(cfg: &LegacyConfig) -> Vec<(&'static str, String)> {
    let mut pairs = Vec::new();
    for (source, username) in [
        ("moxfield", &cfg.moxfield),
        ("mtggoldfish", &cfg.mtggoldfish),
        ("archidekt", &cfg.archidekt),
        ("tappedout", &cfg.tappedout),
    ] {
        if !username.trim().is_empty() {
            pairs.push((source, username.trim().to_string()));
        }
    }
    pairs
}

pub fn load_config_file(path: &Path) -> Result<LegacyConfig> {
    if !path.exists() {
        return Ok(LegacyConfig::default());
    }
    let raw = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    let value: Value = serde_json::from_str(&raw)
        .map_err(|e| anyhow!("bad_config: {} is not valid JSON: {e}", path.display()))?;
    if !value.is_object() {
        bail!("bad_config: {} must contain a JSON object", path.display());
    }
    let cfg: LegacyConfig = serde_json::from_value(value)
        .map_err(|e| anyhow!("bad_config: {} has invalid fields: {e}", path.display()))?;
    Ok(cfg)
}

pub fn config_pretty_json(cfg: &LegacyConfig) -> Result<String> {
    let value = serde_json::to_value(cfg)?;
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    let mut buf = Vec::new();
    let mut serializer = serde_json::Serializer::with_formatter(&mut buf, formatter);
    value.serialize(&mut serializer)?;
    String::from_utf8(buf).map_err(|e| anyhow!("config serialization failed: {e}"))
}

pub fn save_config_file(path: &Path, cfg: &LegacyConfig) -> Result<String> {
    let text = config_pretty_json(cfg)?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(path, text.as_bytes()).with_context(|| format!("write {}", path.display()))?;
    Ok(text)
}

pub fn wrapper_templates(binary: &str) -> (String, String) {
    let desktop = format!(
        "[Desktop Entry]\nName=Download decks\nExec={binary}\nType=Application\nTerminal=true\n"
    );
    let bat = format!("{binary}\ntimeout 10\n");
    (desktop, bat)
}

// ---------------------------------------------------------------------------
// SQLite persistence / state
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeckRow {
    pub id: i64,
    pub source: String,
    pub username: String,
    pub deck_id: String,
    pub name: String,
    pub format: String,
    pub public_url: Option<String>,
    pub dck_content: String,
    pub card_count: u32,
    pub sha256: String,
    pub origin: String,
    pub problematic_count: u32,
}

pub fn db_config(conn: &Connection) -> Result<LegacyConfig> {
    let mut cfg = LegacyConfig::default();
    for key in CONFIG_KEYS {
        let value: Option<String> = conn
            .query_row(
                "SELECT value FROM config WHERE key = ?1",
                [key],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(v) = value {
            match *key {
                "folder" => cfg.folder = v,
                "moxfield" => cfg.moxfield = v,
                "mtggoldfish" => cfg.mtggoldfish = v,
                "archidekt" => cfg.archidekt = v,
                "tappedout" => cfg.tappedout = v,
                _ => {}
            }
        }
    }
    Ok(cfg)
}

pub fn save_db_config(conn: &Connection, cfg: &LegacyConfig) -> Result<()> {
    let pairs = [
        ("folder", &cfg.folder),
        ("moxfield", &cfg.moxfield),
        ("mtggoldfish", &cfg.mtggoldfish),
        ("archidekt", &cfg.archidekt),
        ("tappedout", &cfg.tappedout),
    ];
    for (key, value) in pairs {
        conn.execute(
            "INSERT INTO config(key, value, updated_at) VALUES (?1, ?2, datetime('now'))
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = datetime('now')",
            params![key, value],
        )?;
    }
    Ok(())
}

pub fn set_config_key(conn: &Connection, key: &str, value: &str) -> Result<Value> {
    if !CONFIG_KEYS.contains(&key) {
        bail!(
            "bad_config: unknown key '{key}' (expected one of {})",
            CONFIG_KEYS.join(", ")
        );
    }
    if value.contains('\n') || value.contains('\r') {
        bail!("bad_config: value for '{key}' must be a single line");
    }
    conn.execute(
        "INSERT INTO config(key, value, updated_at) VALUES (?1, ?2, datetime('now'))
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = datetime('now')",
        params![key, value],
    )?;
    Ok(json!({"updated": true, "key": key, "value": value}))
}

pub fn upsert_deck(
    conn: &Connection,
    deck: &Deck,
    dck_content: &str,
    origin: &str,
) -> Result<()> {
    let sha = port_core::sha256_hex(dck_content.as_bytes());
    let problematic_count = convert_deck_to_xmage(deck).problematic.len() as i64;
    conn.execute(
        "INSERT INTO decks
         (source, username, deck_id, name, format, public_url, dck_content, card_count, sha256, origin, problematic_count)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT(source, username, deck_id) DO UPDATE SET
           name = excluded.name,
           format = excluded.format,
           public_url = excluded.public_url,
           dck_content = excluded.dck_content,
           card_count = excluded.card_count,
           sha256 = excluded.sha256,
           origin = excluded.origin,
           problematic_count = excluded.problematic_count",
        params![
            deck.source,
            deck.username,
            deck.deck_id,
            deck.name,
            deck.format,
            deck.public_url,
            dck_content,
            card_count(deck) as i64,
            sha,
            origin,
            problematic_count
        ],
    )?;
    Ok(())
}

fn deck_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<DeckRow> {
    Ok(DeckRow {
        id: row.get(0)?,
        source: row.get(1)?,
        username: row.get(2)?,
        deck_id: row.get(3)?,
        name: row.get(4)?,
        format: row.get(5)?,
        public_url: row.get(6)?,
        dck_content: row.get(7)?,
        card_count: row.get::<_, i64>(8)? as u32,
        sha256: row.get(9)?,
        origin: row.get(10)?,
        problematic_count: row.get::<_, i64>(11)? as u32,
    })
}

const DECK_COLS: &str = "id, source, username, deck_id, name, format, public_url, dck_content, card_count, sha256, origin, problematic_count";

pub fn load_decks(
    conn: &Connection,
    source: Option<&str>,
    username: Option<&str>,
) -> Result<Vec<DeckRow>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {DECK_COLS} FROM decks
         WHERE (?1 IS NULL OR source = ?1) AND (?2 IS NULL OR username = ?2)
         ORDER BY id"
    ))?;
    let rows = stmt.query_map(params![source, username], deck_from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub fn count_table(conn: &Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap_or(0)
}

pub fn seed_fixture_decks(conn: &Connection, data_dir: &Path) -> Result<usize> {
    if count_table(conn, "decks") > 0 {
        return Ok(0);
    }
    let mut seeded = 0usize;
    for source in SOURCES {
        let decks = fixture_decks(source, FIXTURE_USERNAME)?;
        for deck in &decks {
            let conv = convert_deck_to_xmage(deck);
            upsert_deck(conn, deck, &conv.content, "fixture")?;
            seeded += 1;
        }
    }
    if seeded > 0 {
        for (name, bytes) in fixture_entries() {
            let sha = port_core::sha256_hex(bytes);
            let source = format!("embedded:{name}");
            port_core::record_provenance(data_dir, &source, &sha, bytes.len())?;
        }
    }
    Ok(seeded)
}

#[derive(Clone, Debug)]
pub struct ImportedDeck {
    pub deck: Deck,
    pub dck_content: String,
    pub problematic: Vec<String>,
    pub summary: Value,
}

pub fn import_deck_payload(
    conn: &Connection,
    data_dir: &Path,
    source: &str,
    username: &str,
    deck_id: &str,
    raw: &str,
    name_override: Option<&str>,
    provenance_source: &str,
) -> Result<ImportedDeck> {
    let source = normalize_source(source)?;
    if username.trim().is_empty() {
        bail!("bad_request: username must not be empty");
    }
    if deck_id.trim().is_empty() {
        bail!("bad_request: deck id must not be empty");
    }
    let deck = parse_deck_payload(source, raw, username, deck_id, name_override)?;
    let conv = convert_deck_to_xmage(&deck);
    upsert_deck(conn, &deck, &conv.content, provenance_source)?;
    let sha = port_core::sha256_hex(raw.as_bytes());
    let cards = card_count(&deck);
    conn.execute(
        "INSERT INTO imports(source, kind, ref, sha256, bytes, deck_count, card_count)
         VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6)",
        params![
            source,
            provenance_source,
            format!("{username}/{deck_id}"),
            sha,
            raw.len() as i64,
            cards as i64
        ],
    )?;
    port_core::record_provenance(data_dir, provenance_source, &sha, raw.len())?;
    let summary = json!({
        "imported": true,
        "source": source,
        "username": username,
        "deck_id": deck.deck_id,
        "name": deck.name,
        "format": deck.format,
        "public_url": deck.public_url,
        "cards": cards,
        "sha256": sha,
        "bytes": raw.len(),
        "dck_content": conv.content,
        "problematic": conv.problematic,
        "origin": provenance_source
    });
    Ok(ImportedDeck {
        deck,
        dck_content: conv.content,
        problematic: conv.problematic,
        summary,
    })
}

pub fn export_state(conn: &Connection) -> Result<Value> {
    let config = db_config(conn)?;
    let decks: Vec<Value> = load_decks(conn, None, None)?
        .into_iter()
        .map(|d| {
            json!({
                "source": d.source,
                "username": d.username,
                "deck_id": d.deck_id,
                "name": d.name,
                "format": d.format,
                "public_url": d.public_url,
                "dck_content": d.dck_content,
                "card_count": d.card_count,
                "sha256": d.sha256,
                "origin": d.origin,
                "problematic_count": d.problematic_count
            })
        })
        .collect();
    Ok(json!({
        "schema": STATE_SCHEMA,
        "config": serde_json::to_value(&config)?,
        "decks": decks,
        "count": decks.len(),
        "attribution": ATTRIBUTION
    }))
}

pub fn import_state_document(
    conn: &Connection,
    data_dir: &Path,
    raw: &str,
    provenance_source: &str,
) -> Result<Value> {
    let value: Value = serde_json::from_str(raw)
        .map_err(|e| anyhow!("bad_payload: state document is not valid JSON: {e}"))?;
    if !value.is_object() {
        bail!("bad_payload: state document must be a JSON object");
    }
    let schema = value
        .get("schema")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("bad_payload: state document missing schema"))?;
    if schema != STATE_SCHEMA {
        bail!("bad_payload: unsupported state schema '{schema}' (expected {STATE_SCHEMA})");
    }
    let decks = value
        .get("decks")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("bad_payload: state document missing decks array"))?;
    let mut deck_count = 0usize;
    let mut card_total = 0u32;
    for (idx, entry) in decks.iter().enumerate() {
        let ctx = format!("state decks[{idx}]");
        let source = normalize_source(json_str(entry, "source", &ctx)?)?;
        let username = json_str(entry, "username", &ctx)?;
        let deck_id = json_str(entry, "deck_id", &ctx)?;
        let name = json_str(entry, "name", &ctx)?;
        let format = json_str(entry, "format", &ctx)?;
        let dck_content = json_str(entry, "dck_content", &ctx)?;
        if username.trim().is_empty()
            || deck_id.trim().is_empty()
            || name.trim().is_empty()
            || format.trim().is_empty()
        {
            bail!("bad_payload: {ctx} has an empty required field");
        }
        let public_url = entry.get("public_url").and_then(Value::as_str);
        let origin = entry
            .get("origin")
            .and_then(Value::as_str)
            .unwrap_or("state-import");
        let card_total_deck: u32 = dck_content
            .lines()
            .filter_map(|line| {
                let trimmed = line.trim_start_matches("SB: ");
                trimmed.split_whitespace().next()?.parse::<u32>().ok()
            })
            .sum();
        let sha = port_core::sha256_hex(dck_content.as_bytes());
        let problematic_count = entry
            .get("problematic_count")
            .and_then(Value::as_u64)
            .unwrap_or(0) as i64;
        conn.execute(
            "INSERT INTO decks
             (source, username, deck_id, name, format, public_url, dck_content, card_count, sha256, origin, problematic_count)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(source, username, deck_id) DO UPDATE SET
               name = excluded.name,
               format = excluded.format,
               public_url = excluded.public_url,
               dck_content = excluded.dck_content,
               card_count = excluded.card_count,
               sha256 = excluded.sha256,
               origin = excluded.origin,
               problematic_count = excluded.problematic_count",
            params![
                source,
                username,
                deck_id,
                name,
                format,
                public_url,
                dck_content,
                card_total_deck as i64,
                sha,
                origin,
                problematic_count
            ],
        )?;
        deck_count += 1;
        card_total += card_total_deck;
    }
    if let Some(cfg_val) = value.get("config") {
        let flat: Value = if cfg_val.get("folder").is_some() || cfg_val.get("moxfield").is_some() {
            cfg_val.clone()
        } else {
            json!({"folder": "", "moxfield": "", "mtggoldfish": "", "archidekt": "", "tappedout": ""})
        };
        let cfg: LegacyConfig = serde_json::from_value(flat)
            .map_err(|e| anyhow!("bad_payload: state config invalid: {e}"))?;
        save_db_config(conn, &cfg)?;
    }
    let sha = port_core::sha256_hex(raw.as_bytes());
    conn.execute(
        "INSERT INTO imports(source, kind, ref, sha256, bytes, deck_count, card_count)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            "state",
            provenance_source,
            provenance_source,
            sha,
            raw.len() as i64,
            deck_count as i64,
            card_total as i64
        ],
    )?;
    port_core::record_provenance(data_dir, provenance_source, &sha, raw.len())?;
    Ok(json!({
        "imported": true,
        "schema": STATE_SCHEMA,
        "deck_count": deck_count,
        "card_count": card_total,
        "sha256": sha,
        "bytes": raw.len()
    }))
}

#[cfg(test)]
mod tests;
