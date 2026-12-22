//! Pure behavior for the P21 mtgtools clean-room parity port.
//!
//! Data model (cards/sets), where/where_exactly matching, sorting, grouping,
//! deck string parse/render, deterministic random sample/card/pack, PNG image
//! encoding/decoding and A4 proxy sheet composition. No upstream Python code,
//! no network calls, no scraped data.

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

pub const SNAPSHOT_SCHEMA: &str = "port-p21-mtgtools.snapshot.v1";
pub const ATTRIBUTION: &str = "Clean-room behavior port of mtgtools: local snapshot import, card/set query helpers, saved lists/decks, deck file parse/render, deterministic random sample/pack, local image materialization and PNG proxy sheets. No Scryfall/magicthegathering.io scraping or network calls.";
pub const IMAGE_TYPES: [&str; 6] = ["png", "border_crop", "art_crop", "small", "normal", "large"];
pub const NON_PLAYABLE_LAYOUTS: [&str; 7] = [
    "vanguard",
    "scheme",
    "planar",
    "emblem",
    "token",
    "double_faced_token",
    "art_series",
];

// ---------------------------------------------------------------------------
// Data model
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CardFace {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mana_cost: Option<String>,
    #[serde(default)]
    pub type_line: String,
    #[serde(default)]
    pub oracle_text: String,
    #[serde(default)]
    pub colors: Option<Vec<String>>,
    #[serde(default)]
    pub color_identity: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toughness: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loyalty: Option<String>,
    #[serde(default)]
    pub power_num: Option<f64>,
    #[serde(default)]
    pub toughness_num: Option<f64>,
    #[serde(default)]
    pub loyalty_num: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_uris: Option<BTreeMap<String, String>>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Card {
    pub id: String,
    pub name: String,
    #[serde(rename = "set")]
    pub set: String,
    #[serde(default)]
    pub set_name: String,
    #[serde(default)]
    pub collector_number: String,
    #[serde(default)]
    pub rarity: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mana_cost: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cmc: Option<f64>,
    #[serde(default)]
    pub type_line: String,
    #[serde(default)]
    pub oracle_text: String,
    #[serde(default)]
    pub colors: Option<Vec<String>>,
    #[serde(default)]
    pub color_identity: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toughness: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loyalty: Option<String>,
    #[serde(default)]
    pub power_num: Option<f64>,
    #[serde(default)]
    pub toughness_num: Option<f64>,
    #[serde(default)]
    pub loyalty_num: Option<f64>,
    #[serde(default)]
    pub layout: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_faces: Option<Vec<CardFace>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_uris: Option<BTreeMap<String, String>>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CardSet {
    #[serde(default)]
    pub id: String,
    pub code: String,
    pub name: String,
    #[serde(default)]
    pub set_type: String,
    #[serde(default)]
    pub block: String,
    #[serde(default)]
    pub card_count: i64,
    #[serde(default)]
    pub released_at: String,
}

fn mk_num(s: &str) -> Option<f64> {
    let cleaned: String = s
        .chars()
        .filter(|c| !matches!(c, '+' | '*' | '∞' | '?' | '²' | 'X'))
        .collect();
    if cleaned.is_empty() {
        return Some(0.0);
    }
    cleaned.parse::<f64>().ok()
}

fn recompute_face(face: &mut CardFace) {
    face.power_num = face.power.as_deref().and_then(mk_num);
    face.toughness_num = face.toughness.as_deref().and_then(mk_num);
    face.loyalty_num = face.loyalty.as_deref().and_then(mk_num);
}

pub fn recompute_numeric(card: &mut Card) {
    card.power_num = card.power.as_deref().and_then(mk_num);
    card.toughness_num = card.toughness.as_deref().and_then(mk_num);
    card.loyalty_num = card.loyalty.as_deref().and_then(mk_num);
    if let Some(faces) = &mut card.card_faces {
        for face in faces {
            recompute_face(face);
        }
    }
}

// ---------------------------------------------------------------------------
// Snapshot parsing (local importer; Scryfall snake_case and mtgio camelCase)
// ---------------------------------------------------------------------------

fn value_str(v: &Value, keys: &[&str]) -> Option<String> {
    for key in keys {
        match v.get(*key) {
            Some(Value::String(s)) if !s.trim().is_empty() => return Some(s.trim().to_string()),
            Some(Value::Number(n)) => return Some(n.to_string()),
            _ => {}
        }
    }
    None
}

fn value_f64(v: &Value, keys: &[&str]) -> Option<f64> {
    for key in keys {
        match v.get(*key) {
            Some(Value::Number(n)) => return n.as_f64(),
            Some(Value::String(s)) => {
                if let Ok(n) = s.trim().parse::<f64>() {
                    return Some(n);
                }
            }
            _ => {}
        }
    }
    None
}

fn value_string_list(v: &Value, keys: &[&str]) -> Option<Vec<String>> {
    for key in keys {
        match v.get(*key) {
            Some(Value::Array(items)) => {
                return Some(
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(|s| s.to_string()))
                        .collect(),
                );
            }
            Some(Value::String(s)) => {
                let trimmed = s.trim();
                if trimmed.is_empty() {
                    return Some(Vec::new());
                }
                return Some(
                    trimmed
                        .split(',')
                        .map(|part| part.trim().to_string())
                        .filter(|part| !part.is_empty())
                        .collect(),
                );
            }
            _ => {}
        }
    }
    None
}

fn value_image_uris(v: &Value) -> Option<BTreeMap<String, String>> {
    match v.get("image_uris") {
        Some(Value::Object(map)) => {
            let mut out = BTreeMap::new();
            for (k, val) in map {
                if let Some(s) = val.as_str() {
                    out.insert(k.clone(), s.to_string());
                }
            }
            if out.is_empty() {
                None
            } else {
                Some(out)
            }
        }
        _ => None,
    }
}

fn parse_face(v: &Value) -> Option<CardFace> {
    let name = value_str(v, &["name"])?;
    let mut face = CardFace {
        name,
        mana_cost: value_str(v, &["mana_cost", "manaCost"]),
        type_line: value_str(v, &["type_line", "type", "types"])
            .or_else(|| v.get("types").and_then(|t| t.as_array()).map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            }))
            .unwrap_or_default(),
        oracle_text: value_str(v, &["oracle_text", "text"]).unwrap_or_default(),
        colors: value_string_list(v, &["colors"]),
        color_identity: value_string_list(v, &["color_identity", "colorIdentity"]),
        power: value_str(v, &["power"]),
        toughness: value_str(v, &["toughness"]),
        loyalty: value_str(v, &["loyalty"]),
        power_num: None,
        toughness_num: None,
        loyalty_num: None,
        image_uris: value_image_uris(v),
    };
    recompute_face(&mut face);
    Some(face)
}

