//! P20 mtgap core: clean-room Arena `Player.log` parsing, inventory/deck/match
//! resolution, card search and collection-aware deckbuilding.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const ATTRIBUTION: &str = "MTGA Pro Tracker (Razviar/mtgap, MIT) behavior reference; clean-room local port. Arena Player.log record shapes follow community-documented InventoryInfo/DeckSummaries/MatchGameRoomStateChangedEvent structure; all fixtures are synthetic.";
pub const RARITY_ORDER: [&str; 4] = ["common", "uncommon", "rare", "mythic"];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InventoryFlags {
    pub cards: bool,
    pub wildcards: bool,
    pub boosters: bool,
    pub vault: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ParsedLog {
    pub collection: BTreeMap<u32, u32>,
    pub wildcards: BTreeMap<String, u32>,
    pub boosters: BTreeMap<String, u32>,
    pub vault_progress: f64,
    pub decks: Vec<ParsedDeck>,
    pub matches: Vec<ParsedMatch>,
    pub inventory_flags: InventoryFlags,
    pub lines_scanned: usize,
    pub records: usize,
    pub inventory_records: usize,
    pub deck_records: usize,
    pub match_records: usize,
    pub duplicate_matches: usize,
    pub skipped_records: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ParsedDeck {
    pub id: String,
    pub name: String,
    pub main: BTreeMap<u32, u32>,
    pub sideboard: BTreeMap<u32, u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ParsedMatch {
    pub id: String,
    pub winning_team: u32,
    pub event_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CatalogCard {
    pub grp_id: u32,
    pub name: String,
    pub rarity: Option<String>,
    pub set_code: Option<String>,
    pub mana_value: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeckSpec {
    pub id: Option<String>,
    pub name: String,
    pub main: BTreeMap<u32, u32>,
    pub sideboard: BTreeMap<u32, u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeckEntry {
    pub name: Option<String>,
    pub grp_id: Option<u32>,
    pub qty: u32,
    pub sideboard: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct RawDeck {
    pub id: Option<String>,
    pub name: Option<String>,
    pub entries: Vec<DeckEntry>,
}

// ---------------------------------------------------------------------------
// Small value helpers
// ---------------------------------------------------------------------------

fn as_object(value: &Value) -> Option<&Map<String, Value>> {
    value.as_object()
}

fn field<'a>(map: &'a Map<String, Value>, names: &[&str]) -> Option<&'a Value> {
    for name in names {
        for (key, value) in map {
            if key.eq_ignore_ascii_case(name) {
                return Some(value);
            }
        }
    }
    None
}

fn as_u32(value: &Value) -> Option<u32> {
    value.as_u64().and_then(|n| u32::try_from(n).ok())
}

fn string_field(map: &Map<String, Value>, names: &[&str]) -> Option<String> {
    field(map, names)
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn canonical_rarity(raw: &str) -> Option<String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "common" => Some("common".to_string()),
        "uncommon" => Some("uncommon".to_string()),
        "rare" => Some("rare".to_string()),
        "mythic" => Some("mythic".to_string()),
        _ => None,
    }
}

pub fn canonical_wildcard_tier(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "common" => "Common".to_string(),
        "uncommon" => "Uncommon".to_string(),
        "rare" => "Rare".to_string(),
        "mythic" => "Mythic".to_string(),
        _ => raw.trim().to_string(),
    }
}

fn canonical_card_name(raw: &str) -> String {
    raw.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

fn slug(raw: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "deck".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn is_basic_land(name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    matches!(
        n.as_str(),
        "plains"
            | "island"
            | "swamp"
            | "mountain"
            | "forest"
            | "wastes"
            | "snow-covered plains"
            | "snow-covered island"
            | "snow-covered swamp"
            | "snow-covered mountain"
            | "snow-covered forest"
            | "snow-covered wastes"
    )
}

// ---------------------------------------------------------------------------
// grpId map and catalog parsing
// ---------------------------------------------------------------------------

pub fn parse_grp_map_object(obj: &Map<String, Value>) -> Result<BTreeMap<u32, String>, String> {
    let mut out = BTreeMap::new();
    for (key, value) in obj {
        let Ok(grp) = key.trim().parse::<u32>() else {
            continue;
        };
        let name = value
            .as_str()
            .ok_or_else(|| format!("bad_map: grpId {grp} must map to a string name"))?;
        let name = name.trim();
        if name.is_empty() {
            return Err(format!("bad_map: grpId {grp} maps to an empty name"));
        }
        out.insert(grp, name.to_string());
    }
    if out.is_empty() {
        return Err("bad_map: grp map holds no numeric grpId entries".to_string());
    }
    Ok(out)
}

pub fn parse_grp_map(text: &str) -> Result<BTreeMap<u32, String>, String> {
    let value: Value =
        serde_json::from_str(text).map_err(|e| format!("bad_map: grp map is not JSON: {e}"))?;
    let obj = value
        .as_object()
        .ok_or_else(|| "bad_map: grp map must be a JSON object".to_string())?;
    parse_grp_map_object(obj)
}

pub fn parse_catalog(text: &str) -> Result<Vec<CatalogCard>, String> {
    let value: Value =
        serde_json::from_str(text).map_err(|e| format!("bad_catalog: catalog is not JSON: {e}"))?;
    let cards = match &value {
        Value::Array(rows) => rows,
        Value::Object(map) => field(map, &["cards"])
            .and_then(|v| v.as_array())
            .ok_or_else(|| "bad_catalog: expected `cards` array".to_string())?,
        _ => return Err("bad_catalog: expected an object or array".to_string()),
    };
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for row in cards {
        let obj = row
            .as_object()
            .ok_or_else(|| "bad_catalog: each card must be an object".to_string())?;
        let grp_id = field(obj, &["grp_id", "grpId", "cardId"])
            .and_then(as_u32)
            .ok_or_else(|| "bad_catalog: card is missing numeric grp_id".to_string())?;
        if !seen.insert(grp_id) {
            return Err(format!("bad_catalog: duplicate grp_id {grp_id}"));
        }
        let name = string_field(obj, &["name"])
            .ok_or_else(|| format!("bad_catalog: grpId {grp_id} is missing a name"))?;
        let rarity = match field(obj, &["rarity"]) {
            None | Some(Value::Null) => None,
            Some(v) => {
                let raw = v.as_str().ok_or_else(|| {
                    format!("bad_catalog: grpId {grp_id} rarity must be a string")
                })?;
                let canonical = canonical_rarity(raw).ok_or_else(|| {
                    format!(
                        "bad_catalog: grpId {grp_id} rarity `{raw}` must be common|uncommon|rare|mythic"
                    )
                })?;
                Some(canonical)
            }
        };
        let set_code = match field(obj, &["set_code", "setCode", "set"]) {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_str()
                    .ok_or_else(|| format!("bad_catalog: grpId {grp_id} set_code must be a string"))?
                    .trim()
                    .to_ascii_uppercase(),
            ),
        };
        let mana_value = match field(obj, &["mana_value", "manaValue", "cmc"]) {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_f64()
                    .ok_or_else(|| format!("bad_catalog: grpId {grp_id} mana_value must be a number"))?,
            ),
        };
        out.push(CatalogCard {
            grp_id,
            name,
            rarity,
            set_code,
            mana_value,
        });
    }
    if out.is_empty() {
        return Err("bad_catalog: catalog holds no cards".to_string());
    }
    out.sort_by_key(|c| c.grp_id);
    Ok(out)
}

// ---------------------------------------------------------------------------
// Player.log parsing
// ---------------------------------------------------------------------------

fn parse_card_list(value: Option<&Value>) -> BTreeMap<u32, u32> {
    let mut out = BTreeMap::new();
    match value {
        Some(Value::Array(rows)) => {
            for row in rows {
                let mut pair = None;
                if let Some(a) = row.as_array() {
                    if a.len() == 2 {
                        pair = as_u32(&a[0]).zip(as_u32(&a[1]));
                    }
                } else if let Some(obj) = row.as_object() {
                    let grp = field(obj, &["cardId", "grpId", "CardId", "GrpId", "id", "card"])
                        .and_then(as_u32);
                    let qty = field(obj, &["qty", "quantity", "count", "Quantity", "Count"])
                        .and_then(as_u32);
                    pair = grp.zip(qty);
                }
                if let Some((grp, qty)) = pair {
                    if qty > 0 {
                        *out.entry(grp).or_insert(0) += qty;
                    }
                }
            }
        }
        Some(Value::Object(map)) => {
            for (key, value) in map {
                if let (Ok(grp), Some(qty)) = (key.trim().parse::<u32>(), as_u32(value)) {
                    if qty > 0 {
                        *out.entry(grp).or_insert(0) += qty;
                    }
                }
            }
        }
        _ => {}
    }
    out
}

fn looks_like_inventory(map: &Map<String, Value>) -> bool {
    let has_cards = field(map, &["Cards"])
        .map(|v| v.is_object())
        .unwrap_or(false);
    let has_other = field(
        map,
        &["WildCard", "WildCards", "Boosters", "VaultProgress", "Vault"],
    )
    .is_some();
    has_cards && has_other
}

fn apply_inventory(obj: &Map<String, Value>, state: &mut ParsedLog) {
    state.inventory_records += 1;
    state.records += 1;

    if let Some(cards) = field(obj, &["Cards"]).and_then(as_object) {
        state.collection.clear();
        for (key, value) in cards {
            if let (Ok(grp), Some(qty)) = (key.trim().parse::<u32>(), as_u32(value)) {
                if qty > 0 {
                    state.collection.insert(grp, qty);
                }
            }
        }
        state.inventory_flags.cards = true;
    }

    if let Some(wildcards) = field(obj, &["WildCard", "WildCards"]).and_then(as_object) {
        state.wildcards.clear();
        for (key, value) in wildcards {
            if let Some(qty) = as_u32(value) {
                state
                    .wildcards
                    .insert(canonical_wildcard_tier(key), qty);
            }
        }
        state.inventory_flags.wildcards = true;
    }

    if let Some(boosters) = field(obj, &["Boosters"]) {
        state.boosters.clear();
        match boosters {
            Value::Array(rows) => {
                for row in rows {
                    let entry = if let Some(obj) = row.as_object() {
                        let set = string_field(obj, &["SetCode", "setCode", "Set", "set", "Name", "name", "Code"])
                            .map(|s| s.to_ascii_uppercase());
                        let count = field(obj, &["Count", "count", "Qty", "qty", "Quantity", "quantity"])
                            .and_then(as_u32);
                        set.zip(count)
                    } else if let Some(a) = row.as_array() {
                        if a.len() == 2 {
                            a[0].as_str()
                                .map(|s| s.trim().to_ascii_uppercase())
                                .zip(as_u32(&a[1]))
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    if let Some((set, count)) = entry {
                        if !set.is_empty() && count > 0 {
                            *state.boosters.entry(set).or_insert(0) += count;
                        }
                    }
                }
            }
            Value::Object(map) => {
                for (set, value) in map {
                    if let Some(count) = as_u32(value) {
                        let set = set.trim().to_ascii_uppercase();
                        if !set.is_empty() && count > 0 {
                            state.boosters.insert(set, count);
                        }
                    }
                }
            }
            _ => {}
        }
        state.inventory_flags.boosters = true;
    }

    if let Some(vault) = field(obj, &["VaultProgress", "Vault", "vaultProgress"]) {
        let progress = if let Some(n) = vault.as_f64() {
            Some(n)
        } else if let Some(obj) = vault.as_object() {
            field(obj, &["Progress", "progress", "Percent", "percent", "Value", "value"])
                .and_then(|v| v.as_f64())
        } else {
            None
        };
        if let Some(progress) = progress {
            state.vault_progress = progress;
            state.inventory_flags.vault = true;
        }
    }
}

fn apply_deck_summaries(rows: &[Value], state: &mut ParsedLog) {
    for row in rows {
        let Some(obj) = row.as_object() else {
            continue;
        };
        let id = string_field(obj, &["DeckId", "deckId", "DeckID", "Id", "id"]).unwrap_or_default();
        let name = string_field(obj, &["Name", "name", "DeckName", "deckName"]).unwrap_or_default();
        if id.is_empty() && name.is_empty() {
            continue;
        }
        let id = if id.is_empty() {
            format!("deck-{}", slug(&name))
        } else {
            id
        };
        let main = parse_card_list(field(
            obj,
            &["CardsMain1", "cardsMain1", "MainDeck", "mainDeck", "Main", "main"],
        ));
        let sideboard = parse_card_list(field(
            obj,
            &["CardsSideboard", "cardsSideboard", "Sideboard", "sideboard", "Side"],
        ));
        let deck = ParsedDeck {
            id,
            name,
            main,
            sideboard,
        };
        if let Some(existing) = state.decks.iter_mut().find(|d| d.id == deck.id) {
            *existing = deck;
        } else {
            state.decks.push(deck);
        }
        state.deck_records += 1;
        state.records += 1;
    }
}

fn apply_match_room(room: &Map<String, Value>, state: &mut ParsedLog) {
    let state_type = field(room, &["stateType", "StateType"])
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let completed = state_type
        .to_ascii_lowercase()
        .contains("matchcompleted");
    if !completed {
        state.skipped_records += 1;
        return;
    }
    let id = string_field(room, &["matchId", "MatchId"])
        .or_else(|| {
            field(room, &["gameRoomConfig", "GameRoomConfig"])
                .and_then(as_object)
                .and_then(|cfg| string_field(cfg, &["matchId", "MatchId"]))
        })
        .unwrap_or_else(|| format!("match-{}", state.matches.len() + 1));
    if state.matches.iter().any(|m| m.id == id) {
        state.duplicate_matches += 1;
        state.skipped_records += 1;
        return;
    }
    let winning_team = field(room, &["finalMatchResult", "FinalMatchResult"])
        .and_then(as_object)
        .and_then(|res| field(res, &["winningTeamId", "WinningTeamId"]))
        .and_then(as_u32)
        .or_else(|| field(room, &["winningTeamId", "WinningTeamId"]).and_then(as_u32))
        .unwrap_or(0);
    let event_id = field(room, &["gameRoomConfig", "GameRoomConfig"])
        .and_then(as_object)
        .and_then(|cfg| {
            field(cfg, &["reservedPlayers"])
                .and_then(|v| v.as_array())
                .and_then(|a| a.first())
                .and_then(as_object)
                .and_then(|p| string_field(p, &["eventId", "EventId"]))
        });
    state.matches.push(ParsedMatch {
        id,
        winning_team,
        event_id,
    });
    state.match_records += 1;
    state.records += 1;
}

fn apply_match_event(value: &Value, state: &mut ParsedLog) {
    let Some(obj) = value.as_object() else {
        return;
    };
    if let Some(room) = field(obj, &["matchGameRoom", "MatchGameRoom"])
        .and_then(as_object)
        .or_else(|| field(obj, &["gameRoomInfo", "GameRoomInfo"]).and_then(as_object))
    {
        apply_match_room(room, state);
    } else {
        apply_match_room(obj, state);
    }
}

fn walk(value: &Value, state: &mut ParsedLog) {
    match value {
        Value::Object(map) => {
            if looks_like_inventory(map) {
                apply_inventory(map, state);
                return;
            }
            if let Some(room) = field(map, &["matchGameRoom"]).and_then(as_object) {
                if field(room, &["stateType", "StateType"]).is_some() {
                    apply_match_room(room, state);
                    return;
                }
            }
            if let Some(room) = field(map, &["gameRoomInfo"]).and_then(as_object) {
                if field(room, &["stateType", "StateType"]).is_some() {
                    apply_match_room(room, state);
                    return;
                }
            }
            if field(map, &["stateType", "StateType"]).is_some()
                && field(map, &["matchId", "MatchId"]).is_some()
            {
                apply_match_room(map, state);
                return;
            }
            for (key, value) in map {
                if key.eq_ignore_ascii_case("InventoryInfo") {
                    if let Some(obj) = value.as_object() {
                        apply_inventory(obj, state);
                    } else {
                        walk(value, state);
                    }
                    continue;
                }
                if key.eq_ignore_ascii_case("DeckSummaries") {
                    if let Some(rows) = value.as_array() {
                        apply_deck_summaries(rows, state);
                    } else if value.is_object() {
                        apply_deck_summaries(&[value.clone()], state);
                    }
                    continue;
                }
                if key.eq_ignore_ascii_case("MatchGameRoomStateChangedEvent") {
                    apply_match_event(value, state);
                    continue;
                }
                if key.eq_ignore_ascii_case("payload") || key.eq_ignore_ascii_case("request") {
                    if let Some(s) = value.as_str() {
                        if let Ok(inner) = serde_json::from_str::<Value>(s) {
                            walk(&inner, state);
                            continue;
                        }
                    }
                }
                walk(value, state);
            }
        }
        Value::Array(rows) => {
            for row in rows {
                walk(row, state);
            }
        }
        Value::String(s) => {
            let t = s.trim_start();
            if (t.starts_with('{') || t.starts_with('[')) && t.len() > 1 {
                if let Ok(inner) = serde_json::from_str::<Value>(t) {
                    walk(&inner, state);
                }
            }
        }
        _ => {}
    }
}

/// Parse an Arena `Player.log`-shaped text, following nested JSON strings
/// (`Payload`, `request`, `Payload.Payload` shapes) without inventing data.
pub fn parse_player_log(text: &str) -> ParsedLog {
    let mut state = ParsedLog::default();
    for line in text.lines() {
        state.lines_scanned += 1;
        let Some(start) = line.find('{') else {
            continue;
        };
        let Some(end) = line.rfind('}') else {
            continue;
        };
        if end <= start {
            continue;
        }
        let slice = &line[start..=end];
        let Ok(value) = serde_json::from_str::<Value>(slice) else {
            continue;
        };
        walk(&value, &mut state);
    }
    state
}

pub fn validate_parsed_log(parsed: &ParsedLog) -> Result<(), String> {
    if parsed.lines_scanned == 0 {
        return Err("bad_log: log is empty".to_string());
    }
    if parsed.inventory_records + parsed.deck_records + parsed.match_records == 0 {
        return Err(
            "bad_log: log contains no recognized InventoryInfo, DeckSummaries or completed match records"
                .to_string(),
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Card search
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct SearchOptions {
    pub q: Option<String>,
    pub owned: bool,
    pub rarity: Option<String>,
    pub set_code: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SearchCard {
    pub grp_id: u32,
    pub name: Option<String>,
    pub rarity: Option<String>,
    pub set_code: Option<String>,
    pub mana_value: Option<f64>,
    pub owned: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SearchResult {
    pub total: usize,
    pub cards: Vec<SearchCard>,
}

pub fn validate_search_options(opts: &SearchOptions) -> Result<(), String> {
    if let Some(rarity) = &opts.rarity {
        if canonical_rarity(rarity).is_none() {
            return Err(format!(
                "bad_query: rarity `{rarity}` must be common|uncommon|rare|mythic"
            ));
        }
    }
    if let Some(limit) = opts.limit {
        if limit == 0 || limit > 500 {
            return Err("bad_query: limit must be between 1 and 500".to_string());
        }
    }
    Ok(())
}

pub fn search_cards(
    catalog: &[CatalogCard],
    collection: &BTreeMap<u32, u32>,
    map: &BTreeMap<u32, String>,
    opts: &SearchOptions,
) -> SearchResult {
    let catalog_by_grp: BTreeMap<u32, &CatalogCard> =
        catalog.iter().map(|c| (c.grp_id, c)).collect();
    let mut grp_ids: BTreeSet<u32> = BTreeSet::new();
    grp_ids.extend(catalog.iter().map(|c| c.grp_id));
    grp_ids.extend(collection.keys().copied());
    grp_ids.extend(map.keys().copied());

    let terms: Vec<String> = opts
        .q
        .as_deref()
        .map(|q| {
            q.split_whitespace()
                .map(|t| t.to_ascii_lowercase())
                .collect()
        })
        .unwrap_or_default();
    let wanted_rarity = opts.rarity.as_deref().and_then(canonical_rarity);
    let wanted_set = opts
        .set_code
        .as_deref()
        .map(|s| s.trim().to_ascii_uppercase())
        .filter(|s| !s.is_empty());

    let mut cards: Vec<SearchCard> = Vec::new();
    for grp_id in grp_ids {
        let meta = catalog_by_grp.get(&grp_id).copied();
        let name = meta
            .map(|c| c.name.clone())
            .or_else(|| map.get(&grp_id).cloned());
        let rarity = meta.and_then(|c| c.rarity.clone());
        let set_code = meta.and_then(|c| c.set_code.clone());
        let mana_value = meta.and_then(|c| c.mana_value);
        let owned = collection.get(&grp_id).copied().unwrap_or(0);

        if !terms.is_empty() {
            let Some(name) = &name else {
                continue;
            };
            let lower = name.to_ascii_lowercase();
            if !terms.iter().all(|term| lower.contains(term)) {
                continue;
            }
        }
        if opts.owned && owned == 0 {
            continue;
        }
        if let Some(wanted) = &wanted_rarity {
            if rarity.as_deref() != Some(wanted.as_str()) {
                continue;
            }
        }
        if let Some(wanted) = &wanted_set {
            if set_code.as_deref() != Some(wanted.as_str()) {
                continue;
            }
        }
        cards.push(SearchCard {
            grp_id,
            name,
            rarity,
            set_code,
            mana_value,
            owned,
        });
    }
    cards.sort_by(|a, b| {
        let a_key = a.name.as_deref().map(|n| n.to_ascii_lowercase());
        let b_key = b.name.as_deref().map(|n| n.to_ascii_lowercase());
        a_key
            .is_none()
            .cmp(&b_key.is_none())
            .then_with(|| a_key.cmp(&b_key))
            .then_with(|| a.grp_id.cmp(&b.grp_id))
    });
    let total = cards.len();
    if let Some(limit) = opts.limit {
        cards.truncate(limit);
    }
    SearchResult { total, cards }
}

// ---------------------------------------------------------------------------
// Deck import parsing and resolution
// ---------------------------------------------------------------------------

fn parse_qty_prefix(token: &str) -> Option<u32> {
    let t = token.trim();
    let t = t.strip_suffix('x').or_else(|| t.strip_suffix('X')).unwrap_or(t);
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    t.parse::<u32>().ok()
}

fn parse_qty_suffix(token: &str) -> Option<u32> {
    let t = token.trim();
    let lower = t.to_ascii_lowercase();
    let digits = lower.strip_prefix('x')?;
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u32>().ok()
}

fn strip_printing(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    loop {
        let t = s.trim_end();
        if let Some(stripped) = t
            .strip_suffix("*F*")
            .or_else(|| t.strip_suffix("*f*"))
        {
            s = stripped.trim_end().to_string();
        } else {
            break;
        }
    }
    if let Some(idx) = s.rfind(" (") {
        let tail = &s[idx + 2..];
        if let Some(close) = tail.find(')') {
            let set = &tail[..close];
            let after = tail[close + 1..].trim();
            if !set.is_empty()
                && set
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
                && (after.is_empty() || after.split_whitespace().count() == 1)
            {
                s = s[..idx].trim_end().to_string();
            }
        }
    }
    s
}

pub fn parse_deck_text(text: &str, default_name: &str) -> Result<RawDeck, String> {
    let mut entries = Vec::new();
    let mut sideboard = false;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
            continue;
        }
        let header = line
            .trim_end_matches(':')
            .trim()
            .to_ascii_lowercase();
        match header.as_str() {
            "deck" | "main" | "main deck" | "maindeck" | "decklist" => {
                sideboard = false;
                continue;
            }
            "sideboard" | "side board" | "side" => {
                sideboard = true;
                continue;
            }
            "commander" => {
                return Err(
                    "bad_deck: commander section is not supported (main/sideboard only)"
                        .to_string(),
                );
            }
            _ => {}
        }
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.is_empty() {
            continue;
        }
        let (qty, name_tokens): (u32, &[&str]) =
            if let Some(qty) = parse_qty_prefix(tokens[0]) {
                (qty, &tokens[1..])
            } else if tokens.len() > 1 {
                if let Some(qty) = parse_qty_suffix(tokens[tokens.len() - 1]) {
                    (qty, &tokens[..tokens.len() - 1])
                } else {
                    (1, &tokens[..])
                }
            } else {
                (1, &tokens[..])
            };
        if qty == 0 || qty > 99 {
            return Err(format!(
                "bad_deck: invalid quantity in line `{raw_line}` (must be 1..=99)"
            ));
        }
        let joined = name_tokens.join(" ");
        let name = strip_printing(&joined);
        if name.trim().is_empty() {
            return Err(format!("bad_deck: missing card name in line `{raw_line}`"));
        }
        entries.push(DeckEntry {
            name: Some(name.trim().to_string()),
            grp_id: None,
            qty,
            sideboard,
        });
    }
    if entries.is_empty() {
        return Err("bad_deck: deck contains no cards".to_string());
    }
    if default_name.trim().is_empty() {
        return Err("bad_deck: deck name is empty".to_string());
    }
    Ok(RawDeck {
        id: None,
        name: Some(default_name.trim().to_string()),
        entries,
    })
}

fn parse_deck_card_list(
    value: &Value,
    sideboard: bool,
    entries: &mut Vec<DeckEntry>,
) -> Result<(), String> {
    match value {
        Value::Array(rows) => {
            for row in rows {
                if let Some(a) = row.as_array() {
                    if a.len() == 2 {
                        let grp = as_u32(&a[0])
                            .filter(|g| *g > 0)
                            .ok_or_else(|| "bad_deck: card pair needs a positive grpId".to_string())?;
                        let qty = as_u32(&a[1])
                            .ok_or_else(|| "bad_deck: card pair needs a numeric quantity".to_string())?;
                        if qty == 0 {
                            return Err("bad_deck: card quantity must be positive".to_string());
                        }
                        entries.push(DeckEntry {
                            name: None,
                            grp_id: Some(grp),
                            qty,
                            sideboard,
                        });
                        continue;
                    }
                    return Err("bad_deck: card array row must be [grpId, qty]".to_string());
                }
                let obj = row
                    .as_object()
                    .ok_or_else(|| "bad_deck: card row must be an object or pair".to_string())?;
                let grp_id = field(obj, &["grpId", "grp_id", "cardId", "CardId", "GrpId"])
                    .and_then(as_u32);
                let name = string_field(obj, &["name", "card", "card_name", "cardName"]);
                if grp_id.is_none() && name.is_none() {
                    return Err("bad_deck: card row needs `name` or `grpId`".to_string());
                }
                let qty = field(obj, &["qty", "quantity", "count", "Quantity", "Count"])
                    .and_then(as_u32)
                    .ok_or_else(|| "bad_deck: card row needs a numeric quantity".to_string())?;
                if qty == 0 {
                    return Err("bad_deck: card quantity must be positive".to_string());
                }
                if let Some(grp) = grp_id.filter(|g| *g > 0) {
                    entries.push(DeckEntry {
                        name: None,
                        grp_id: Some(grp),
                        qty,
                        sideboard,
                    });
                } else if let Some(grp) = grp_id {
                    return Err(format!("bad_deck: invalid grpId {grp}"));
                } else {
                    entries.push(DeckEntry {
                        name,
                        grp_id: None,
                        qty,
                        sideboard,
                    });
                }
            }
        }
        Value::Object(map) => {
            for (key, value) in map {
                let qty = as_u32(value)
                    .ok_or_else(|| format!("bad_deck: quantity for `{key}` must be a number"))?;
                if qty == 0 {
                    return Err("bad_deck: card quantity must be positive".to_string());
                }
                if let Ok(grp) = key.trim().parse::<u32>() {
                    if grp == 0 {
                        return Err("bad_deck: grpId must be positive".to_string());
                    }
                    entries.push(DeckEntry {
                        name: None,
                        grp_id: Some(grp),
                        qty,
                        sideboard,
                    });
                } else {
                    entries.push(DeckEntry {
                        name: Some(key.trim().to_string()),
                        grp_id: None,
                        qty,
                        sideboard,
                    });
                }
            }
        }
        _ => return Err("bad_deck: card list must be an array or object".to_string()),
    }
    Ok(())
}

pub fn parse_deck_json(text: &str) -> Result<RawDeck, String> {
    let value: Value =
        serde_json::from_str(text).map_err(|e| format!("bad_deck: deck is not JSON: {e}"))?;
    let obj = value
        .as_object()
        .ok_or_else(|| "bad_deck: deck JSON must be an object".to_string())?;
    let id = string_field(obj, &["id", "deckId", "DeckId", "deck_id"]);
    let name = string_field(obj, &["name", "Name", "deckName", "deck_name"]);
    let mut entries = Vec::new();
    let main = field(
        obj,
        &["main", "Main", "maindeck", "mainDeck", "MainDeck", "CardsMain1", "cardsMain1"],
    );
    let side = field(
        obj,
        &["sideboard", "Sideboard", "side", "Side", "CardsSideboard", "cardsSideboard"],
    );
    if let Some(main) = main {
        parse_deck_card_list(main, false, &mut entries)?;
    }
    if let Some(side) = side {
        parse_deck_card_list(side, true, &mut entries)?;
    }
    if entries.is_empty() {
        return Err("bad_deck: deck contains no cards".to_string());
    }
    Ok(RawDeck { id, name, entries })
}

pub fn parse_deck_input(text: &str, default_name: &str) -> Result<RawDeck, String> {
    let trimmed = text.trim_start();
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        parse_deck_json(text)
    } else {
        parse_deck_text(text, default_name)
    }
}

pub fn resolve_deck(
    raw: RawDeck,
    map: &BTreeMap<u32, String>,
    catalog: &[CatalogCard],
    default_name: &str,
) -> Result<DeckSpec, String> {
    let mut by_name: BTreeMap<String, u32> = BTreeMap::new();
    for card in catalog {
        by_name.insert(canonical_card_name(&card.name), card.grp_id);
    }
    for (grp, name) in map {
        by_name
            .entry(canonical_card_name(name))
            .or_insert(*grp);
    }
    let name = raw
        .name
        .unwrap_or_else(|| default_name.trim().to_string());
    if name.is_empty() {
        return Err("bad_deck: deck name is empty".to_string());
    }
    let mut main = BTreeMap::new();
    let mut sideboard = BTreeMap::new();
    for entry in raw.entries {
        let grp = if let Some(grp) = entry.grp_id {
            if grp == 0 {
                return Err("bad_deck: grpId must be positive".to_string());
            }
            grp
        } else {
            let name = entry.name.unwrap_or_default();
            let key = canonical_card_name(&name);
            match by_name.get(&key) {
                Some(grp) => *grp,
                None => {
                    return Err(format!(
                        "bad_deck: unknown card `{name}` (not in grp map or catalog)"
                    ))
                }
            }
        };
        let target = if entry.sideboard {
            &mut sideboard
        } else {
            &mut main
        };
        *target.entry(grp).or_insert(0) += entry.qty;
    }
    let id = raw
        .id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("deck-{}", slug(&name)));
    Ok(DeckSpec {
        id: Some(id),
        name,
        main,
        sideboard,
    })
}

// ---------------------------------------------------------------------------
// Collection-aware deckbuilding
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MissingCard {
    pub grp_id: u32,
    pub name: Option<String>,
    pub zone: String,
    pub qty: u32,
    pub rarity: Option<String>,
    pub basic: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WildcardNeed {
    pub rarity: String,
    pub needed: u32,
    pub available: u32,
    pub shortfall: u32,
    pub craftable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Suggestion {
    pub grp_id: u32,
    pub name: String,
    pub rarity: Option<String>,
    pub set_code: Option<String>,
    pub qty_owned: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DeckBuildResult {
    pub object: String,
    pub deck_id: Option<String>,
    pub deck_name: String,
    pub desired_main: u32,
    pub desired_sideboard: u32,
    pub desired_total: u32,
    pub owned_main: u32,
    pub owned_sideboard: u32,
    pub owned_total: u32,
    pub coverage_pct: f64,
    pub basics_needed: u32,
    pub missing: Vec<MissingCard>,
    pub wildcard_plan: Vec<WildcardNeed>,
    pub wildcards_available: BTreeMap<String, u32>,
    pub wildcards_total: u32,
    pub craftable: bool,
    pub suggestions: Vec<Suggestion>,
    pub unresolved_grp_ids: Vec<u32>,
    pub collection_copies: u32,
}

fn rarity_rank(rarity: Option<&str>) -> usize {
    match rarity {
        Some("common") => 0,
        Some("uncommon") => 1,
        Some("rare") => 2,
        Some("mythic") => 3,
        _ => 9,
    }
}

pub fn build_deck(
    spec: &DeckSpec,
    collection: &BTreeMap<u32, u32>,
    map: &BTreeMap<u32, String>,
    catalog: &[CatalogCard],
    wildcards: &BTreeMap<String, u32>,
) -> DeckBuildResult {
    let catalog_by_grp: BTreeMap<u32, &CatalogCard> =
        catalog.iter().map(|c| (c.grp_id, c)).collect();
    let name_for = |grp: u32| -> Option<String> {
        catalog_by_grp
            .get(&grp)
            .map(|c| c.name.clone())
            .or_else(|| map.get(&grp).cloned())
    };
    let rarity_for = |grp: u32| -> Option<String> {
        catalog_by_grp.get(&grp).and_then(|c| c.rarity.clone())
    };

    let mut grp_ids: BTreeSet<u32> = BTreeSet::new();
    grp_ids.extend(spec.main.keys().copied());
    grp_ids.extend(spec.sideboard.keys().copied());

    let mut desired_main = 0u32;
    let mut desired_sideboard = 0u32;
    let mut owned_main = 0u32;
    let mut owned_sideboard = 0u32;
    let mut basics_needed = 0u32;
    let mut needed: BTreeMap<String, u32> = BTreeMap::new();
    let mut missing: Vec<MissingCard> = Vec::new();
    let mut unresolved_grp_ids: Vec<u32> = Vec::new();

    for grp in grp_ids {
        let want_main = spec.main.get(&grp).copied().unwrap_or(0);
        let want_side = spec.sideboard.get(&grp).copied().unwrap_or(0);
        if want_main == 0 && want_side == 0 {
            continue;
        }
        desired_main += want_main;
        desired_sideboard += want_side;
        let owned_avail = collection.get(&grp).copied().unwrap_or(0);
        let take_main = want_main.min(owned_avail);
        let remaining = owned_avail.saturating_sub(take_main);
        let take_side = want_side.min(remaining);
        owned_main += take_main;
        owned_sideboard += take_side;
        let miss_main = want_main - take_main;
        let miss_side = want_side - take_side;
        if miss_main == 0 && miss_side == 0 {
            continue;
        }
        let name = name_for(grp);
        let rarity = rarity_for(grp);
        if name.is_none() {
            unresolved_grp_ids.push(grp);
        }
        let basic = name.as_deref().map(is_basic_land).unwrap_or(false);
        for (zone, qty) in [("main", miss_main), ("sideboard", miss_side)] {
            if qty == 0 {
                continue;
            }
            missing.push(MissingCard {
                grp_id: grp,
                name: name.clone(),
                zone: zone.to_string(),
                qty,
                rarity: rarity.clone(),
                basic,
            });
            if basic {
                basics_needed += qty;
            } else {
                let tier = rarity.clone().unwrap_or_else(|| "unknown".to_string());
                *needed.entry(tier).or_insert(0) += qty;
            }
        }
    }

    let mut wildcard_plan: Vec<WildcardNeed> = Vec::new();
    for tier in RARITY_ORDER {
        let need = needed.get(tier).copied().unwrap_or(0);
        let available = wildcards
            .get(&canonical_wildcard_tier(tier))
            .copied()
            .unwrap_or(0);
        let shortfall = need.saturating_sub(available);
        wildcard_plan.push(WildcardNeed {
            rarity: tier.to_string(),
            needed: need,
            available,
            shortfall,
            craftable: shortfall == 0,
        });
    }
    if let Some(unknown) = needed.get("unknown").copied() {
        if unknown > 0 {
            wildcard_plan.push(WildcardNeed {
                rarity: "unknown".to_string(),
                needed: unknown,
                available: 0,
                shortfall: unknown,
                craftable: false,
            });
        }
    }
    let craftable = wildcard_plan.iter().all(|w| w.craftable);

    let mut suggestions: Vec<Suggestion> = Vec::new();
    for (grp, qty_owned) in collection {
        if *qty_owned == 0
            || spec.main.contains_key(grp)
            || spec.sideboard.contains_key(grp)
        {
            continue;
        }
        let Some(name) = name_for(*grp) else {
            continue;
        };
        if is_basic_land(&name) {
            continue;
        }
        let rarity = rarity_for(*grp);
        let set_code = catalog_by_grp.get(grp).and_then(|c| c.set_code.clone());
        suggestions.push(Suggestion {
            grp_id: *grp,
            name,
            rarity,
            set_code,
            qty_owned: *qty_owned,
        });
    }
    suggestions.sort_by(|a, b| {
        rarity_rank(a.rarity.as_deref())
            .cmp(&rarity_rank(b.rarity.as_deref()))
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
            .then_with(|| a.grp_id.cmp(&b.grp_id))
    });

    let desired_total = desired_main + desired_sideboard;
    let owned_total = owned_main + owned_sideboard;
    let coverage_pct = if desired_total == 0 {
        100.0
    } else {
        ((owned_total as f64 / desired_total as f64) * 1000.0).round() / 10.0
    };
    let wildcards_total = wildcards.values().sum();
    let collection_copies = collection.values().sum();

    DeckBuildResult {
        object: "deckbuild".to_string(),
        deck_id: spec.id.clone(),
        deck_name: spec.name.clone(),
        desired_main,
        desired_sideboard,
        desired_total,
        owned_main,
        owned_sideboard,
        owned_total,
        coverage_pct,
        basics_needed,
        missing,
        wildcard_plan,
        wildcards_available: wildcards.clone(),
        wildcards_total,
        craftable,
        suggestions,
        unresolved_grp_ids,
        collection_copies,
    }
}
