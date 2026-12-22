//! Deterministic parsing and rules helpers: Scryfall-style search grammar,
//! decklist/mana/colour helpers, format rules, combo bracket heuristics and a
//! clean-room combat/rules calculator over the local catalogue.

use crate::store::Card;
use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

// ---------------------------------------------------------------------------
// Colour identity and mana
// ---------------------------------------------------------------------------

pub fn parse_color_identity(value: &str) -> Result<BTreeSet<char>> {
    let normalized = value.trim().to_lowercase();
    if normalized.is_empty() || normalized == "colorless" || normalized == "c" {
        return Ok(BTreeSet::new());
    }
    let named: Option<&str> = match normalized.as_str() {
        "azorius" => Some("WU"), "dimir" => Some("UB"), "rakdos" => Some("BR"),
        "gruul" => Some("RG"), "selesnya" => Some("GW"), "orzhov" => Some("WB"),
        "izzet" => Some("UR"), "golgari" => Some("BG"), "boros" => Some("RW"),
        "simic" => Some("GU"),
        "bant" => Some("WUG"), "esper" => Some("WUB"), "grixis" => Some("UBR"),
        "jund" => Some("BRG"), "naya" => Some("RGW"),
        "abzan" => Some("WBG"), "jeskai" => Some("WUR"), "sultai" => Some("BGU"),
        "mardu" => Some("WBR"), "temur" => Some("URG"),
        "glint" => Some("UBRG"), "dune" => Some("WBRG"), "ink" => Some("WURG"),
        "witch" => Some("WUBG"), "yore" => Some("WUBR"),
        "wubrg" => Some("WUBRG"), "5c" => Some("WUBRG"),
        "white" => Some("W"), "blue" => Some("U"), "black" => Some("B"),
        "red" => Some("R"), "green" => Some("G"),
        _ => None,
    };
    if let Some(letters) = named {
        return Ok(letters.chars().collect());
    }
    let upper = value.trim().to_uppercase();
    let mut set = BTreeSet::new();
    for ch in upper.chars() {
        match ch {
            'W' | 'U' | 'B' | 'R' | 'G' => {
                set.insert(ch);
            }
            _ => return Err(anyhow!("Unrecognized color identity: '{value}'")),
        }
    }
    if set.is_empty() {
        return Err(anyhow!("Unrecognized color identity: '{value}'"));
    }
    Ok(set)
}

pub fn identity_from_strings(values: &[String]) -> BTreeSet<char> {
    let mut set = BTreeSet::new();
    for v in values {
        for ch in v.to_uppercase().chars() {
            if "WUBRG".contains(ch) {
                set.insert(ch);
            }
        }
    }
    set
}

pub fn colors_within(card_identity: &[String], commander_identity: &BTreeSet<char>) -> bool {
    identity_from_strings(card_identity).is_subset(commander_identity)
}

pub fn count_pips(mana_cost: &str) -> BTreeMap<char, f64> {
    let mut counts: BTreeMap<char, f64> = BTreeMap::new();
    let chars: Vec<char> = mana_cost.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '{' {
            if let Some(end_rel) = chars[i + 1..].iter().position(|c| *c == '}') {
                let end = i + 1 + end_rel;
                let inner: String = chars[i + 1..end].iter().collect();
                let inner = inner.trim().to_uppercase();
                if let Some((a, b)) = inner.split_once('/') {
                    if b == "P" && a.len() == 1 && "WUBRG".contains(a) {
                        *counts.entry(a.chars().next().unwrap()).or_insert(0.0) += 0.5;
                    } else if a.len() == 1 && b.len() == 1 && "WUBRG".contains(a) && "WUBRG".contains(b) {
                        *counts.entry(a.chars().next().unwrap()).or_insert(0.0) += 0.5;
                        *counts.entry(b.chars().next().unwrap()).or_insert(0.0) += 0.5;
                    }
                } else if inner.len() == 1 {
                    let ch = inner.chars().next().unwrap();
                    if "WUBRG".contains(ch) {
                        *counts.entry(ch).or_insert(0.0) += 1.0;
                    }
                }
                i = end + 1;
                continue;
            }
        }
        i += 1;
    }
    counts
}