fn parse_card(v: &Value, sets_by_code: &BTreeMap<String, CardSet>, default_source: &str) -> Result<Card> {
    let id = value_str(v, &["id", "oracle_id"]).ok_or_else(|| anyhow!("card is missing id"))?;
    let name = value_str(v, &["name"]).ok_or_else(|| anyhow!("card {id} is missing name"))?;
    let set = value_str(v, &["set", "set_code", "setCode"])
        .ok_or_else(|| anyhow!("card {id} is missing set code"))?
        .to_ascii_lowercase();
    let set_name = value_str(v, &["set_name", "setName"])
        .or_else(|| sets_by_code.get(&set).map(|s| s.name.clone()))
        .unwrap_or_default();
    let rarity = value_str(v, &["rarity"])
        .unwrap_or_else(|| "common".to_string())
        .to_ascii_lowercase();
    let mut card = Card {
        id,
        name,
        set,
        set_name,
        collector_number: value_str(v, &["collector_number", "collectorNumber", "number"])
            .unwrap_or_default(),
        rarity,
        mana_cost: value_str(v, &["mana_cost", "manaCost"]),
        cmc: value_f64(v, &["cmc", "convertedManaCost", "converted_mana_cost"]),
        type_line: value_str(v, &["type_line", "type"]).unwrap_or_else(|| {
            v.get("types")
                .and_then(|t| t.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str())
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_default()
        }),
        oracle_text: value_str(v, &["oracle_text", "text"]).unwrap_or_default(),
        colors: value_string_list(v, &["colors"]),
        color_identity: value_string_list(v, &["color_identity", "colorIdentity"]),
        power: value_str(v, &["power"]),
        toughness: value_str(v, &["toughness"]),
        loyalty: value_str(v, &["loyalty"]),
        power_num: None,
        toughness_num: None,
        loyalty_num: None,
        layout: value_str(v, &["layout"]).unwrap_or_else(|| "normal".to_string()),
        card_faces: v
            .get("card_faces")
            .and_then(|f| f.as_array())
            .map(|faces| faces.iter().filter_map(parse_face).collect()),
        image_uris: value_image_uris(v),
    };
    if card.cmc.is_none() {
        card.cmc = Some(0.0);
    }
    if card.type_line.is_empty() && card.oracle_text.is_empty() {
        // A card with neither is still valid data; no rejection needed.
    }
    let _ = default_source;
    recompute_numeric(&mut card);
    Ok(card)
}

fn parse_set(v: &Value) -> Result<CardSet> {
    let code = value_str(v, &["code", "set_code", "setCode"])
        .ok_or_else(|| anyhow!("set is missing code"))?
        .to_ascii_lowercase();
    let name = value_str(v, &["name"]).ok_or_else(|| anyhow!("set {code} is missing name"))?;
    let card_count = value_f64(v, &["card_count", "cardCount", "totalSetSize"])
        .map(|n| n as i64)
        .unwrap_or(0);
    Ok(CardSet {
        id: value_str(v, &["id"]).unwrap_or_else(|| format!("set-{code}")),
        code,
        name,
        set_type: value_str(v, &["set_type", "setType", "type"]).unwrap_or_default(),
        block: value_str(v, &["block"]).unwrap_or_default(),
        card_count,
        released_at: value_str(v, &["released_at", "releaseDate", "release_date"])
            .unwrap_or_default(),
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Snapshot {
    pub schema: String,
    pub source: String,
    pub attribution: String,
    pub cards: Vec<Card>,
    pub sets: Vec<CardSet>,
}

/// Parse a committed/user snapshot JSON containing `cards` and `sets` arrays.
/// Accepts Scryfall snake_case and magicthegathering.io camelCase field names.
pub fn parse_snapshot(text: &str, source_hint: Option<&str>) -> Result<Snapshot> {
    let root: Value = serde_json::from_str(text).context("snapshot is not valid JSON")?;
    let obj = root
        .as_object()
        .ok_or_else(|| anyhow!("snapshot must be a JSON object with cards and sets arrays"))?;
    if let Some(schema) = obj.get("schema").and_then(|s| s.as_str()) {
        if schema != SNAPSHOT_SCHEMA {
            bail!("unsupported snapshot schema `{schema}`; expected {SNAPSHOT_SCHEMA}");
        }
    }
    let raw_sets = obj
        .get("sets")
        .and_then(|s| s.as_array())
        .ok_or_else(|| anyhow!("snapshot is missing a sets array"))?;
    let raw_cards = obj
        .get("cards")
        .and_then(|s| s.as_array())
        .ok_or_else(|| anyhow!("snapshot is missing a cards array"))?;
    if raw_sets.is_empty() {
        bail!("snapshot sets array is empty");
    }
    if raw_cards.is_empty() {
        bail!("snapshot cards array is empty");
    }
    let mut sets = Vec::new();
    let mut set_codes = BTreeSet::new();
    for raw in raw_sets {
        let set = parse_set(raw)?;
        if !set_codes.insert(set.code.clone()) {
            bail!("duplicate set code `{}` in snapshot", set.code);
        }
        sets.push(set);
    }
    let sets_by_code: BTreeMap<String, CardSet> = sets
        .iter()
        .map(|s| (s.code.clone(), s.clone()))
        .collect();
    let source_hint = source_hint.or_else(|| {
        obj.get("source").and_then(|s| s.as_str())
    });
    let default_source = source_hint.unwrap_or("scryfall");
    let mut cards = Vec::new();
    let mut card_ids = BTreeSet::new();
    for raw in raw_cards {
        let card = parse_card(raw, &sets_by_code, default_source)?;
        if !sets_by_code.contains_key(&card.set) {
            bail!("card `{}` references unknown set code `{}`", card.id, card.set);
        }
        if !card_ids.insert(card.id.clone()) {
            bail!("duplicate card id `{}` in snapshot", card.id);
        }
        cards.push(card);
    }
    Ok(Snapshot {
        schema: SNAPSHOT_SCHEMA.to_string(),
        source: source_hint.unwrap_or("scryfall").to_ascii_lowercase(),
        attribution: obj
            .get("attribution")
            .and_then(|s| s.as_str())
            .unwrap_or("user-supplied local snapshot")
            .to_string(),
        cards,
        sets,
    })
}

// ---------------------------------------------------------------------------
// Query helpers: where / where_exactly, sort, group
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum QueryVal {
    Str(String),
    Num(f64),
    List(Vec<String>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct QueryArg {
    pub key: String,
    pub val: QueryVal,
}

fn norm_key(key: &str) -> String {
    match key.trim().to_ascii_lowercase().as_str() {
        "set_code" => "set".to_string(),
        "type" => "type_line".to_string(),
        "text" => "oracle_text".to_string(),
        "converted_mana_cost" | "convertedmanacost" => "cmc".to_string(),
        "powernum" => "power_num".to_string(),
        "toughnessnum" => "toughness_num".to_string(),
        "loyaltynum" => "loyalty_num".to_string(),
        "coloridentity" => "color_identity".to_string(),
        "manacost" => "mana_cost".to_string(),
        other => other.to_string(),
    }
}

fn is_numeric_key(key: &str) -> bool {
    matches!(key, "cmc" | "power_num" | "toughness_num" | "loyalty_num")
}

fn is_list_key(key: &str) -> bool {
    matches!(key, "colors" | "color_identity")
}

fn parse_list_value(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if trimmed.starts_with('[') {
        if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(trimmed) {
            return items
                .iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect();
        }
    }
    let inner = trimmed
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(trimmed)
        .trim();
    if inner.is_empty() {
        return Vec::new();
    }
    if inner.contains(',') {
        return inner
            .split(',')
            .map(|p| p.trim().trim_matches(|c| c == '"' || c == '\''))
            .filter(|p| !p.is_empty())
            .map(|p| p.to_string())
            .collect();
    }
    if inner.chars().count() > 1
        && inner.chars().all(|c| matches!(c, 'W' | 'U' | 'B' | 'R' | 'G'))
    {
        return inner.chars().map(|c| c.to_string()).collect();
    }
    vec![inner.to_string()]
}

/// Parse a CLI `key=value` query argument into a typed query value.
pub fn parse_query_arg(raw: &str) -> Result<QueryArg> {
    let (key_raw, val_raw) = raw
        .split_once('=')
        .ok_or_else(|| anyhow!("query argument `{raw}` must be key=value"))?;
    let key = norm_key(key_raw);
    if key.is_empty() {
        bail!("query argument `{raw}` has an empty key");
    }
    if is_numeric_key(&key) {
        let num = val_raw
            .trim()
            .parse::<f64>()
            .map_err(|_| anyhow!("query argument `{raw}` expects a number for `{key}`"))?;
        return Ok(QueryArg {
            key,
            val: QueryVal::Num(num),
        });
    }
    if is_list_key(&key) {
        return Ok(QueryArg {
            key,
            val: QueryVal::List(parse_list_value(val_raw)),
        });
    }
    Ok(QueryArg {
        key,
        val: QueryVal::Str(val_raw.trim().to_string()),
    })
}

/// Build a query arg from a JSON value (API body or query-string value).
pub fn query_arg_from_value(key: &str, value: &Value) -> Result<QueryArg> {
    let key = norm_key(key);
    if key.is_empty() {
        bail!("query key is empty");
    }
    if is_numeric_key(&key) {
        let num = match value {
            Value::Number(n) => n
                .as_f64()
                .ok_or_else(|| anyhow!("query `{key}` is not a finite number"))?,
            Value::String(s) => s
                .trim()
                .parse::<f64>()
                .map_err(|_| anyhow!("query `{key}` expects a number, got `{s}`"))?,
            _ => bail!("query `{key}` expects a number"),
        };
        return Ok(QueryArg {
            key,
            val: QueryVal::Num(num),
        });
    }
    if is_list_key(&key) {
        let list = match value {
            Value::Array(items) => items
                .iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect(),
            Value::String(s) => parse_list_value(s),
            _ => bail!("query `{key}` expects a string or string array"),
        };
        return Ok(QueryArg {
            key,
            val: QueryVal::List(list),
        });
    }
    let val = match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => bail!("query `{key}` expects a scalar value"),
    };
    Ok(QueryArg {
        key,
        val: QueryVal::Str(val),
    })
}

#[derive(Clone, Debug)]
enum Attr {
    Str(String),
    Num(f64),
    List(Vec<String>),
}

fn face_attr(face: &CardFace, key: &str) -> Option<Attr> {
    match key {
        "name" => Some(Attr::Str(face.name.clone())),
        "mana_cost" => face.mana_cost.clone().map(Attr::Str),
        "type_line" => Some(Attr::Str(face.type_line.clone())),
        "oracle_text" => Some(Attr::Str(face.oracle_text.clone())),
        "colors" => face.colors.clone().map(Attr::List),
        "color_identity" => face.color_identity.clone().map(Attr::List),
        "power" => face.power.clone().map(Attr::Str),
        "toughness" => face.toughness.clone().map(Attr::Str),
        "loyalty" => face.loyalty.clone().map(Attr::Str),
        "power_num" => face.power_num.map(Attr::Num),
        "toughness_num" => face.toughness_num.map(Attr::Num),
        "loyalty_num" => face.loyalty_num.map(Attr::Num),
        _ => None,
    }
}

fn card_attr(card: &Card, key: &str) -> Option<Attr> {
    match key {
        "id" => Some(Attr::Str(card.id.clone())),
        "name" => Some(Attr::Str(card.name.clone())),
        "set" => Some(Attr::Str(card.set.clone())),
        "set_name" => Some(Attr::Str(card.set_name.clone())),
        "collector_number" => Some(Attr::Str(card.collector_number.clone())),
        "rarity" => Some(Attr::Str(card.rarity.clone())),
        "mana_cost" => card.mana_cost.clone().map(Attr::Str),
        "cmc" => card.cmc.map(Attr::Num),
        "type_line" => Some(Attr::Str(card.type_line.clone())),
        "oracle_text" => Some(Attr::Str(card.oracle_text.clone())),
        "colors" => card.colors.clone().map(Attr::List),
        "color_identity" => card.color_identity.clone().map(Attr::List),
        "power" => card.power.clone().map(Attr::Str),
        "toughness" => card.toughness.clone().map(Attr::Str),
        "loyalty" => card.loyalty.clone().map(Attr::Str),
        "power_num" => card.power_num.map(Attr::Num),
        "toughness_num" => card.toughness_num.map(Attr::Num),
        "loyalty_num" => card.loyalty_num.map(Attr::Num),
        "layout" => Some(Attr::Str(card.layout.clone())),
        _ => None,
    }
}

fn comp(attr: &Attr, val: &QueryVal, exact: bool) -> bool {
    match (attr, val) {
        (Attr::Str(a), QueryVal::Str(v)) => {
            if exact {
                a.eq_ignore_ascii_case(v)
            } else {
                a.to_lowercase().contains(&v.to_lowercase())
            }
        }
        (Attr::Str(a), QueryVal::Num(n)) => a == &n.to_string(),
        (Attr::Str(a), QueryVal::List(list)) => {
            if exact {
                list.len() == 1 && a.eq_ignore_ascii_case(&list[0])
            } else {
                list.iter().any(|v| a.to_lowercase().contains(&v.to_lowercase()))
            }
        }
        (Attr::Num(a), QueryVal::Num(v)) => {
            if exact {
                (a - v).abs() < 1e-9
            } else {
                *v >= *a
            }
        }
        (Attr::Num(a), QueryVal::Str(s)) => {
            let Ok(v) = s.trim().parse::<f64>() else {
                return false;
            };
            if exact {
                (a - v).abs() < 1e-9
            } else {
                v >= *a
            }
        }
        (Attr::List(a), QueryVal::List(v)) => {
            if exact {
                let sa: BTreeSet<&String> = a.iter().collect();
                let sv: BTreeSet<&String> = v.iter().collect();
                sa == sv
            } else {
                v.iter().any(|item| a.iter().any(|x| x == item))
            }
        }
        (Attr::List(a), QueryVal::Str(s)) => {
            let v = parse_list_value(s);
            if exact {
                let sa: BTreeSet<&String> = a.iter().collect();
                let sv: BTreeSet<&String> = v.iter().collect();
                sa == sv
            } else {
                v.iter().any(|item| a.iter().any(|x| x == item))
            }
        }
        (Attr::List(a), QueryVal::Num(n)) => {
            let s = n.to_string();
            a.iter().any(|x| x == &s)
        }
        (Attr::Num(_), QueryVal::List(_)) => false,
    }
}

fn arg_matches_card(card: &Card, arg: &QueryArg, exact: bool, all_faces: bool) -> bool {
    if let Some(attr) = card_attr(card, &arg.key) {
        if comp(&attr, &arg.val, exact) {
            return true;
        }
    }
    if let Some(faces) = &card.card_faces {
        if !faces.is_empty() {
            if all_faces {
                for face in faces {
                    if let Some(attr) = face_attr(face, &arg.key) {
                        if comp(&attr, &arg.val, exact) {
                            return true;
                        }
                    }
                }
            } else if let Some(attr) = face_attr(&faces[0], &arg.key) {
                if comp(&attr, &arg.val, exact) {
                    return true;
                }
            }
        }
    }
    false
}

/// Loose `where`: ANY query argument may match partly/completely; below or
/// equal for numeric attributes; exact element intersection for list values.
/// Exact `where_exactly`: ALL arguments match completely (case-insensitive
/// strings, numeric equality, same list set). `invert` negates the result.
pub fn filter_cards(
    cards: &[Card],
    args: &[QueryArg],
    exact: bool,
    invert: bool,
    all_faces: bool,
    limit: Option<usize>,
) -> Vec<Card> {
    let mut out: Vec<Card> = cards
        .iter()
        .filter(|card| {
            let base = if exact {
                args.iter()
                    .all(|arg| arg_matches_card(card, arg, true, all_faces))
            } else {
                args.iter()
                    .any(|arg| arg_matches_card(card, arg, false, all_faces))
            };
            if invert {
                !base
            } else {
                base
            }
        })
        .cloned()
        .collect();
    if let Some(limit) = limit {
        out.truncate(limit);
    }
    out
}

fn sort_string(card: &Card, key: &str) -> Option<String> {
    match key {
        "name" => Some(card.name.clone()),
        "set" => Some(card.set.clone()),
        "rarity" => Some(card.rarity.clone()),
        "collector_number" => Some(card.collector_number.clone()),
        "id" => Some(card.id.clone()),
        "type_line" => Some(card.type_line.clone()),
        _ => None,
    }
}

fn sort_number(card: &Card, key: &str) -> Option<Option<f64>> {
    match key {
        "cmc" => Some(card.cmc),
        "power_num" => Some(card.power_num),
        "toughness_num" => Some(card.toughness_num),
        "loyalty_num" => Some(card.loyalty_num),
        _ => None,
    }
}

pub fn validate_sort(key: &str) -> Result<()> {
    let key = norm_key(key);
    let ok = sort_string_dummy(&key) || matches!(
        key.as_str(),
        "cmc" | "power_num" | "toughness_num" | "loyalty_num"
    );
    if ok {
        Ok(())
    } else {
        bail!("unknown sort key `{key}`; expected name|set|rarity|collector_number|id|type_line|cmc|power_num|toughness_num|loyalty_num")
    }
}

fn sort_string_dummy(key: &str) -> bool {
    matches!(
        key,
        "name" | "set" | "rarity" | "collector_number" | "id" | "type_line"
    )
}

pub fn sort_cards(cards: &[Card], key: &str) -> Result<Vec<Card>> {
    validate_sort(key)?;
    let key = norm_key(key);
    let mut out = cards.to_vec();
    if out.is_empty() {
        return Ok(out);
    }
    if sort_string_dummy(&key) {
        out.sort_by(|a, b| {
            let av = sort_string(a, &key).unwrap_or_default().to_lowercase();
            let bv = sort_string(b, &key).unwrap_or_default().to_lowercase();
            av.cmp(&bv)
        });
    } else {
        out.sort_by(|a, b| {
            let av = sort_number(a, &key).unwrap_or(None);
            let bv = sort_number(b, &key).unwrap_or(None);
            match (av, bv) {
                (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            }
        });
    }
    Ok(out)
}

pub fn validate_group(key: &str) -> Result<()> {
    let ok = matches!(
        key,
        "type" | "color" | "color_identity" | "cmc" | "simple_type" | "id" | "rarity"
    );
    if ok {
        Ok(())
    } else {
        bail!("unknown group key `{key}`; expected type|color|color_identity|cmc|simple_type|id|rarity")
    }
}

pub fn is_creature(card: &Card) -> bool {
    card.type_line.to_lowercase().contains("creature")
}

pub fn is_land(card: &Card) -> bool {
    card.type_line.to_lowercase().contains("land")
}

#[allow(dead_code)]
pub fn is_basic_land(card: &Card) -> bool {
    let tl = card.type_line.to_lowercase();
    tl.contains("basic") && tl.contains("land")
}

fn sorted_colors(colors: &Option<Vec<String>>) -> String {
    match colors {
        Some(items) => {
            let mut unique: BTreeSet<String> = BTreeSet::new();
            for item in items {
                unique.insert(item.to_ascii_uppercase());
            }
            unique.into_iter().collect()
        }
        None => String::new(),
    }
}

pub fn card_colors_key(card: &Card) -> String {
    if let Some(colors) = &card.colors {
        if !colors.is_empty() {
            return sorted_colors(&Some(colors.clone()));
        }
    }
    if matches!(card.layout.as_str(), "transform" | "flip") {
        if let Some(faces) = &card.card_faces {
            if let Some(face) = faces.first() {
                if let Some(colors) = &face.colors {
                    if !colors.is_empty() {
                        return sorted_colors(&Some(colors.clone()));
                    }
                }
            }
        }
    }
    String::new()
}

pub fn card_color_identity_key(card: &Card) -> String {
    sorted_colors(&card.color_identity)
}

fn type_group(card: &Card) -> &'static str {
    let tl = card.type_line.to_lowercase();
    if tl.contains("creature") {
        "creatures"
    } else if tl.contains("land") {
        "lands"
    } else if tl.contains("enchantment") {
        "enchantments"
    } else if tl.contains("artifact") {
        "artifacts"
    } else if tl.contains("instant") {
        "instants"
    } else if tl.contains("sorcery") {
        "sorceries"
    } else if tl.contains("planeswalker") {
        "planeswalkers"
    } else {
        "other"
    }
}

/// Group cards in a stable order. The vector preserves the documented group
/// order; JSON/API callers may wrap it into an object.
pub fn group_cards(cards: &[Card], group_by: &str) -> Result<Vec<(String, Vec<Card>)>> {
    validate_group(group_by)?;
    match group_by {
        "id" => {
            let mut groups: BTreeMap<String, Vec<Card>> = BTreeMap::new();
            for card in cards {
                groups.entry(card.id.clone()).or_default().push(card.clone());
            }
            Ok(groups.into_iter().collect())
        }
        "rarity" => {
            let mut groups: BTreeMap<String, Vec<Card>> = BTreeMap::new();
            for card in cards {
                groups.entry(card.rarity.clone()).or_default().push(card.clone());
            }
            Ok(groups.into_iter().collect())
        }
        "color" => {
            let mut groups: BTreeMap<String, Vec<Card>> = BTreeMap::new();
            for card in cards {
                groups.entry(card_colors_key(card)).or_default().push(card.clone());
            }
            Ok(groups.into_iter().collect())
        }
        "color_identity" => {
            let mut groups: BTreeMap<String, Vec<Card>> = BTreeMap::new();
            for card in cards {
                groups
                    .entry(card_color_identity_key(card))
                    .or_default()
                    .push(card.clone());
            }
            Ok(groups.into_iter().collect())
        }
        "simple_type" => {
            let mut creatures = Vec::new();
            let mut lands = Vec::new();
            let mut noncreatures = Vec::new();
            for card in cards {
                if is_creature(card) {
                    creatures.push(card.clone());
                } else if is_land(card) {
                    lands.push(card.clone());
                } else {
                    noncreatures.push(card.clone());
                }
            }
            Ok(vec![
                ("creatures".to_string(), creatures),
                ("lands".to_string(), lands),
                ("noncreatures".to_string(), noncreatures),
            ])
        }
        "type" => {
            let mut buckets: BTreeMap<&'static str, Vec<Card>> = BTreeMap::new();
            for card in cards {
                buckets.entry(type_group(card)).or_default().push(card.clone());
            }
            let order = [
                "creatures",
                "lands",
                "enchantments",
                "artifacts",
                "instants",
                "sorceries",
                "planeswalkers",
                "other",
            ];
            let mut out = Vec::new();
            for name in order {
                if let Some(values) = buckets.remove(name) {
                    if !values.is_empty() {
                        out.push((name.to_string(), values));
                    }
                }
            }
            Ok(out)
        }
        "cmc" => {
            let mut sorted = cards.to_vec();
            sorted.sort_by(|a, b| match (a.cmc, b.cmc) {
                (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            });
            let mut out: Vec<(String, Vec<Card>)> = Vec::new();
            for card in sorted {
                let key = match card.cmc {
                    Some(v) => format!("{:.1}", v),
                    None => "None".to_string(),
                };
                if let Some((last_key, values)) = out.last_mut() {
                    if *last_key == key {
                        values.push(card);
                        continue;
                    }
                }
                out.push((key, vec![card]));
            }
            Ok(out)
        }
        _ => unreachable!(),
    }
}

pub fn groups_to_json(groups: &[(String, Vec<Card>)]) -> Value {
    let mut map = serde_json::Map::new();
    for (key, cards) in groups {
        map.insert(key.clone(), json!(cards));
    }
    Value::Object(map)
}

// ---------------------------------------------------------------------------
// Deck string parse/render
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ParsedDeck {
    pub cards: Vec<Card>,
    pub sideboard: Vec<Card>,
    pub warnings: Vec<String>,
    pub lines_parsed: usize,
    pub lines_skipped: usize,
}

#[derive(Clone, Debug)]
pub struct DeckParseOptions {
    pub only_playable: bool,
    pub seed: Option<u64>,
}

impl Default for DeckParseOptions {
    fn default() -> Self {
        Self {
            only_playable: true,
            seed: None,
        }
    }
}

fn deck_candidate_cards<'a>(cards: &'a [Card], only_playable: bool) -> Vec<&'a Card> {
    cards
        .iter()
        .filter(|card| {
            if !only_playable {
                true
            } else {
                !NON_PLAYABLE_LAYOUTS
                    .iter()
                    .any(|layout| card.layout.eq_ignore_ascii_case(layout))
            }
        })
        .collect()
}

/// Parse Apprentice/MWS-like deck text: comments `//`, quantities, set codes in
/// `(set)`/`[set]` with optional collector number, `SB:` sideboard prefix.
/// Unknown lines are ignored with warnings. Unmatched cards are never invented.
pub fn parse_deck(text: &str, cards: &[Card], opts: &DeckParseOptions) -> ParsedDeck {
    let candidate_cards = deck_candidate_cards(cards, opts.only_playable);
    let set_codes: BTreeSet<String> = cards.iter().map(|c| c.set.clone()).collect();
    let mut rng = Rng::new(opts.seed.unwrap_or(0));
    let mut parsed = ParsedDeck {
        cards: Vec::new(),
        sideboard: Vec::new(),
        warnings: Vec::new(),
        lines_parsed: 0,
        lines_skipped: 0,
    };
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        let mut sb = false;
        let mut work = line;
        if let Some(rest) = work.strip_prefix("SB:") {
            sb = true;
            work = rest.trim();
        }
        let mut parts = work.splitn(2, char::is_whitespace);
        let first = parts.next().unwrap_or("");
        let rest = parts.next().unwrap_or("").trim();
        let (qty, name_and_set) = if !first.is_empty() && first.chars().all(|c| c.is_ascii_digit()) {
            match first.parse::<usize>() {
                Ok(q) if q > 0 => (q, rest),
                _ => {
                    parsed.lines_skipped += 1;
                    parsed
                        .warnings
                        .push(format!("invalid quantity in line --{line}--"));
                    continue;
                }
            }
        } else {
            (1usize, work)
        };
        if name_and_set.is_empty() {
            parsed.lines_skipped += 1;
            parsed
                .warnings
                .push(format!("missing card name in line --{line}--"));
            continue;
        }
        let bracket = if name_and_set.contains('(') && name_and_set.contains(')') {
            name_and_set
                .find('(')
                .zip(name_and_set.find(')'))
                .map(|(open, close)| (open, close, '('))
        } else if name_and_set.contains('[') && name_and_set.contains(']') {
            name_and_set
                .find('[')
                .zip(name_and_set.find(']'))
                .map(|(open, close)| (open, close, '['))
        } else {
            None
        };
        let (name_part, set_code, collector_number) = if let Some((open, close, sym)) = bracket {
            if close < open {
                (name_and_set.trim().to_string(), None, None)
            } else {
                let inner = name_and_set[open + 1..close].trim();
                let mut tokens = inner.split_whitespace();
                let set_code = tokens.next().map(|s| s.to_ascii_lowercase());
                let collector_number = tokens.next().map(|s| s.to_string());
                let mut name = String::new();
                name.push_str(name_and_set[..open].trim());
                let tail = name_and_set[close + 1..].trim();
                if !tail.is_empty() {
                    if !name.is_empty() {
                        name.push(' ');
                    }
                    name.push_str(tail);
                }
                let _ = sym;
                (name.trim().to_string(), set_code, collector_number)
            }
        } else {
            (name_and_set.trim().to_string(), None, None)
        };
        if name_part.is_empty() {
            parsed.lines_skipped += 1;
            parsed
                .warnings
                .push(format!("missing card name in line --{line}--"));
            continue;
        }
        let mut set_code = set_code;
        if let Some(sc) = &set_code {
            if !set_codes.contains(sc) {
                parsed.warnings.push(format!(
                    "Could not find any matching API set code for the line --{line}--"
                ));
                set_code = None;
            }
        }
        let mut matches: Vec<&Card> = candidate_cards
            .iter()
            .copied()
            .filter(|card| {
                if !card.name.eq_ignore_ascii_case(&name_part) {
                    return false;
                }
                if let Some(sc) = &set_code {
                    if !card.set.eq_ignore_ascii_case(sc) {
                        return false;
                    }
                    if let Some(cn) = &collector_number {
                        if !card.collector_number.eq_ignore_ascii_case(cn) {
                            return false;
                        }
                    }
                }
                true
            })
            .collect();
        if matches.is_empty() {
            parsed.lines_skipped += 1;
            parsed.warnings.push(format!(
                "Could not find any cards matching the line --{line}-- (no card invented)"
            ));
            continue;
        }
        matches.sort_by(|a, b| a.id.cmp(&b.id));
        let chosen = matches[rng.below(matches.len())].clone();
        for _ in 0..qty {
            if sb {
                parsed.sideboard.push(chosen.clone());
            } else {
                parsed.cards.push(chosen.clone());
            }
        }
        parsed.lines_parsed += 1;
    }
    parsed
}

pub fn validate_deck_group(group_by: &str) -> Result<()> {
    if matches!(group_by, "type" | "color" | "cmc" | "none") {
        Ok(())
    } else {
        bail!("unknown deck group_by `{group_by}`; expected type|color|cmc|none")
    }
}

fn id_groups(cards: &[Card]) -> Vec<(String, Vec<Card>)> {
    let mut map: BTreeMap<String, Vec<Card>> = BTreeMap::new();
    for card in cards {
        map.entry(card.id.clone()).or_default().push(card.clone());
    }
    map.into_iter().collect()
}

fn card_line(groups: &[(String, Vec<Card>)], add_set_codes: bool, sideboard_prefix: bool) -> String {
    let mut out = String::new();
    for (_, cards) in groups {
        if cards.is_empty() {
            continue;
        }
        let card = &cards[0];
        if sideboard_prefix {
            if add_set_codes {
                out.push_str(&format!("SB: {} {} [{}]\n", cards.len(), card.name, card.set));
            } else {
                out.push_str(&format!("SB: {} {}\n", cards.len(), card.name));
            }
        } else if add_set_codes {
            out.push_str(&format!("{} {} [{}]\n", cards.len(), card.name, card.set));
        } else {
            out.push_str(&format!("{} {}\n", cards.len(), card.name));
        }
    }
    out
}

/// Render the upstream-style readable deck string.
pub fn deck_str(
    cards: &[Card],
    sideboard: &[Card],
    group_by: &str,
    add_set_codes: bool,
) -> Result<String> {
    validate_deck_group(group_by)?;
    let mut deck = String::new();
    match group_by {
        "type" => {
            for (group_name, groups) in group_cards(cards, "type")? {
                if groups.is_empty() {
                    continue;
                }
                let label = match group_name.as_str() {
                    "creatures" => "Creatures",
                    "lands" => "Lands",
                    "enchantments" => "Enchantments",
                    "artifacts" => "Artifacts",
                    "instants" => "Instants",
                    "sorceries" => "Sorceries",
                    "planeswalkers" => "Planeswalkers",
                    other => other,
                };
                deck.push_str(&format!("// {} ({})\n", label, groups.len()));
                deck.push_str(&card_line(&id_groups(&groups), add_set_codes, false));
                deck.push('\n');
            }
        }
        "cmc" => {
            for (group_name, groups) in group_cards(cards, "cmc")? {
                if groups.is_empty() {
                    continue;
                }
                let label = if group_name == "None" {
                    "None".to_string()
                } else {
                    group_name
                        .parse::<f64>()
                        .map(|v| (v as i64).to_string())
                        .unwrap_or_else(|_| group_name.clone())
                };
                deck.push_str(&format!("// {} ({})\n", label, groups.len()));
                deck.push_str(&card_line(&id_groups(&groups), add_set_codes, false));
                deck.push('\n');
            }
        }
        "none" => {
            deck.push_str(&card_line(&id_groups(cards), add_set_codes, false));
            deck.push('\n');
        }
        "color" => {
            let mut multicolor = Vec::new();
            let mut colorless = Vec::new();
            let mut red = Vec::new();
            let mut blue = Vec::new();
            let mut black = Vec::new();
            let mut white = Vec::new();
            let mut green = Vec::new();
            for card in cards {
                let key = card_colors_key(card);
                if key.chars().count() > 1 {
                    multicolor.push(card.clone());
                } else {
                    match key.as_str() {
                        "" => colorless.push(card.clone()),
                        "R" => red.push(card.clone()),
                        "U" => blue.push(card.clone()),
                        "B" => black.push(card.clone()),
                        "W" => white.push(card.clone()),
                        "G" => green.push(card.clone()),
                        _ => colorless.push(card.clone()),
                    }
                }
            }
            let ordered = [
                ("Multicolor", multicolor),
                ("Colorless", colorless),
                ("Red", red),
                ("Blue", blue),
                ("Black", black),
                ("White", white),
                ("Green", green),
            ];
            for (label, group) in ordered {
                if group.is_empty() {
                    continue;
                }
                deck.push_str(&format!("// {} ({})\n", label, group.len()));
                deck.push_str(&card_line(&id_groups(&group), add_set_codes, false));
                deck.push('\n');
            }
        }
        _ => unreachable!(),
    }
    if !sideboard.is_empty() {
        if group_by != "none" {
            deck.push_str(&format!("// Sideboard ({})\n", sideboard.len()));
        }
        deck.push_str(&card_line(&id_groups(sideboard), add_set_codes, true));
        deck.push('\n');
    }
    Ok(deck)
}

// ---------------------------------------------------------------------------
// Deterministic randomness: random sample/card/pack
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Rng {
    state: u64,
}

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self {
            state: seed.wrapping_add(0x9E37_79B9_7F4A_7C15),
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next_u64() % n as u64) as usize
        }
    }

    pub fn seed_from_time() -> u64 {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        now ^ (std::process::id() as u64) << 32
    }
}