pub fn suggest_land_count(avg_cmc: f64, format_name: &str) -> i64 {
    let f = format_name.to_lowercase();
    if matches!(f.as_str(), "commander" | "brawl" | "oathbreaker" | "duel" | "edh" | "cedh") {
        (33.0 + avg_cmc * 1.5).round().clamp(33.0, 40.0) as i64
    } else {
        (19.0 + avg_cmc * 2.0).round().clamp(20.0, 26.0) as i64
    }
}

// ---------------------------------------------------------------------------
// Format rules and decklist parser
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
pub struct FormatRules {
    pub min_main: i64,
    pub max_sideboard: Option<i64>,
    pub max_copies: Option<i64>,
    pub singleton: bool,
    pub check_color_identity: bool,
    pub restricted_as_one: bool,
}

pub fn normalize_format(raw: &str) -> Result<&'static str> {
    let lowered = raw.trim().to_lowercase();
    let resolved = match lowered.as_str() {
        "edh" | "cedh" => "commander",
        "draft" | "sealed" => "limited",
        "standard" => "standard",
        "pioneer" => "pioneer",
        "modern" => "modern",
        "legacy" => "legacy",
        "vintage" => "vintage",
        "pauper" => "pauper",
        "commander" => "commander",
        "limited" => "limited",
        "brawl" => "brawl",
        "oathbreaker" => "oathbreaker",
        _ => {
            return Err(anyhow!(
                "Unknown format: '{}'. Valid formats: brawl, commander, legacy, limited, modern, oathbreaker, pauper, pioneer, standard, vintage",
                raw
            ))
        }
    };
    Ok(resolved)
}

pub fn format_rules(format_name: &str) -> FormatRules {
    match format_name {
        "standard" | "pioneer" | "modern" | "legacy" | "pauper" => FormatRules {
            min_main: 60,
            max_sideboard: Some(15),
            max_copies: Some(4),
            singleton: false,
            check_color_identity: false,
            restricted_as_one: false,
        },
        "vintage" => FormatRules {
            min_main: 60,
            max_sideboard: Some(15),
            max_copies: Some(4),
            singleton: false,
            check_color_identity: false,
            restricted_as_one: true,
        },
        "commander" => FormatRules {
            min_main: 100,
            max_sideboard: Some(0),
            max_copies: Some(1),
            singleton: true,
            check_color_identity: true,
            restricted_as_one: false,
        },
        "brawl" | "oathbreaker" => FormatRules {
            min_main: 60,
            max_sideboard: Some(0),
            max_copies: Some(1),
            singleton: true,
            check_color_identity: true,
            restricted_as_one: false,
        },
        _ => FormatRules {
            min_main: 40,
            max_sideboard: None,
            max_copies: None,
            singleton: false,
            check_color_identity: false,
            restricted_as_one: false,
        },
    }
}

pub fn is_basic_land(name: &str) -> bool {
    const BASIC_LANDS: &[&str] = &[
        "Plains", "Island", "Swamp", "Mountain", "Forest", "Wastes",
        "Snow-Covered Plains", "Snow-Covered Island", "Snow-Covered Swamp",
        "Snow-Covered Mountain", "Snow-Covered Forest",
    ];
    BASIC_LANDS.iter().any(|b| b.eq_ignore_ascii_case(name.trim()))
}

pub fn parse_decklist_entries(entries: &[String]) -> Vec<(i64, String)> {
    let (main, _side) = parse_decklist_split(entries);
    main
}

pub fn parse_decklist_split(entries: &[String]) -> (Vec<(i64, String)>, Vec<(i64, String)>) {
    let mut main = Vec::new();
    let mut side = Vec::new();
    let mut in_side = false;
    for raw in entries {
        let mut line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
            continue;
        }
        let lower = line.to_lowercase();
        if lower == "sideboard" {
            in_side = true;
            continue;
        }
        if lower == "deck" || lower == "mainboard" || lower == "main" {
            in_side = false;
            continue;
        }
        let mut this_side = in_side;
        if lower.starts_with("sb:") || lower.starts_with("sideboard:") {
            this_side = true;
            line = line.split_once(':').map(|(_, r)| r.trim()).unwrap_or("");
            if line.is_empty() {
                continue;
            }
        }
        let parsed = parse_deck_entry(line);
        if let Some((qty, name)) = parsed {
            if this_side {
                side.push((qty, name));
            } else {
                main.push((qty, name));
            }
        }
    }
    (main, side)
}