pub fn random_sample(
    cards: &[Card],
    num: usize,
    duplicates: bool,
    rng: &mut Rng,
) -> Result<Vec<Card>> {
    if num == 0 {
        return Ok(Vec::new());
    }
    if cards.is_empty() {
        bail!("random sample: source card list is empty");
    }
    if duplicates || num > cards.len() {
        return Ok((0..num).map(|_| cards[rng.below(cards.len())].clone()).collect());
    }
    let mut pool: Vec<usize> = (0..cards.len()).collect();
    let mut out = Vec::with_capacity(num);
    for i in 0..num {
        let j = i + rng.below(pool.len() - i);
        pool.swap(i, j);
        out.push(cards[pool[i]].clone());
    }
    Ok(out)
}

pub fn random_card(cards: &[Card], rng: &mut Rng) -> Result<Card> {
    if cards.is_empty() {
        bail!("random card: source card list is empty");
    }
    Ok(cards[rng.below(cards.len())].clone())
}

#[derive(Clone, Debug)]
pub struct PackResult {
    pub cards: Vec<Card>,
    pub commons: Vec<Card>,
    pub uncommons: Vec<Card>,
    pub rares: Vec<Card>,
}

fn rarity_is(card: &Card, rarity: &str) -> bool {
    card.rarity.eq_ignore_ascii_case(rarity)
}

fn pick_one(pool: &[Card], kind: &str, rng: &mut Rng) -> Result<Card> {
    if pool.is_empty() {
        bail!("random pack: no {kind} cards available in source list");
    }
    Ok(pool[rng.below(pool.len())].clone())
}

/// Booster-like pack: configurable commons/uncommons/rares (default 11/3/1);
/// each rare slot is mythic with probability 1/8 when the list has mythics.
pub fn random_pack(
    cards: &[Card],
    num_commons: usize,
    num_uncommons: usize,
    num_rares: usize,
    rng: &mut Rng,
) -> Result<PackResult> {
    let common_pool: Vec<Card> = cards.iter().filter(|c| rarity_is(c, "common")).cloned().collect();
    let uncommon_pool: Vec<Card> = cards
        .iter()
        .filter(|c| rarity_is(c, "uncommon"))
        .cloned()
        .collect();
    let rare_pool: Vec<Card> = cards.iter().filter(|c| rarity_is(c, "rare")).cloned().collect();
    let mythic_rare_pool: Vec<Card> = cards
        .iter()
        .filter(|c| rarity_is(c, "mythic rare"))
        .cloned()
        .collect();
    let mythic_pool: Vec<Card> = cards.iter().filter(|c| rarity_is(c, "mythic")).cloned().collect();

    let commons = random_sample(&common_pool, num_commons, false, rng)
        .map_err(|_| anyhow!("random pack: no common cards available in source list"))?;
    let uncommons = random_sample(&uncommon_pool, num_uncommons, false, rng)
        .map_err(|_| anyhow!("random pack: no uncommon cards available in source list"))?;
    let mut rares = Vec::new();
    if !mythic_rare_pool.is_empty() {
        for _ in 0..num_rares {
            if rng.below(8) == 0 {
                rares.push(pick_one(&mythic_rare_pool, "mythic rare", rng)?);
            } else {
                rares.push(pick_one(&rare_pool, "rare", rng)?);
            }
        }
    } else if !mythic_pool.is_empty() {
        let mythic_loose: Vec<Card> = cards
            .iter()
            .filter(|c| c.rarity.to_lowercase().contains("mythic"))
            .cloned()
            .collect();
        for _ in 0..num_rares {
            if rng.below(8) == 0 {
                rares.push(pick_one(&mythic_loose, "mythic", rng)?);
            } else {
                rares.push(pick_one(&rare_pool, "rare", rng)?);
            }
        }
    } else {
        for _ in 0..num_rares {
            rares.push(pick_one(&rare_pool, "rare", rng)?);
        }
    }
    let mut all = Vec::new();
    all.extend(commons.iter().cloned());
    all.extend(uncommons.iter().cloned());
    all.extend(rares.iter().cloned());
    Ok(PackResult {
        cards: all,
        commons,
        uncommons,
        rares,
    })
}