pub fn parse_deck_entry(entry: &str) -> Option<(i64, String)> {
    let entry = entry.trim();
    if entry.is_empty() {
        return None;
    }
    let mut parts = entry.splitn(2, char::is_whitespace);
    let first = parts.next()?;
    let rest = parts.next().map(|s| s.trim()).unwrap_or("");
    if rest.is_empty() {
        return Some((1, entry.to_string()));
    }
    let lower = first.to_lowercase();
    let qty_digits: String = lower.chars().take_while(|c| c.is_ascii_digit()).collect();
    if !qty_digits.is_empty() {
        let suffix_ok = lower.len() == qty_digits.len()
            || (lower.len() == qty_digits.len() + 1
                && (lower.ends_with('x') || lower.ends_with('X')));
        if suffix_ok {
            if let Ok(qty) = qty_digits.parse::<i64>() {
                if qty > 0 {
                    return Some((qty, rest.to_string()));
                }
            }
        }
    }
    Some((1, entry.to_string()))
}

pub fn parse_decklist_text(text: &str) -> (Vec<(i64, String)>, Vec<(i64, String)>) {
    let lines: Vec<String> = text.lines().map(String::from).collect();
    parse_decklist_split(&lines)
}

// ---------------------------------------------------------------------------
// Card lookup and search grammar
// ---------------------------------------------------------------------------

pub fn normalize_name(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

pub fn find_card_exact(cards: &[Card], name: &str) -> Option<Card> {
    let needle = name.trim().to_lowercase();
    cards
        .iter()
        .find(|c| c.name().trim().to_lowercase() == needle)
        .cloned()
}

pub fn find_card(cards: &[Card], name: &str, fuzzy: bool) -> Result<Card> {
    if let Some(card) = find_card_exact(cards, name) {
        return Ok(card);
    }
    if fuzzy {
        let needle = normalize_name(name);
        if !needle.is_empty() {
            let mut candidates: Vec<Card> = cards
                .iter()
                .filter(|c| {
                    let n = normalize_name(c.name());
                    n == needle || n.contains(&needle) || needle.contains(&n)
                })
                .cloned()
                .collect();
            candidates.sort_by_key(|c| (c.name().len(), c.name().to_string()));
            if let Some(card) = candidates.into_iter().next() {
                return Ok(card);
            }
        }
    }
    Err(anyhow!("card not found: '{name}'"))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cmp {
    Eq,
    Le,
    Ge,
    Lt,
    Gt,
}

#[derive(Debug, Clone)]
pub struct Term {
    pub negate: bool,
    pub field: String,
    pub cmp: Cmp,
    pub value: String,
}

fn tokenize_query(q: &str) -> std::result::Result<Vec<String>, String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut in_quote = false;
    for ch in q.chars() {
        if ch == '"' {
            in_quote = !in_quote;
            continue;
        }
        if ch.is_whitespace() && !in_quote {
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(ch);
        }
    }
    if in_quote {
        return Err("bad_query: unterminated quote".to_string());
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    Ok(tokens)
}

fn parse_cmp(value: &str) -> (Cmp, &str) {
    if let Some(rest) = value.strip_prefix("<=") {
        (Cmp::Le, rest)
    } else if let Some(rest) = value.strip_prefix(">=") {
        (Cmp::Ge, rest)
    } else if let Some(rest) = value.strip_prefix('<') {
        (Cmp::Lt, rest)
    } else if let Some(rest) = value.strip_prefix('>') {
        (Cmp::Gt, rest)
    } else if let Some(rest) = value.strip_prefix('=') {
        (Cmp::Eq, rest)
    } else {
        (Cmp::Eq, value)
    }
}

pub fn parse_query(q: &str) -> std::result::Result<Vec<Term>, String> {
    let tokens = tokenize_query(q)?;
    if tokens.is_empty() {
        return Err("bad_query: empty query".to_string());
    }
    let mut terms = Vec::new();
    for raw in tokens {
        let mut negate = false;
        let mut token = raw.as_str();
        if let Some(rest) = token.strip_prefix('-') {
            if !rest.is_empty() {
                negate = true;
                token = rest;
            }
        }
        if token.eq_ignore_ascii_case("and") || token.eq_ignore_ascii_case("or") {
            continue;
        }
        let (field, value) = match token.split_once(':') {
            Some((f, v)) => (f.to_lowercase(), v.trim().to_string()),
            None => ("any".to_string(), token.to_string()),
        };
        if value.is_empty() {
            return Err(format!("bad_query: empty value for field '{field}'"));
        }
        let known = [
            "any", "name", "!name", "set", "s", "edition", "e", "type", "t", "oracle", "o", "text",
            "mana", "m", "cmc", "mv", "color", "c", "id", "identity", "format", "f", "legal",
            "rarity", "r", "keyword", "kw", "k", "is", "price", "usd", "year", "date", "rank",
            "edhrec",
        ];
        if !known.contains(&field.as_str()) {
            return Err(format!("bad_query: unknown search field '{field}'"));
        }
        let cmp = if ["cmc", "mv", "price", "usd", "year", "date", "rank", "edhrec", "id", "identity", "color", "c"]
            .contains(&field.as_str())
        {
            let has_op = ["<=", ">=", "<", ">", "="]
                .iter()
                .any(|op| value.starts_with(op));
            let (c, v) = parse_cmp(&value);
            let c = if has_op {
                c
            } else if field == "id" || field == "identity" {
                Cmp::Le
            } else {
                Cmp::Eq
            };
            terms.push(Term { negate, field, cmp: c, value: v.to_string() });
            continue;
        } else {
            Cmp::Eq
        };
        terms.push(Term { negate, field, cmp, value });
    }
    if terms.is_empty() {
        return Err("bad_query: empty query".to_string());
    }
    Ok(terms)
}

fn numeric_cmp(actual: f64, cmp: Cmp, target: f64) -> bool {
    match cmp {
        Cmp::Eq => (actual - target).abs() < 1e-9,
        Cmp::Le => actual <= target,
        Cmp::Ge => actual >= target,
        Cmp::Lt => actual < target,
        Cmp::Gt => actual > target,
    }
}

pub fn match_term(card: &Card, term: &Term) -> bool {
    let val = term.value.to_lowercase();
    let result = match term.field.as_str() {
        "any" => {
            let hay = format!("{} {} {}", card.name(), card.type_line(), card.oracle_text()).to_lowercase();
            hay.contains(&val)
        }
        "name" => card.name().to_lowercase().contains(&val),
        "!name" => card.name().trim().to_lowercase() == val,
        "set" | "s" | "edition" | "e" => card.set_code().to_lowercase() == val,
        "type" | "t" => card.type_line().to_lowercase().contains(&val),
        "oracle" | "o" | "text" => card.oracle_text().to_lowercase().contains(&val),
        "mana" | "m" => card.mana_cost().to_lowercase().replace(' ', "").contains(&val.replace(' ', "")),
        "cmc" | "mv" => match term.value.parse::<f64>() {
            Ok(n) => numeric_cmp(card.cmc(), term.cmp, n),
            Err(_) => false,
        },
        "color" | "c" => match parse_color_identity(&term.value) {
            Ok(set) => {
                let card_colors = identity_from_strings(&card.colors());
                match term.cmp {
                    Cmp::Eq => !card_colors.is_empty() && card_colors.iter().any(|c| set.contains(c)),
                    Cmp::Le => card_colors.is_subset(&set),
                    Cmp::Ge => set.is_subset(&card_colors) && !set.is_empty(),
                    Cmp::Lt => card_colors.len() < set.len() && card_colors.is_subset(&set),
                    Cmp::Gt => card_colors.len() > set.len() && set.is_subset(&card_colors),
                }
            }
            Err(_) => false,
        },
        "id" | "identity" => match parse_color_identity(&term.value) {
            Ok(set) => {
                let card_id = identity_from_strings(&card.color_identity());
                match term.cmp {
                    Cmp::Eq => card_id == set,
                    Cmp::Le => card_id.is_subset(&set),
                    Cmp::Ge => set.is_subset(&card_id),
                    Cmp::Lt => card_id.len() < set.len() && card_id.is_subset(&set),
                    Cmp::Gt => card_id.len() > set.len() && set.is_subset(&card_id),
                }
            }
            Err(_) => false,
        },
        "format" | "f" | "legal" => match normalize_format(&term.value) {
            Ok(fmt) => card.legal_in(fmt),
            Err(_) => false,
        },
        "rarity" | "r" => card.rarity().eq_ignore_ascii_case(&val),
        "keyword" | "kw" | "k" => card.keywords().iter().any(|k| k.to_lowercase().contains(&val)),
        "is" => {
            let ty = card.type_line().to_lowercase();
            match val.as_str() {
                "commander" => ty.contains("legendary") && ty.contains("creature"),
                "token" => ty.contains("token"),
                other => ty.contains(other),
            }
        }
        "price" | "usd" => match (card.price_usd(), term.value.parse::<f64>()) {
            (Some(p), Ok(n)) => numeric_cmp(p, term.cmp, n),
            _ => false,
        },
        "year" | "date" => {
            let rel = card.released_at();
            if term.field == "date" && term.cmp == Cmp::Eq && !term.value.chars().all(|c| c.is_ascii_digit() || c == '-') {
                rel.starts_with(&term.value)
            } else {
                let year = rel.get(0..4).and_then(|s| s.parse::<f64>().ok());
                match (year, term.value.parse::<f64>()) {
                    (Some(y), Ok(n)) => numeric_cmp(y, term.cmp, n),
                    _ => false,
                }
            }
        }
        "rank" | "edhrec" => match (card.edhrec_rank(), term.value.parse::<f64>()) {
            (Some(r), Ok(n)) => numeric_cmp(r as f64, term.cmp, n),
            _ => false,
        },
        _ => false,
    };
    if term.negate { !result } else { result }
}

pub fn search_cards(cards: &[Card], query: &str) -> std::result::Result<Vec<Card>, String> {
    let terms = parse_query(query)?;
    Ok(cards
        .iter()
        .filter(|c| terms.iter().all(|t| match_term(c, t)))
        .cloned()
        .collect())
}

// ---------------------------------------------------------------------------
// Rules and combat
// ---------------------------------------------------------------------------

pub fn find_rule_number(rules: &[Value], number: &str) -> Option<Value> {
    let wanted = number.trim().trim_end_matches('.');
    rules
        .iter()
        .find(|r| r.get("number").and_then(|v| v.as_str()) == Some(wanted))
        .cloned()
        .or_else(|| {
            rules.iter().find(|r| {
                r.get("number")
                    .and_then(|v| v.as_str())
                    .map(|n| wanted.starts_with(n))
                    .unwrap_or(false)
            }).cloned()
        })
}

pub fn find_keyword_rule(rules: &[Value], keywords: &[Value], keyword: &str) -> Option<(String, Value)> {
    let needle = keyword.trim().to_lowercase();
    let mut rule_number = keywords
        .iter()
        .find(|k| k.get("name").and_then(|v| v.as_str()).map(|n| n.eq_ignore_ascii_case(&needle)).unwrap_or(false))
        .and_then(|k| k.get("rule").and_then(|v| v.as_str()).map(String::from));
    if rule_number.is_none() {
        if let Some(rule) = rules.iter().find(|r| {
            r.get("title").and_then(|v| v.as_str()).map(|t| t.to_lowercase() == needle).unwrap_or(false)
        }) {
            rule_number = rule.get("number").and_then(|v| v.as_str()).map(String::from);
        }
    }
    if rule_number.is_none() {
        if let Some(rule) = rules.iter().find(|r| {
            r.get("text").and_then(|v| v.as_str()).map(|t| t.to_lowercase().contains(&needle)).unwrap_or(false)
        }) {
            rule_number = rule.get("number").and_then(|v| v.as_str()).map(String::from);
        }
    }
    let num = rule_number?;
    let rule = find_rule_number(rules, &num)?;
    Some((num, rule))
}

pub fn extract_keywords_from_text(rules: &[Value], keywords: &[Value], text: &str) -> Vec<String> {
    let lower = text.to_lowercase();
    let mut found: Vec<String> = Vec::new();
    for k in keywords {
        if let Some(name) = k.get("name").and_then(|v| v.as_str()) {
            if lower.contains(&name.to_lowercase()) && !found.iter().any(|f| f.eq_ignore_ascii_case(name)) {
                found.push(name.to_string());
            }
        }
    }
    // Also scan rule titles for mechanics mentioned without keyword-table entries.
    for r in rules {
        if let Some(title) = r.get("title").and_then(|v| v.as_str()) {
            if title.len() > 3 && lower.contains(&title.to_lowercase()) && !found.iter().any(|f| f.eq_ignore_ascii_case(title)) {
                found.push(title.to_string());
            }
        }
    }
    found
}

#[derive(Clone, Debug)]
struct Combatant {
    name: String,
    power: f64,
    toughness: f64,
    keywords: Vec<String>,
    is_attacker: bool,
}

fn has_kw(c: &Combatant, kw: &str) -> bool {
    c.keywords.iter().any(|k| k.eq_ignore_ascii_case(kw))
}

fn resolve_combatant(cards: &[Card], entry: &str, extra: &[String], attacker: bool) -> Result<Combatant> {
    if let Some((p, t)) = entry.split_once('/') {
        if let (Ok(power), Ok(tough)) = (p.trim().parse::<f64>(), t.trim().parse::<f64>()) {
            return Ok(Combatant {
                name: entry.to_string(),
                power,
                toughness: tough,
                keywords: extra.iter().map(|k| k.to_lowercase()).collect(),
                is_attacker: attacker,
            });
        }
    }
    let card = find_card_exact(cards, entry)
        .ok_or_else(|| anyhow!("card not found: '{entry}'"))?;
    let power = card.power().ok_or_else(|| anyhow!("card '{}' has no power (not a creature)", card.name()))?;
    let toughness = card.toughness().ok_or_else(|| anyhow!("card '{}' has no toughness (not a creature)", card.name()))?;
    let mut keywords: Vec<String> = card.keywords().iter().map(|k| k.to_lowercase()).collect();
    if attacker {
        for k in extra {
            let lk = k.to_lowercase();
            if !keywords.contains(&lk) {
                keywords.push(lk);
            }
        }
    }
    Ok(Combatant {
        name: card.name().to_string(),
        power,
        toughness,
        keywords,
        is_attacker: attacker,
    })
}

pub fn combat_calculator(cards: &[Card], attackers: &[String], blockers: &[String], keywords: &[String]) -> Result<Value> {
    if attackers.is_empty() {
        return Err(anyhow!("attackers must not be empty"));
    }
    let extras: Vec<String> = keywords.iter().map(|k| k.to_lowercase()).collect();
    let att: Vec<Combatant> = attackers
        .iter()
        .map(|a| resolve_combatant(cards, a, &extras, true))
        .collect::<Result<Vec<_>>>()?;
    let blk: Vec<Combatant> = blockers
        .iter()
        .map(|b| resolve_combatant(cards, b, &[], false))
        .collect::<Result<Vec<_>>>()?;
    let mut steps: Vec<Value> = Vec::new();
    let mut assignments: Vec<Value> = Vec::new();
    for (idx, a) in att.iter().enumerate() {
        let blocker = blk.get(idx).cloned();
        let a_first = has_kw(a, "first strike") || has_kw(a, "double strike");
        let b_first = blocker.as_ref().map(|b| has_kw(b, "first strike") || has_kw(b, "double strike")).unwrap_or(false);
        let b_double = blocker.as_ref().map(|b| has_kw(b, "double strike")).unwrap_or(false);
        let a_double = has_kw(a, "double strike");
        let a_trample = has_kw(a, "trample");
        let a_deathtouch = has_kw(a, "deathtouch");
        let a_lifelink = has_kw(a, "lifelink");
        let b_deathtouch = blocker.as_ref().map(|b| has_kw(b, "deathtouch")).unwrap_or(false);
        let b_lifelink = blocker.as_ref().map(|b| has_kw(b, "lifelink")).unwrap_or(false);
        let mut a_damage = 0.0f64;
        let mut b_damage = 0.0f64;
        let mut a_alive = true;
        let mut b_alive = blocker.is_some();
        let mut damage_to_player = 0.0f64;
        let mut life_gain = 0.0f64;
        let mut step_entries: Vec<Value> = Vec::new();

        let any_first = a_first || b_first;
        let step_names: Vec<&str> = if any_first { vec!["first_strike", "regular"] } else { vec!["regular"] };
        for step_name in step_names {
            let a_active = a_alive
                && match step_name {
                    "first_strike" => a_first,
                    _ => !a_first || a_double,
                };
            let b_active = b_alive
                && blocker.is_some()
                && match step_name {
                    "first_strike" => b_first,
                    _ => !b_first || b_double,
                };
            let mut a_out_blocker = 0.0f64;
            let mut a_out_player = 0.0f64;
            let mut b_out_attacker = 0.0f64;
            if a_active {
                if let Some(b) = &blocker {
                    let lethal_needed = if a_deathtouch { 1.0 } else { b.toughness.max(0.0) };
                    if a_trample {
                        a_out_blocker = a.power.min(lethal_needed).max(0.0);
                        a_out_player = (a.power - a_out_blocker).max(0.0);
                    } else {
                        a_out_blocker = a.power.max(0.0);
                    }
                } else {
                    a_out_player = a.power.max(0.0);
                }
            }
            if b_active {
                if let Some(b) = &blocker {
                    b_out_attacker = b.power.max(0.0);
                }
            }
            // Both assign simultaneously within a combat damage step.
            if a_out_blocker > 0.0 {
                b_damage += a_out_blocker;
                if a_lifelink {
                    life_gain += a_out_blocker;
                }
            }
            if a_out_player > 0.0 {
                damage_to_player += a_out_player;
                if a_lifelink {
                    life_gain += a_out_player;
                }
            }
            if b_out_attacker > 0.0 {
                a_damage += b_out_attacker;
                if b_lifelink {
                    life_gain += b_out_attacker;
                }
            }
            // State-based destruction: deathtouch needs any nonzero damage.
            let b_killed_now = blocker.as_ref().map(|b| {
                b_alive
                    && ((a_deathtouch && b_damage > 0.0)
                        || (b_damage >= b.toughness.max(0.0) && b_damage > 0.0))
            }).unwrap_or(false);
            let a_killed_now = a_alive
                && ((b_deathtouch && a_damage > 0.0)
                    || (a_damage >= a.toughness.max(0.0) && a_damage > 0.0));
            if b_killed_now {
                b_alive = false;
            }
            if a_killed_now {
                a_alive = false;
            }
            step_entries.push(json!({
                "step": step_name,
                "attacker_active": a_active,
                "blocker_active": b_active,
                "damage_to_blocker": a_out_blocker,
                "damage_to_player": a_out_player,
                "damage_to_attacker": b_out_attacker,
                "blocker_destroyed": b_killed_now,
                "attacker_destroyed": a_killed_now,
            }));
        }
        steps.push(json!({
            "attacker": a.name,
            "blocker": blocker.as_ref().map(|b| b.name.clone()),
            "steps": step_entries,
        }));
        let b_destroyed = blocker.is_some() && !b_alive;
        assignments.push(json!({
            "attacker": a.name,
            "blocker": blocker.as_ref().map(|b| b.name.clone()),
            "attacker_power": a.power,
            "attacker_toughness": a.toughness,
            "blocker_power": blocker.as_ref().map(|b| b.power),
            "blocker_toughness": blocker.as_ref().map(|b| b.toughness),
            "attacker_keywords": a.keywords,
            "blocker_keywords": blocker.as_ref().map(|b| b.keywords.clone()).unwrap_or_default(),
            "damage_to_blocker": b_damage,
            "damage_to_attacker": a_damage,
            "damage_to_player": damage_to_player,
            "life_gain": life_gain,
            "attacker_destroyed": !a_alive,
            "blocker_destroyed": b_destroyed,
            "trample_to_player": a_trample && damage_to_player > 0.0,
        }));
    }
    Ok(json!({
        "object": "combat_calculation",
        "steps": steps,
        "assignments": assignments,
        "keywords_applied_to_attackers": extras,
        "note": "Deterministic combat damage framework over local card facts; verify with a judge for complex replacement/prevention effects.",
    }))
}

// ---------------------------------------------------------------------------
// Combo helpers and theme matching
// ---------------------------------------------------------------------------

pub fn combo_card_names(combo: &Value) -> Vec<String> {
    combo
        .get("cards")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|c| c.as_str().map(String::from)).collect())
        .unwrap_or_default()
}