// ---------------------------------------------------------------------------
// Image resolution + minimal PNG codec + A4 proxy sheets
// ---------------------------------------------------------------------------

pub fn embedded_image(name: &str) -> Option<&'static [u8]> {
    match name {
        "png.png" => Some(include_bytes!("../fixtures/images/png.png")),
        "small.jpg" => Some(include_bytes!("../fixtures/images/small.jpg")),
        "normal.jpg" => Some(include_bytes!("../fixtures/images/normal.jpg")),
        "large.jpg" => Some(include_bytes!("../fixtures/images/large.jpg")),
        "border_crop.jpg" => Some(include_bytes!("../fixtures/images/border_crop.jpg")),
        "art_crop.jpg" => Some(include_bytes!("../fixtures/images/art_crop.jpg")),
        _ => None,
    }
}

pub fn image_extension(image_type: &str) -> &'static str {
    match image_type {
        "png" => "png",
        "border_crop" | "art_crop" | "small" | "normal" | "large" => "jpg",
        _ => "WEBP",
    }
}

pub fn validate_image_type(image_type: &str) -> Result<()> {
    if IMAGE_TYPES.contains(&image_type) {
        Ok(())
    } else {
        bail!(
            "unknown image type `{image_type}`; expected one of {}",
            IMAGE_TYPES.join("|")
        )
    }
}

/// Resolve the local image references for a card and image type. Card-level
/// image_uris take precedence; otherwise multifaced cards return each face.
/// Returns `(file base name, uri)` pairs.
pub fn card_image_refs(card: &Card, image_type: &str) -> Vec<(String, String)> {
    if let Some(uris) = &card.image_uris {
        if let Some(uri) = uris.get(image_type) {
            let base = card.name.replace(" // ", " ");
            return vec![(base, uri.clone())];
        }
    }
    if let Some(faces) = &card.card_faces {
        let mut out = Vec::new();
        for face in faces {
            if let Some(uris) = &face.image_uris {
                if let Some(uri) = uris.get(image_type) {
                    out.push((face.name.clone(), uri.clone()));
                }
            }
        }
        if !out.is_empty() {
            return out;
        }
    }
    Vec::new()
}

/// Read image bytes from `fixture:...`, `file:...`, or a local filesystem path.
/// Network URLs are refused by name (offline port, never scrapes).
pub fn resolve_image_uri(uri: &str, source_dir: Option<&Path>) -> Result<Vec<u8>> {
    if let Some(name) = uri.strip_prefix("fixture:") {
        if let Some(bytes) = embedded_image(name) {
            return Ok(bytes.to_vec());
        }
        bail!("image_unavailable: embedded fixture image `{name}` does not exist");
    }
    if uri.starts_with("http://") || uri.starts_with("https://") {
        bail!("network_disabled: refusing remote image URL `{uri}`; use local snapshot/fixture images");
    }
    let raw_path = uri.strip_prefix("file:").unwrap_or(uri);
    let path = Path::new(raw_path);
    let resolved = if path.is_absolute() {
        path.to_path_buf()
    } else if let Some(dir) = source_dir {
        dir.join(path)
    } else {
        path.to_path_buf()
    };
    fs::read(&resolved).with_context(|| format!("image_unavailable: read {}", resolved.display()))
}

pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for byte in data {
        crc ^= *byte as u32;
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for byte in data {
        a = (a + *byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn png_chunk(kind: &[u8; 4], data: &[u8], out: &mut Vec<u8>) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_input = Vec::with_capacity(4 + data.len());
    crc_input.extend_from_slice(kind);
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
}

/// Encode RGB8 pixels as a valid PNG using stored (uncompressed) zlib blocks.
/// Deterministic and dependency-free; large but spec-correct.
pub fn encode_png_rgb(width: u32, height: u32, rgb: &[u8]) -> Result<Vec<u8>> {
    if width == 0 || height == 0 {
        bail!("png: width and height must be positive");
    }
    let expected = width as usize * height as usize * 3;
    if rgb.len() != expected {
        bail!("png: expected {expected} RGB bytes, got {}", rgb.len());
    }
    let row_len = width as usize * 3 + 1;
    let mut raw = Vec::with_capacity(row_len * height as usize);
    for y in 0..height as usize {
        raw.push(0u8);
        let start = y * width as usize * 3;
        raw.extend_from_slice(&rgb[start..start + width as usize * 3]);
    }
    let mut zlib = Vec::with_capacity(raw.len() + raw.len() / 65535 * 5 + 6);
    zlib.push(0x78);
    zlib.push(0x01);
    let mut offset = 0usize;
    loop {
        let remaining = raw.len() - offset;
        let chunk_len = remaining.min(65535);
        let last = offset + chunk_len >= raw.len();
        zlib.push(if last { 1 } else { 0 });
        zlib.extend_from_slice(&(chunk_len as u16).to_le_bytes());
        zlib.extend_from_slice(&(!(chunk_len as u16)).to_le_bytes());
        zlib.extend_from_slice(&raw[offset..offset + chunk_len]);
        offset += chunk_len;
        if last {
            break;
        }
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());
    let mut out = Vec::with_capacity(zlib.len() + 64);
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.push(8);
    ihdr.push(2);
    ihdr.push(0);
    ihdr.push(0);
    ihdr.push(0);
    png_chunk(b"IHDR", &ihdr, &mut out);
    png_chunk(b"IDAT", &zlib, &mut out);
    png_chunk(b"IEND", &[], &mut out);
    Ok(out)
}

/// Decode the port's PNG subset: RGB8, filter 0, zlib stored deflate blocks.
/// Used for committed synthetic fixture images in proxy sheet composition.
pub fn decode_png_rgb(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>)> {
    if bytes.len() < 8 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
        bail!("png: bad signature");
    }
    let mut offset = 8usize;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut idat = Vec::new();
    while offset + 8 <= bytes.len() {
        let len = u32::from_be_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
        let kind = &bytes[offset + 4..offset + 8];
        if offset + 12 + len > bytes.len() {
            bail!("png: truncated chunk");
        }
        let data = &bytes[offset + 8..offset + 8 + len];
        match kind {
            b"IHDR" => {
                if len != 13 || data[8] != 8 || data[9] != 2 || data[10] != 0 || data[11] != 0 || data[12] != 0 {
                    bail!("png: only non-interlaced RGB8 is supported");
                }
                width = u32::from_be_bytes(data[0..4].try_into().unwrap());
                height = u32::from_be_bytes(data[4..8].try_into().unwrap());
            }
            b"IDAT" => idat.extend_from_slice(data),
            b"IEND" => break,
            _ => {}
        }
        offset += 12 + len;
    }
    if width == 0 || height == 0 {
        bail!("png: missing IHDR dimensions");
    }
    if idat.len() < 6 {
        bail!("png: missing or short IDAT");
    }
    if idat[0] & 0x0f != 8 {
        bail!("png: unsupported zlib header");
    }
    let mut pos = 2usize;
    let mut deflate = Vec::new();
    loop {
        if pos >= idat.len() {
            bail!("png: truncated deflate stream");
        }
        let header = idat[pos];
        pos += 1;
        let bfinal = header & 1;
        let btype = (header >> 1) & 3;
        if btype != 0 {
            bail!("png: only stored deflate blocks are supported for fixture decoding");
        }
        if pos + 4 > idat.len() {
            bail!("png: truncated stored block header");
        }
        let len = u16::from_le_bytes(idat[pos..pos + 2].try_into().unwrap()) as usize;
        let nlen = u16::from_le_bytes(idat[pos + 2..pos + 4].try_into().unwrap());
        if (len as u16) != !nlen {
            bail!("png: stored block length mismatch");
        }
        pos += 4;
        if pos + len > idat.len() {
            bail!("png: truncated stored block data");
        }
        deflate.extend_from_slice(&idat[pos..pos + len]);
        pos += len;
        if bfinal == 1 {
            break;
        }
    }
    let row_bytes = width as usize * 3;
    let expected = (row_bytes + 1) * height as usize;
    if deflate.len() != expected {
        bail!("png: decoded length {} != expected {expected}", deflate.len());
    }
    let mut rgb = Vec::with_capacity(row_bytes * height as usize);
    for y in 0..height as usize {
        let start = y * (row_bytes + 1);
        if deflate[start] != 0 {
            bail!("png: only filter type 0 is supported for fixture decoding");
        }
        rgb.extend_from_slice(&deflate[start + 1..start + 1 + row_bytes]);
    }
    Ok((width, height, rgb))
}

fn resize_nearest(
    sw: u32,
    sh: u32,
    src: &[u8],
    dw: u32,
    dh: u32,
) -> Vec<u8> {
    let mut out = vec![0u8; dw as usize * dh as usize * 3];
    for y in 0..dh as usize {
        let sy = ((y * sh as usize) / dh as usize).min(sh as usize - 1);
        for x in 0..dw as usize {
            let sx = ((x * sw as usize) / dw as usize).min(sw as usize - 1);
            let si = (sy * sw as usize + sx) * 3;
            let di = (y * dw as usize + x) * 3;
            out[di..di + 3].copy_from_slice(&src[si..si + 3]);
        }
    }
    out
}

#[derive(Clone, Debug)]
pub struct ProxyOptions {
    pub scaling_factor: f64,
    pub margins: (i64, i64),
    pub cut_space: bool,
    pub quality: u8,
    pub image_format: String,
    pub file_names: String,
    pub source_dir: Option<std::path::PathBuf>,
}

impl Default for ProxyOptions {
    fn default() -> Self {
        Self {
            scaling_factor: 1.0,
            margins: (130, 130),
            cut_space: true,
            quality: 75,
            image_format: "png".to_string(),
            file_names: "proxies".to_string(),
            source_dir: None,
        }
    }
}

pub const PROXY_PAGE_WIDTH: u32 = 2480;
pub const PROXY_PAGE_HEIGHT: u32 = 3508;
pub const PROXY_CARD_WIDTH: f64 = 745.0;
pub const PROXY_CARD_HEIGHT: f64 = 1040.0;
pub const PROXY_PER_PAGE: usize = 9;

fn proxy_png_for_card(
    card: &Card,
    source_dir: Option<&Path>,
) -> Result<Vec<(Vec<u8>, u32, u32)>> {
    // Prefer png (lossless synthetic fixture); fall back to normal if it is a PNG.
    let mut targets: Vec<(String, String)> = card_image_refs(card, "png");
    let preferred_type = if targets.is_empty() {
        targets = card_image_refs(card, "normal");
        "normal"
    } else {
        "png"
    };
    if targets.is_empty() {
        bail!("image_unavailable: no image for card `{}`", card.name);
    }
    let mut out = Vec::new();
    for (base, uri) in targets {
        let bytes = resolve_image_uri(&uri, source_dir)
            .with_context(|| format!("resolve image for `{base}` ({preferred_type})"))?;
        let (w, h, rgb) = decode_png_rgb(&bytes)
            .with_context(|| format!("proxy image for `{base}` must be a PNG fixture"))?;
        out.push((rgb, w, h));
    }
    Ok(out)
}

/// Compose A4 proxy sheets (2480x3508, 3x3 cards per page, 9 per page) from
/// main + sideboard cards. Only PNG output is supported in this dependency-free
/// port; `image_format` must be "png".
pub fn create_proxy_sheets(
    cards: &[Card],
    sideboard: &[Card],
    opts: &ProxyOptions,
) -> Result<Vec<(String, Vec<u8>)>> {
    if !(opts.scaling_factor.is_finite() && opts.scaling_factor > 0.0) {
        bail!("bad_request: scaling_factor must be a positive finite number");
    }
    if opts.margins.0 < 0 || opts.margins.1 < 0 {
        bail!("bad_request: margins must be non-negative");
    }
    if opts.quality == 0 || opts.quality > 95 {
        bail!("bad_request: quality must be between 1 and 95");
    }
    let format = opts.image_format.to_ascii_lowercase();
    if format != "png" {
        bail!(
            "unsupported_format: proxy sheets support image_format `png` only in this dependency-free port (requested `{format}`)"
        );
    }
    let file_names = opts.file_names.trim();
    if file_names.is_empty() || file_names.contains('/') || file_names.contains('\\') {
        bail!("bad_request: file_names must be a non-empty base name without path separators");
    }
    let all_cards: Vec<&Card> = cards.iter().chain(sideboard.iter()).collect();
    if all_cards.is_empty() {
        bail!("bad_query: cannot create proxy sheets from an empty card list");
    }
    let mut images: Vec<Vec<u8>> = Vec::new();
    let mut width = (PROXY_CARD_WIDTH * opts.scaling_factor).floor() as u32;
    let mut height = (PROXY_CARD_HEIGHT * opts.scaling_factor).floor() as u32;
    width = width.max(1);
    height = height.max(1);
    if width >= PROXY_PAGE_WIDTH || height >= PROXY_PAGE_HEIGHT {
        bail!("bad_request: scaled card image does not fit on an A4 proxy page");
    }
    for card in &all_cards {
        let targets = proxy_png_for_card(card, opts.source_dir.as_deref())?;
        for (rgb, sw, sh) in targets {
            images.push(resize_nearest(sw, sh, &rgb, width, height));
        }
    }
    let page_count = images.len().div_ceil(PROXY_PER_PAGE);
    let gap = if opts.cut_space { 1u32 } else { 0u32 };
    let margin_x = opts.margins.0 as usize;
    let margin_y = opts.margins.1 as usize;
    let mut out = Vec::new();
    for page_index in 0..page_count {
        let mut canvas = vec![255u8; PROXY_PAGE_WIDTH as usize * PROXY_PAGE_HEIGHT as usize * 3];
        for slot in 0..PROXY_PER_PAGE {
            let Some(image) = images.get(page_index * PROXY_PER_PAGE + slot) else {
                break;
            };
            let col = slot % 3;
            let row = slot / 3;
            let x = margin_x + col * (width as usize + gap as usize);
            let y = margin_y + row * (height as usize + gap as usize);
            for py in 0..height as usize {
                let cy = y + py;
                if cy >= PROXY_PAGE_HEIGHT as usize {
                    break;
                }
                for px in 0..width as usize {
                    let cx = x + px;
                    if cx >= PROXY_PAGE_WIDTH as usize {
                        break;
                    }
                    let si = (py * width as usize + px) * 3;
                    let di = (cy * PROXY_PAGE_WIDTH as usize + cx) * 3;
                    canvas[di..di + 3].copy_from_slice(&image[si..si + 3]);
                }
            }
        }
        let png = encode_png_rgb(PROXY_PAGE_WIDTH, PROXY_PAGE_HEIGHT, &canvas)?;
        out.push((
            format!("{}{}.png", file_names, page_index + 1),
            png,
        ));
    }
    Ok(out)
}

/// Write proxy pages into a directory, creating it if needed.
#[allow(dead_code)]
pub fn write_proxy_sheets(
    cards: &[Card],
    sideboard: &[Card],
    opts: &ProxyOptions,
    out_dir: &Path,
) -> Result<Vec<(String, usize)>> {
    let pages = create_proxy_sheets(cards, sideboard, opts)?;
    fs::create_dir_all(out_dir)
        .with_context(|| format!("create proxy output dir {}", out_dir.display()))?;
    let mut written = Vec::new();
    for (name, bytes) in pages {
        let path = out_dir.join(&name);
        let len = bytes.len();
        fs::write(&path, bytes).with_context(|| format!("write {}", path.display()))?;
        written.push((name, len));
    }
    Ok(written)
}

/// Materialize local image files for a card list at the chosen Scryfall image
/// type. Unique cards are processed in first-seen order. With `overwrite=false`
/// existing files get ` (1)`, ` (2)` suffixes. Never fetches the network.
pub fn materialize_images(
    cards: &[Card],
    image_type: &str,
    out_dir: &Path,
    overwrite: bool,
    source_dir: Option<&Path>,
) -> Result<Value> {
    validate_image_type(image_type)?;
    fs::create_dir_all(out_dir)
        .with_context(|| format!("create image output dir {}", out_dir.display()))?;
    let mut seen = BTreeSet::new();
    let mut files = Vec::new();
    let mut missing = Vec::new();
    let ext = image_extension(image_type);
    for card in cards {
        if !seen.insert(card.id.clone()) {
            continue;
        }
        let refs = card_image_refs(card, image_type);
        if refs.is_empty() {
            missing.push(card.name.clone());
            continue;
        }
        for (base, uri) in refs {
            let bytes = resolve_image_uri(&uri, source_dir)?;
            let mut filename = format!("{base}.{ext}");
            let mut path = out_dir.join(&filename);
            if !overwrite && path.exists() {
                let mut i = 1usize;
                loop {
                    filename = format!("{base} ({i}).{ext}");
                    path = out_dir.join(&filename);
                    if !path.exists() {
                        break;
                    }
                    i += 1;
                }
            }
            fs::write(&path, &bytes)
                .with_context(|| format!("write image {}", path.display()))?;
            let digest = port_core::sha256_hex(&bytes);
            files.push(json!({
                "card": card.name,
                "face": base,
                "file": filename,
                "path": path.display().to_string(),
                "bytes": bytes.len(),
                "sha256": digest
            }));
        }
    }
    Ok(json!({
        "object": "image_download",
        "image_type": image_type,
        "out": out_dir.display().to_string(),
        "overwrite": overwrite,
        "file_count": files.len(),
        "files": files,
        "missing": missing
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_roundtrip() {
        let w = 4u32;
        let h = 3u32;
        let rgb: Vec<u8> = (0..w * h * 3).map(|i| (i * 7 % 256) as u8).collect();
        let png = encode_png_rgb(w, h, &rgb).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let (dw, dh, decoded) = decode_png_rgb(&png).unwrap();
        assert_eq!((dw, dh), (w, h));
        assert_eq!(decoded, rgb);
        let fixture = embedded_image("png.png").unwrap();
        let (fw, fh, frgb) = decode_png_rgb(fixture).unwrap();
        assert_eq!((fw, fh), (32, 48));
        assert_eq!(frgb.len(), 32 * 48 * 3);
    }
}