pub fn find_combos_for_card(combos: &[Value], card_name: &str, identity: Option<&BTreeSet<char>>, limit: usize) -> Vec<Value> {
    let needle = card_name.trim().to_lowercase();
    let mut out: Vec<Value> = combos
        .iter()
        .filter(|c| combo_card_names(c).iter().any(|n| n.to_lowercase() == needle))
        .filter(|c| match identity {
            Some(filter) => {
                let cid: Vec<String> = c
                    .get("color_identity")
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                    .unwrap_or_default();
                identity_from_strings(&cid).is_subset(filter)
            }
            None => true,
        })
        .cloned()
        .collect();
    out.truncate(limit);
    out
}

pub fn find_decklist_combos(combos: &[Value], deck_names: &[String]) -> Vec<Value> {
    let present: BTreeSet<String> = deck_names.iter().map(|n| n.trim().to_lowercase()).collect();
    combos
        .iter()
        .filter(|c| {
            let names = combo_card_names(c);
            !names.is_empty() && names.iter().all(|n| present.contains(&n.to_lowercase()))
        })
        .cloned()
        .collect()
}

pub fn estimate_bracket(found_combos: &[Value], deck_cards: &[Card]) -> (i64, Vec<String>) {
    let mut bracket = 1i64;
    let mut reasons = Vec::new();
    if !found_combos.is_empty() {
        bracket = 3;
        reasons.push(format!("{} combo(s) detected", found_combos.len()));
        let max_combo_bracket = found_combos
            .iter()
            .filter_map(|c| c.get("bracket").and_then(|v| v.as_i64()))
            .max()
            .unwrap_or(3);
        if max_combo_bracket > bracket {
            bracket = max_combo_bracket;
            reasons.push(format!("combo bracket {} detected", max_combo_bracket));
        }
    }
    if found_combos.len() >= 3 {
        bracket = (bracket + 1).min(5);
        reasons.push("three or more combos".into());
    }
    let game_changers: Vec<&str> = deck_cards.iter().filter(|c| c.game_changer()).map(|c| c.name()).collect();
    if !game_changers.is_empty() {
        bracket = (bracket + 1).min(5);
        reasons.push(format!("{} game changer card(s)", game_changers.len()));
    }
    if reasons.is_empty() {
        reasons.push("no combos or game changers in local fixture data".into());
    }
    (bracket, reasons)
}

pub fn theme_score(text: &str, theme: &str) -> usize {
    let lower = text.to_lowercase();
    let t = theme.trim().to_lowercase();
    let patterns: Vec<&str> = match t.as_str() {
        "sacrifice" | "aristocrats" => vec!["sacrifice", "sacrificed", "dies"],
        "lifegain" | "life" => vec!["gain life", "lifelink", "loses 2 life"],
        "tokens" => vec!["token"],
        "discard" => vec!["discard"],
        "flying" => vec!["flying"],
        "spellslinger" => vec!["instant or sorcery", "cast a spell", "whenever you cast", "noncreature"],
        "counters" | "+1/+1 counters" => vec!["counter"],
        "graveyard" | "mill" => vec!["graveyard", "from your graveyard"],
        "treasure" => vec!["treasure"],
        "ramp" | "lands" => vec!["add {", "land"],
        "artifact" => vec!["artifact"],
        _ => Vec::new(),
    };
    if patterns.is_empty() {
        lower.matches(&t).count()
    } else {
        patterns.iter().map(|p| lower.matches(p).count()).sum()
    }
}
