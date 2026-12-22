//! P45 — `port-p45-ironsmith`: clean-room Rust rules engine port.
//!
//! Library surface: Oracle-text compiler, authored card catalogue, deck parser /
//! catalogue / legality, deterministic rules engine (see `engine`), puzzles and
//! share links, multiplayer lobbies + relay + clocks, and a pure-Rust WebAssembly
//! ABI (`p45_alloc` / `p45_call`) built with `cargo build --target wasm32-unknown-unknown`
//! without a Node runtime.

pub mod engine;

pub use engine::*;

use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::OnceLock;

pub const PORT_ID: &str = "p45-ironsmith";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const ATTRIBUTION: &str = "Clean-room behaviour port of Chiplis/ironsmith (behaviour study only; no upstream code or data copied) with an authored rules engine, authored card fixtures and a pure-Rust wasm export; no Java/JS/Node/Python runtime.";
pub const STATE_SCHEMA: &str = "p45-state-v1";
pub const DECKS_SCHEMA: &str = "p45-decks-v1";
pub const PUZZLES_SCHEMA: &str = "p45-puzzles-v1";
pub const WASM_EXPORTS: &[&str] = &["p45_alloc", "p45_free", "p45_call", "p45_last_len"];
pub const MAX_PLAYERS: usize = 4;
pub const DISCONNECT_GRACE_SECONDS: i64 = 60;
pub const FORMATS: &[&str] = &[
    "standard", "pioneer", "modern", "legacy", "vintage", "pauper", "commander",
];
pub const MIGRATION_SQL: &str = include_str!("../migrations/0001_init.sql");
pub const FIXTURE_CARDS_JSON: &str = include_str!("../fixtures/cards.json");
pub const FIXTURE_DECKS_JSON: &str = include_str!("../fixtures/decks.json");
pub const FIXTURE_PUZZLES_JSON: &str = include_str!("../fixtures/puzzles.json");

// ---------------------------------------------------------------------------
// Mana
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ManaSymbol {
    White,
    Blue,
    Black,
    Red,
    Green,
    Colorless,
    Generic(u32),
    Phyrexian(String),
    X,
}

impl ManaSymbol {
    pub fn color_letter(&self) -> Option<&'static str> {
        match self {
            ManaSymbol::White => Some("W"),
            ManaSymbol::Blue => Some("U"),
            ManaSymbol::Black => Some("B"),
            ManaSymbol::Red => Some("R"),
            ManaSymbol::Green => Some("G"),
            ManaSymbol::Colorless => Some("C"),
            ManaSymbol::Phyrexian(c) => match c.as_str() {
                "W" => Some("W"),
                "U" => Some("U"),
                "B" => Some("B"),
                "R" => Some("R"),
                "G" => Some("G"),
                _ => None,
            },
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct ManaCost {
    pub symbols: Vec<ManaSymbol>,
}

impl ManaCost {
    pub fn parse(text: &str) -> Result<ManaCost> {
        let mut symbols = Vec::new();
        let mut rest = text.trim();
        while let Some(open) = rest.find('{') {
            if !rest[..open].trim().is_empty() {
                bail!("bad_cost: text before mana symbol in '{text}'");
            }
            let close = rest[open..]
                .find('}')
                .ok_or_else(|| anyhow!("bad_cost: unclosed mana symbol in '{text}'"))?
                + open;
            let body = rest[open + 1..close].trim().to_ascii_uppercase();
            if body == "X" {
                symbols.push(ManaSymbol::X);
            } else if let Ok(n) = body.parse::<u32>() {
                symbols.push(ManaSymbol::Generic(n));
            } else if body.len() == 3 && body.ends_with("/P") {
                let c = &body[..1];
                if !matches!(c, "W" | "U" | "B" | "R" | "G") {
                    bail!("bad_cost: unknown phyrexian colour '{c}'");
                }
                symbols.push(ManaSymbol::Phyrexian(c.to_string()));
            } else {
                match body.as_str() {
                    "W" => symbols.push(ManaSymbol::White),
                    "U" => symbols.push(ManaSymbol::Blue),
                    "B" => symbols.push(ManaSymbol::Black),
                    "R" => symbols.push(ManaSymbol::Red),
                    "G" => symbols.push(ManaSymbol::Green),
                    "C" => symbols.push(ManaSymbol::Colorless),
                    other => bail!("bad_cost: unsupported mana symbol '{other}'"),
                }
            }
            rest = &rest[close + 1..];
        }
        if !rest.trim().is_empty() {
            // Bare generic numbers are accepted for legacy shorthand (`2`).
            let trimmed = rest.trim();
            if let Ok(n) = trimmed.parse::<u32>() {
                symbols.push(ManaSymbol::Generic(n));
            } else {
                bail!("bad_cost: trailing text '{trimmed}' in mana cost");
            }
        }
        Ok(ManaCost { symbols })
    }

    pub fn mana_value(&self) -> u32 {
        self.symbols
            .iter()
            .map(|s| match s {
                ManaSymbol::Generic(n) => *n,
                ManaSymbol::X => 0,
                _ => 1,
            })
            .sum()
    }

    pub fn has_x(&self) -> bool {
        self.symbols.iter().any(|s| matches!(s, ManaSymbol::X))
    }

    pub fn phyrexian_count(&self) -> usize {
        self.symbols
            .iter()
            .filter(|s| matches!(s, ManaSymbol::Phyrexian(_)))
            .count()
    }

    pub fn is_empty(&self) -> bool {
        self.symbols.is_empty()
    }

    pub fn render(&self) -> String {
        let mut out = String::new();
        for s in &self.symbols {
            match s {
                ManaSymbol::White => out.push_str("{W}"),
                ManaSymbol::Blue => out.push_str("{U}"),
                ManaSymbol::Black => out.push_str("{B}"),
                ManaSymbol::Red => out.push_str("{R}"),
                ManaSymbol::Green => out.push_str("{G}"),
                ManaSymbol::Colorless => out.push_str("{C}"),
                ManaSymbol::Generic(n) => out.push_str(&format!("{{{n}}}")),
                ManaSymbol::Phyrexian(c) => out.push_str(&format!("{{{c}/P}}")),
                ManaSymbol::X => out.push_str("{X}"),
            }
        }
        out
    }
}

// ---------------------------------------------------------------------------
// Card model + Oracle compiler
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Keyword {
    Flying,
    Reach,
    Trample,
    Haste,
    Vigilance,
    Lifelink,
    Deathtouch,
    FirstStrike,
    DoubleStrike,
    Defender,
    Flash,
    Hexproof,
    Menace,
}

impl Keyword {
    fn parse(text: &str) -> Option<Keyword> {
        let t = text.trim().to_ascii_lowercase();
        Some(match t.as_str() {
            "flying" => Keyword::Flying,
            "reach" => Keyword::Reach,
            "trample" => Keyword::Trample,
            "haste" => Keyword::Haste,
            "vigilance" => Keyword::Vigilance,
            "lifelink" => Keyword::Lifelink,
            "deathtouch" => Keyword::Deathtouch,
            "first strike" => Keyword::FirstStrike,
            "double strike" => Keyword::DoubleStrike,
            "defender" => Keyword::Defender,
            "flash" => Keyword::Flash,
            "hexproof" => Keyword::Hexproof,
            "menace" => Keyword::Menace,
            _ => return None,
        })
    }

    pub fn name(&self) -> &'static str {
        match self {
            Keyword::Flying => "flying",
            Keyword::Reach => "reach",
            Keyword::Trample => "trample",
            Keyword::Haste => "haste",
            Keyword::Vigilance => "vigilance",
            Keyword::Lifelink => "lifelink",
            Keyword::Deathtouch => "deathtouch",
            Keyword::FirstStrike => "first_strike",
            Keyword::DoubleStrike => "double_strike",
            Keyword::Defender => "defender",
            Keyword::Flash => "flash",
            Keyword::Hexproof => "hexproof",
            Keyword::Menace => "menace",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TriggerEvent {
    Etb,
    Attacks,
    Dies,
    Upkeep,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TargetSpec {
    AnyTarget,
    TargetCreature,
    TargetSpell,
}

impl TargetSpec {
    pub fn label(&self) -> &'static str {
        match self {
            TargetSpec::AnyTarget => "any target",
            TargetSpec::TargetCreature => "target creature",
            TargetSpec::TargetSpell => "target spell",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DamageAmount {
    Fixed(u32),
    X,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EffectPlayer {
    Controller,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Effect {
    Damage { amount: DamageAmount, target: TargetSpec },
    GainLife { amount: u32, player: EffectPlayer },
    Draw { count: u32, player: EffectPlayer },
    Pump { power: i32, toughness: i32, target: TargetSpec },
    SetBasePt { power: i32, toughness: i32, target: TargetSpec },
    Destroy { target: TargetSpec },
    DestroyAllCreatures,
    CounterSpell,
    CreateToken { power: u32, toughness: u32, colors: Vec<String>, subtype: String },
    AddCounters { counter_kind: String, count: u32, target: TargetSpec },
    ChooseCardName,
    ChooseObject,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReplacementEffect {
    DoubleDamage { controller_only: bool },
    PreventOne { controller_only: bool },
}

impl ReplacementEffect {
    pub fn describe(&self) -> &'static str {
        match self {
            ReplacementEffect::DoubleDamage { .. } => "double damage",
            ReplacementEffect::PreventOne { .. } => "prevent 1 damage",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct AbilityCost {
    pub tap: bool,
    pub mana: ManaCost,
    pub life: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Ability {
    Keyword { keyword: Keyword },
    ManaAbility { cost: AbilityCost, produces: Vec<String>, text: String },
    Activated { cost: AbilityCost, effect: Effect, text: String },
    Triggered { event: TriggerEvent, effect: Effect, text: String },
    Replacement { effect: ReplacementEffect, text: String },
    Anthem { power: i32, toughness: i32, other_only: bool, controller_only: bool, text: String },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Mode {
    pub label: String,
    pub effects: Vec<Effect>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CardDef {
    pub name: String,
    pub set: String,
    pub collector: String,
    pub mana_cost: ManaCost,
    pub colors: Vec<String>,
    pub types: Vec<String>,
    pub subtypes: Vec<String>,
    pub power: Option<i32>,
    pub toughness: Option<i32>,
    pub oracle_text: String,
    pub rarity: String,
    pub legal_formats: Vec<String>,
    pub abilities: Vec<Ability>,
    pub spell_effects: Vec<Effect>,
    pub modes: Vec<Mode>,
}

impl CardDef {
    pub fn is_creature(&self) -> bool {
        self.types.iter().any(|t| t == "Creature")
    }
    pub fn is_land(&self) -> bool {
        self.types.iter().any(|t| t == "Land")
    }
    pub fn is_instant_or_sorcery(&self) -> bool {
        self.types.iter().any(|t| t == "Instant" || t == "Sorcery")
    }
    pub fn is_sorcery(&self) -> bool {
        self.types.iter().any(|t| t == "Sorcery")
    }
    pub fn has_keyword(&self, kw: Keyword) -> bool {
        self.abilities
            .iter()
            .any(|a| matches!(a, Ability::Keyword { keyword } if *keyword == kw))
    }
    pub fn mana_value(&self) -> u32 {
        self.mana_cost.mana_value()
    }
}

fn split_statements(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for chunk in text.split('.') {
        let t = chunk.trim();
        if !t.is_empty() {
            out.push(t.to_string());
        }
    }
    out
}

fn parse_cost_text(text: &str) -> Result<AbilityCost> {
    let mut cost = AbilityCost::default();
    let mut remaining = text.trim().to_string();
    if remaining.to_ascii_uppercase().starts_with('T') {
        let rest = remaining[1..].trim_start();
        if rest.is_empty() || rest.starts_with(',') {
            cost.tap = true;
            remaining = rest.trim_start_matches(',').trim().to_string();
        }
    }
    if let Some(idx) = remaining.to_ascii_lowercase().find("pay ") {
        let tail = remaining[idx + 4..].trim();
        let num: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(n) = num.parse::<u32>() {
            cost.life = n;
            remaining = tail[num.len()..].trim_start_matches(" life").trim().to_string();
        }
    }
    if !remaining.is_empty() {
        cost.mana = ManaCost::parse(&remaining)?;
    }
    Ok(cost)
}

fn compile_effect_text(text: &str, ctx: &str) -> Result<Effect> {
    let t = text.trim();
    let lower = t.to_ascii_lowercase();

    // Damage
    if let Some(rest) = lower.strip_prefix("deal ") {
        if let Some(idx) = rest.find(" damage to ") {
            let amount_text = rest[..idx].trim();
            let target_text = rest[idx + " damage to ".len()..].trim();
            let amount = if amount_text == "x" {
                DamageAmount::X
            } else {
                match amount_text.parse::<u32>() {
                    Ok(n) => DamageAmount::Fixed(n),
                    Err(_) => bail!("bad_oracle: cannot parse damage amount in '{t}'"),
                }
            };
            let target = match target_text {
                "any target" => TargetSpec::AnyTarget,
                "target creature" | "target creature or planeswalker" => TargetSpec::TargetCreature,
                other => bail!("bad_oracle: unsupported damage target '{other}' in '{t}'"),
            };
            return Ok(Effect::Damage { amount, target });
        }
    }
    // Gain life
    if let Some(rest) = lower.strip_prefix("gain ") {
        if let Some(idx) = rest.find(" life") {
            if let Ok(n) = rest[..idx].trim().parse::<u32>() {
                return Ok(Effect::GainLife { amount: n, player: EffectPlayer::Controller });
            }
        }
    }
    // Draw
    if lower == "draw a card" {
        return Ok(Effect::Draw { count: 1, player: EffectPlayer::Controller });
    }
    if let Some(rest) = lower.strip_prefix("draw ") {
        let words: Vec<&str> = rest.split_whitespace().collect();
        if words.len() >= 2 && words[1].starts_with("card") {
            if let Ok(n) = words[0].parse::<u32>() {
                return Ok(Effect::Draw { count: n, player: EffectPlayer::Controller });
            }
        }
    }
    // Pump
    if let Some(idx) = lower.find(" gets +") {
        let rest = &lower[idx + " gets ".len()..];
        if let Some(until_idx) = rest.find(" until end of turn") {
            let nums = &rest[..until_idx];
            if let Some((p, tx)) = nums.split_once('/') {
                let p = p.trim_start_matches('+').trim();
                let tx = tx.trim_start_matches('+').trim();
                if let (Ok(power), Ok(toughness)) = (p.parse::<i32>(), tx.parse::<i32>()) {
                    let target = target_from_phrase(&lower[..idx]);
                    return Ok(Effect::Pump { power, toughness, target });
                }
            }
        }
    }
    // Set base P/T
    if lower.contains("has base power and toughness ") {
        let after = &lower[lower.find("has base power and toughness ").unwrap() + 29..];
        let nums: String = after.chars().take_while(|c| c.is_ascii_digit() || *c == '/').collect();
        if let Some((p, tx)) = nums.split_once('/') {
            if let (Ok(power), Ok(toughness)) = (p.parse::<i32>(), tx.parse::<i32>()) {
                let idx = lower.find("target creature").unwrap_or(0);
                let target = target_from_phrase(&lower[..idx]);
                return Ok(Effect::SetBasePt { power, toughness, target });
            }
        }
    }
    // Destroy
    if lower == "destroy all creatures" {
        return Ok(Effect::DestroyAllCreatures);
    }
    if lower.starts_with("destroy target ") {
        let what = lower["destroy ".len()..].trim();
        let target = match what {
            "target creature" => TargetSpec::TargetCreature,
            other => bail!("bad_oracle: unsupported destroy target '{other}' in '{t}'"),
        };
        return Ok(Effect::Destroy { target });
    }
    if lower == "counter target spell" {
        return Ok(Effect::CounterSpell);
    }
    // Token
    if lower.starts_with("create a ") && lower.contains("token") {
        let words: Vec<&str> = lower.split_whitespace().collect();
        // create a P/T [color] <Subtype> creature token
        let pt = words.get(2).copied().unwrap_or("");
        let (p, tx) = pt
            .split_once('/')
            .ok_or_else(|| anyhow!("bad_oracle: token text missing P/T in '{t}'"))?;
        let power: u32 = p.parse().map_err(|_| anyhow!("bad_oracle: bad token power in '{t}'"))?;
        let toughness: u32 = tx
            .parse()
            .map_err(|_| anyhow!("bad_oracle: bad token toughness in '{t}'"))?;
        let color_word = words.get(3).copied().unwrap_or("");
        let colors = match color_word {
            "white" => vec!["W".to_string()],
            "blue" => vec!["U".to_string()],
            "black" => vec!["B".to_string()],
            "red" => vec!["R".to_string()],
            "green" => vec!["G".to_string()],
            "colorless" => vec![],
            _ => bail!("bad_oracle: unsupported token colour '{color_word}' in '{t}'"),
        };
        let subtype_raw = words
            .get(4)
            .copied()
            .ok_or_else(|| anyhow!("bad_oracle: token text missing subtype in '{t}'"))?
            .to_string();
        let mut chars = subtype_raw.chars();
        let subtype = match chars.next() {
            Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
            None => subtype_raw,
        };
        return Ok(Effect::CreateToken { power, toughness, colors, subtype });
    }
    // Counters
    if lower.starts_with("put a +1/+1 counter on ") {
        let target = target_from_phrase(&lower);
        return Ok(Effect::AddCounters {
            counter_kind: "+1/+1".to_string(),
            count: 1,
            target,
        });
    }
    if lower.starts_with("put ") && lower.contains(" counter") {
        // "put two +1/+1 counters on target creature"
        if let Some(two) = lower.strip_prefix("put two +1/+1 counters on ") {
            let _ = two;
            return Ok(Effect::AddCounters {
                counter_kind: "+1/+1".to_string(),
                count: 2,
                target: TargetSpec::TargetCreature,
            });
        }
    }
    if lower == "choose a card name" {
        return Ok(Effect::ChooseCardName);
    }
    if lower == "choose a creature" || lower == "choose a permanent" {
        return Ok(Effect::ChooseObject);
    }
    bail!("bad_oracle: unsupported effect in {ctx}: '{t}'")
}

fn target_from_phrase(text: &str) -> TargetSpec {
    if text.contains("any target") {
        TargetSpec::AnyTarget
    } else if text.contains("target spell") {
        TargetSpec::TargetSpell
    } else {
        TargetSpec::TargetCreature
    }
}

/// Compile the authored simplified Oracle text into runtime abilities.
pub fn compile_oracle(oracle_text: &str) -> Result<Vec<Ability>> {
    let mut abilities = Vec::new();
    for stmt in split_statements(oracle_text) {
        let lower = stmt.to_ascii_lowercase();
        // Keyword line (comma separated)
        let parts: Vec<&str> = stmt.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
        if !parts.is_empty() && parts.iter().all(|p| Keyword::parse(p).is_some()) {
            for p in parts {
                abilities.push(Ability::Keyword { keyword: Keyword::parse(p).unwrap() });
            }
            continue;
        }
        // Triggered abilities
        for (prefix, event) in [
            ("when ~ enters the battlefield, ", TriggerEvent::Etb),
            ("whenever ~ attacks, ", TriggerEvent::Attacks),
            ("whenever ~ dies, ", TriggerEvent::Dies),
            ("at the beginning of your upkeep, ", TriggerEvent::Upkeep),
        ] {
            if let Some(rest) = lower.strip_prefix(prefix) {
                let effect = compile_effect_text(rest, &stmt)?;
                abilities.push(Ability::Triggered { event, effect, text: stmt.clone() });
                // handled
                break;
            }
        }
        if abilities.last().map(|a| matches!(a, Ability::Triggered { text, .. } if text == &stmt)).unwrap_or(false) {
            continue;
        }
        // Replacement effects (static)
        if lower == "if a source you control would deal damage, it deals double that damage instead" {
            abilities.push(Ability::Replacement {
                effect: ReplacementEffect::DoubleDamage { controller_only: true },
                text: stmt.clone(),
            });
            continue;
        }
        if lower == "if a creature you control would be dealt damage, prevent 1 of that damage" {
            abilities.push(Ability::Replacement {
                effect: ReplacementEffect::PreventOne { controller_only: true },
                text: stmt.clone(),
            });
            continue;
        }
        // Anthems
        if let Some(rest) = lower.strip_prefix("other creatures you control get +") {
            if let Some((p, tx)) = rest.split_once('/') {
                let tx = tx.split_whitespace().next().unwrap_or("");
                if let (Ok(power), Ok(toughness)) = (p.parse::<i32>(), tx.parse::<i32>()) {
                    abilities.push(Ability::Anthem {
                        power,
                        toughness,
                        other_only: true,
                        controller_only: true,
                        text: stmt.clone(),
                    });
                    continue;
                }
            }
        }
        // Activated abilities (cost: effect)
        if let Some((cost_text, effect_text)) = stmt.split_once(':') {
            let cost_text_trim = cost_text.trim();
            // Only treat as activation when the left side looks like a cost.
            let looks_like_cost = cost_text_trim.eq_ignore_ascii_case("T")
                || cost_text_trim.starts_with('{')
                || cost_text_trim.to_ascii_uppercase().starts_with("T,")
                || cost_text_trim.to_ascii_lowercase().starts_with("pay ")
                || cost_text_trim.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false);
            if looks_like_cost {
                let cost = parse_cost_text(cost_text_trim)?;
                let effect_lower = effect_text.trim().to_ascii_lowercase();
                if let Some(rest) = effect_lower.strip_prefix("add ") {
                    let colors: Vec<String> = rest
                        .split_whitespace()
                        .filter_map(|w| {
                            let sym = w.trim_matches(|c: char| !c.is_ascii_alphanumeric());
                            Some(match sym {
                                "w" | "{w}" => "W",
                                "u" | "{u}" => "U",
                                "b" | "{b}" => "B",
                                "r" | "{r}" => "R",
                                "g" | "{g}" => "G",
                                "c" | "{c}" => "C",
                                _ => return None,
                            })
                            .map(|s| s.to_string())
                        })
                        .collect();
                    if colors.is_empty() {
                        // handle "add {G}{G}" single token like "{g}{g}"
                        let mut chars = Vec::new();
                        let mut it = effect_lower.chars().peekable();
                        while let Some(c) = it.next() {
                            if c == '{' {
                                if let Some(col) = it.next() {
                                    if matches!(col, 'w' | 'u' | 'b' | 'r' | 'g' | 'c') {
                                        chars.push(col.to_ascii_uppercase().to_string());
                                    }
                                    while let Some(x) = it.next() {
                                        if x == '}' {
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                        if chars.is_empty() {
                            bail!("bad_oracle: mana ability produces no colour in '{stmt}'");
                        }
                        abilities.push(Ability::ManaAbility { cost, produces: chars, text: stmt.clone() });
                        continue;
                    }
                    abilities.push(Ability::ManaAbility { cost, produces: colors, text: stmt.clone() });
                    continue;
                }
                let effect = compile_effect_text(effect_text, &stmt)?;
                abilities.push(Ability::Activated { cost, effect, text: stmt.clone() });
                continue;
            }
        }
        // Spell effects are compiled by the caller using spell_effects.
        // Unknown sentence at this stage is an oracle compile error.
        bail!("bad_oracle: unrecognised statement '{stmt}'");
    }
    Ok(abilities)
}

fn compile_spell_effects(types: &[String], oracle_text: &str) -> Result<(Vec<Effect>, Vec<Mode>)> {
    let is_spell = types.iter().any(|t| t == "Instant" || t == "Sorcery");
    if !is_spell || oracle_text.trim().is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let lower = oracle_text.trim().to_ascii_lowercase();
    if let Some((_, rest)) = oracle_text.trim().split_once('—') {
        if !lower.starts_with("choose one") {
            bail!("bad_oracle: unexpected dash in spell text");
        }
        let mut modes = Vec::new();
        for part in rest.split("; or ") {
            let clean = part.trim().trim_start_matches("or ").trim();
            let label = clean.to_string();
            let effect = compile_effect_text(clean, oracle_text)?;
            modes.push(Mode { label, effects: vec![effect] });
        }
        if modes.is_empty() {
            bail!("bad_oracle: charm with no modes");
        }
        return Ok((Vec::new(), modes));
    }
    // Some spells have multiple sentences.
    let mut effects = Vec::new();
    for stmt in split_statements(oracle_text) {
        effects.push(compile_effect_text(&stmt, oracle_text)?);
    }
    Ok((effects, Vec::new()))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CustomCardSpec {
    pub name: String,
    #[serde(default)]
    pub set: String,
    #[serde(default)]
    pub collector: String,
    pub mana_cost: String,
    pub types: Vec<String>,
    #[serde(default)]
    pub subtypes: Vec<String>,
    #[serde(default)]
    pub power: Option<i32>,
    #[serde(default)]
    pub toughness: Option<i32>,
    #[serde(default)]
    pub oracle_text: String,
    #[serde(default)]
    pub colors: Vec<String>,
    #[serde(default)]
    pub rarity: String,
    #[serde(default)]
    pub legal_formats: Vec<String>,
}

/// Compile a custom card definition (custom cards/board setup parity).
pub fn compile_custom_card(spec: CustomCardSpec) -> Result<CardDef> {
    if spec.name.trim().is_empty() {
        bail!("bad_card: custom card needs a name");
    }
    if spec.types.is_empty() {
        bail!("bad_card: custom card '{}' needs at least one type", spec.name);
    }
    let mana_cost = ManaCost::parse(&spec.mana_cost)?;
    let abilities = if spec.types.iter().any(|t| t == "Instant" || t == "Sorcery") {
        Vec::new()
    } else {
        compile_oracle(&spec.oracle_text)?
    };
    let (spell_effects, modes) = compile_spell_effects(&spec.types, &spec.oracle_text)?;
    if spec.types.iter().any(|t| t == "Creature")
        && (spec.power.is_none() || spec.toughness.is_none())
    {
        bail!("bad_card: custom creature '{}' needs power and toughness", spec.name);
    }
    Ok(CardDef {
        name: spec.name,
        set: if spec.set.is_empty() { "CUSTOM".into() } else { spec.set },
        collector: if spec.collector.is_empty() { "0".into() } else { spec.collector },
        mana_cost,
        colors: spec.colors,
        types: spec.types,
        subtypes: spec.subtypes,
        power: spec.power,
        toughness: spec.toughness,
        oracle_text: spec.oracle_text,
        rarity: if spec.rarity.is_empty() { "common".into() } else { spec.rarity },
        legal_formats: if spec.legal_formats.is_empty() {
            vec!["casual".into()]
        } else {
            spec.legal_formats
        },
        abilities,
        spell_effects,
        modes,
    })
}

static CARDS: OnceLock<Vec<CardDef>> = OnceLock::new();

fn load_cards_from_fixture() -> Vec<CardDef> {
    let raw: Vec<Value> = serde_json::from_str(FIXTURE_CARDS_JSON).expect("cards fixture");
    raw.into_iter()
        .map(|v| {
            let name = v["name"].as_str().unwrap().to_string();
            let mana_cost = ManaCost::parse(v["mana_cost"].as_str().unwrap_or("")).unwrap();
            let types: Vec<String> = serde_json::from_value(v["types"].clone()).unwrap();
            let subtypes: Vec<String> = serde_json::from_value(v["subtypes"].clone()).unwrap_or_default();
            let oracle_text = v["oracle_text"].as_str().unwrap_or("").to_string();
            let abilities = if types.iter().any(|t| t == "Instant" || t == "Sorcery") {
                Vec::new()
            } else {
                compile_oracle(&oracle_text).unwrap_or_else(|e| panic!("{name}: {e:#}"))
            };
            let (spell_effects, modes) = compile_spell_effects(&types, &oracle_text)
                .unwrap_or_else(|e| panic!("{name}: {e:#}"));
            CardDef {
                name,
                set: v["set"].as_str().unwrap_or("P45").to_string(),
                collector: v["collector"].as_str().unwrap_or("000").to_string(),
                mana_cost,
                colors: serde_json::from_value(v["colors"].clone()).unwrap_or_default(),
                types,
                subtypes,
                power: v["power"].as_i64().map(|n| n as i32),
                toughness: v["toughness"].as_i64().map(|n| n as i32),
                oracle_text,
                rarity: v["rarity"].as_str().unwrap_or("common").to_string(),
                legal_formats: serde_json::from_value(v["legal_formats"].clone()).unwrap_or_default(),
                abilities,
                spell_effects,
                modes,
            }
        })
        .collect()
}

pub fn cards() -> &'static Vec<CardDef> {
    CARDS.get_or_init(load_cards_from_fixture)
}

pub fn card_by_name(name: &str) -> Option<&'static CardDef> {
    let lower = name.trim().to_ascii_lowercase();
    cards().iter().find(|c| c.name.to_ascii_lowercase() == lower)
}

pub fn card_legal_in(name: &str, format: &str) -> bool {
    card_by_name(name)
        .map(|c| c.legal_formats.iter().any(|f| f.eq_ignore_ascii_case(format)))
        .unwrap_or(false)
}

// ---------------------------------------------------------------------------
// Deck parser / legality / catalogue
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeckEntry {
    pub qty: u32,
    pub name: String,
    pub set: Option<String>,
    pub collector: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct ParsedDeck {
    pub deck: Vec<DeckEntry>,
    pub commander: Vec<DeckEntry>,
    pub sideboard: Vec<DeckEntry>,
    pub companion: Vec<DeckEntry>,
    pub maybeboard: Vec<DeckEntry>,
}

impl ParsedDeck {
    pub fn total(&self) -> u32 {
        self.commander_total() + self.deck_total() + self.companion_total()
    }
    pub fn commander_total(&self) -> u32 {
        self.commander.iter().map(|e| e.qty).sum()
    }
    pub fn deck_total(&self) -> u32 {
        self.deck.iter().map(|e| e.qty).sum()
    }
    pub fn companion_total(&self) -> u32 {
        self.companion.iter().map(|e| e.qty).sum()
    }
    pub fn all_entries(&self) -> Vec<&DeckEntry> {
        self.deck
            .iter()
            .chain(self.commander.iter())
            .chain(self.sideboard.iter())
            .chain(self.companion.iter())
            .collect()
    }
}

fn parse_entry_line(line: &str) -> Option<DeckEntry> {
    let mut parts = line.split_whitespace();
    let qty_str = parts.next()?;
    let qty: u32 = qty_str.parse().ok()?;
    let rest: Vec<&str> = parts.collect();
    if rest.is_empty() {
        return None;
    }
    let text = rest.join(" ");
    // Forms: "Name (P45) 018", "Name [P45:018]", "Name (P45:018)"
    let mut set = None;
    let mut collector = None;
    let mut name_parts: Vec<String> = Vec::new();
    let mut tokens = text.split_whitespace().peekable();
    while let Some(tok) = tokens.next() {
        if tok.starts_with('(') && tok.ends_with(')') && tok.len() > 2 {
            let inner = &tok[1..tok.len() - 1];
            match inner.split_once(':') {
                Some((s, c)) => {
                    set = Some(s.to_ascii_uppercase());
                    collector = Some(c.to_string());
                }
                None => {
                    let s = inner.to_ascii_uppercase();
                    let next_plausible = tokens
                        .peek()
                        .map(|n| n.chars().all(|c| c.is_ascii_digit()) && !n.is_empty())
                        .unwrap_or(false);
                    if next_plausible {
                        set = Some(s);
                        collector = tokens.next().map(|s| s.to_string());
                    } else {
                        set = Some(s);
                    }
                }
            }
        } else if tok.starts_with('[') && tok.ends_with(']') && tok.len() > 2 {
            let inner = &tok[1..tok.len() - 1];
            if let Some((s, c)) = inner.split_once(':') {
                set = Some(s.to_ascii_uppercase());
                collector = Some(c.to_string());
            }
        } else {
            name_parts.push(tok.to_string());
        }
    }
    if name_parts.is_empty() {
        return None;
    }
    Some(DeckEntry {
        qty,
        name: name_parts.join(" "),
        set,
        collector,
    })
}

/// Parse an MTGO/Arena-style deck list with section headers
/// (`Deck`, `Commander`, `Sideboard`, `Companion`, `Maybeboard`).
pub fn parse_decklist(text: &str) -> Result<ParsedDeck> {
    let mut deck = ParsedDeck::default();
    let mut section = "deck";
    let mut entries = 0usize;
    for raw in text.lines() {
        let line = raw.split("//").next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let header = line.trim_end_matches(':').to_ascii_lowercase();
        match header.as_str() {
            "deck" | "mainboard" | "main" => {
                section = "deck";
                continue;
            }
            "commander" => {
                section = "commander";
                continue;
            }
            "sideboard" => {
                section = "sideboard";
                continue;
            }
            "companion" => {
                section = "companion";
                continue;
            }
            "maybeboard" => {
                section = "maybeboard";
                continue;
            }
            _ => {}
        }
        if line.starts_with('#') || line.starts_with("TOTAL") {
            continue;
        }
        let entry = parse_entry_line(line)
            .ok_or_else(|| anyhow!("bad_deck: cannot parse line '{line}'"))?;
        if let Some(set) = &entry.set {
            if let Some(def) = card_by_name(&entry.name) {
                if set != &def.set {
                    // Printing selection: accept an authored alias printing only.
                    if !(set == "P45" || set == def.set.as_str() || entry.collector.as_deref() == Some(def.collector.as_str())) {
                        bail!(
                            "bad_deck: no printing for '{}' in set {set} (available: {} {})",
                            entry.name,
                            def.set,
                            def.collector
                        );
                    }
                }
            }
        }
        match section {
            "commander" => deck.commander.push(entry),
            "sideboard" => deck.sideboard.push(entry),
            "companion" => deck.companion.push(entry),
            "maybeboard" => deck.maybeboard.push(entry),
            _ => deck.deck.push(entry),
        }
        entries += 1;
    }
    if entries == 0 {
        bail!("bad_deck: deck list has no cards");
    }
    Ok(deck)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LegalityIssue {
    pub kind: String,
    pub detail: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LegalityReport {
    pub format: String,
    pub legal: bool,
    pub cards: u32,
    pub issues: Vec<LegalityIssue>,
}

fn is_basic_land(def: &CardDef) -> bool {
    def.is_land()
        && def
            .subtypes
            .iter()
            .any(|s| matches!(s.as_str(), "Plains" | "Island" | "Swamp" | "Mountain" | "Forest"))
}

/// Check deck legality against the authored card snapshot for a format.
pub fn check_legality(deck: &ParsedDeck, format: &str) -> LegalityReport {
    let fmt = format.trim().to_ascii_lowercase();
    let mut issues = Vec::new();
    if !FORMATS.contains(&fmt.as_str()) {
        issues.push(LegalityIssue {
            kind: "unknown_format".into(),
            detail: format!("format '{format}' is not one of {}", FORMATS.join(", ")),
        });
    }
    let mut counts: BTreeMap<String, u32> = BTreeMap::new();
    let entries: Vec<&DeckEntry> = deck
        .deck
        .iter()
        .chain(deck.commander.iter())
        .chain(deck.sideboard.iter())
        .chain(deck.companion.iter())
        .collect();
    for e in &entries {
        let Some(def) = card_by_name(&e.name) else {
            issues.push(LegalityIssue {
                kind: "unknown_card".into(),
                detail: format!("'{}' is not in the authored card snapshot", e.name),
            });
            continue;
        };
        if fmt != "casual" && !def.legal_formats.iter().any(|f| f == &fmt) {
            issues.push(LegalityIssue {
                kind: "not_legal".into(),
                detail: format!("'{}' is not legal in {fmt}", e.name),
            });
        }
        let is_side = deck.sideboard.iter().any(|s| s.name == e.name && s.qty == e.qty);
        if !is_side {
            *counts.entry(e.name.clone()).or_insert(0) += e.qty;
        }
    }
    for (name, qty) in &counts {
        let Some(def) = card_by_name(name) else { continue };
        if is_basic_land(def) {
            continue;
        }
        let limit = if fmt == "commander" { 1 } else { 4 };
        if *qty > limit {
            issues.push(LegalityIssue {
                kind: "too_many_copies".into(),
                detail: format!("'{name}' appears {qty} times (max {limit} in {fmt})"),
            });
        }
    }
    if fmt == "commander" {
        if deck.commander.is_empty() {
            issues.push(LegalityIssue {
                kind: "missing_commander".into(),
                detail: "commander deck needs a Commander section".into(),
            });
        }
        let total = deck.commander_total() + deck.deck_total() + deck.companion_total();
        if total != 100 {
            issues.push(LegalityIssue {
                kind: "deck_size".into(),
                detail: format!("commander deck must total exactly 100 cards, found {total}"),
            });
        }
    } else if fmt == "pauper" {
        for e in &entries {
            if let Some(def) = card_by_name(&e.name) {
                if def.rarity != "common" {
                    issues.push(LegalityIssue {
                        kind: "rarity".into(),
                        detail: format!("'{}' is {} (pauper allows commons only)", e.name, def.rarity),
                    });
                }
            }
        }
    } else {
        let total = deck.deck_total();
        if total < 60 {
            issues.push(LegalityIssue {
                kind: "deck_size".into(),
                detail: format!("deck must have at least 60 cards, found {total}"),
            });
        }
    }
    LegalityReport {
        format: fmt,
        legal: issues.is_empty(),
        cards: entries.iter().map(|e| e.qty).sum(),
        issues,
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CatalogueDeck {
    pub id: String,
    pub name: String,
    pub colors: Vec<String>,
    pub format: String,
    pub featured: bool,
    pub description: String,
    pub cards: Vec<DeckEntry>,
    #[serde(default)]
    pub commander: Option<String>,
    pub total_cards: u32,
}

static DECKS: OnceLock<Vec<CatalogueDeck>> = OnceLock::new();

pub fn deck_catalogue() -> &'static Vec<CatalogueDeck> {
    DECKS.get_or_init(|| {
        let raw: Vec<Value> = serde_json::from_str(FIXTURE_DECKS_JSON).expect("decks fixture");
        raw.into_iter()
            .map(|v| {
                let cards: Vec<DeckEntry> = v["cards"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|c| DeckEntry {
                        qty: c["qty"].as_u64().unwrap() as u32,
                        name: c["name"].as_str().unwrap().to_string(),
                        set: None,
                        collector: None,
                    })
                    .collect();
                let commander = v["commander"].as_str().map(str::to_string);
                let mut total: u32 = cards.iter().map(|c| c.qty).sum();
                if commander.is_some() {
                    total += 1;
                }
                CatalogueDeck {
                    id: v["id"].as_str().unwrap().to_string(),
                    name: v["name"].as_str().unwrap().to_string(),
                    colors: serde_json::from_value(v["colors"].clone()).unwrap(),
                    format: v["format"].as_str().unwrap().to_string(),
                    featured: v["featured"].as_bool().unwrap_or(false),
                    description: v["description"].as_str().unwrap_or("").to_string(),
                    cards,
                    commander,
                    total_cards: total,
                }
            })
            .collect()
    })
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct CatalogueQuery {
    pub q: Option<String>,
    pub format: Option<String>,
    pub color: Option<String>,
    pub featured: Option<bool>,
}

pub fn search_catalogue(query: &CatalogueQuery) -> Vec<CatalogueDeck> {
    deck_catalogue()
        .iter()
        .filter(|d| {
            if let Some(fmt) = &query.format {
                if !d.format.eq_ignore_ascii_case(fmt.trim()) {
                    return false;
                }
            }
            if let Some(color) = &query.color {
                let want = color.trim().to_ascii_uppercase();
                // Multi-letter colors like "WU" match if deck contains all letters.
                if !want.chars().all(|c| d.colors.iter().any(|dc| dc == &c.to_string())) {
                    return false;
                }
            }
            if let Some(f) = query.featured {
                if d.featured != f {
                    return false;
                }
            }
            if let Some(text) = &query.q {
                let t = text.trim().to_ascii_lowercase();
                if !t.is_empty()
                    && !(d.name.to_ascii_lowercase().contains(&t)
                        || d.description.to_ascii_lowercase().contains(&t)
                        || d.cards.iter().any(|c| c.name.to_ascii_lowercase().contains(&t)))
                {
                    return false;
                }
            }
            true
        })
        .cloned()
        .collect()
}

// ---------------------------------------------------------------------------
// Puzzles + share links
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PuzzlePermanent {
    pub name: String,
    #[serde(default)]
    pub tapped: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PuzzlePlayer {
    pub name: String,
    pub life: i32,
    #[serde(default)]
    pub hand: Vec<String>,
    #[serde(default)]
    pub battlefield: Vec<PuzzlePermanent>,
    #[serde(default)]
    pub library: Vec<String>,
    #[serde(default)]
    pub graveyard: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Puzzle {
    pub id: String,
    pub name: String,
    pub description: String,
    pub active: usize,
    pub turn: u32,
    pub phase: String,
    pub objective: String,
    pub players: Vec<PuzzlePlayer>,
}

static PUZZLES: OnceLock<Vec<Puzzle>> = OnceLock::new();

pub fn puzzles() -> &'static Vec<Puzzle> {
    PUZZLES.get_or_init(|| serde_json::from_str(FIXTURE_PUZZLES_JSON).expect("puzzles fixture"))
}

pub fn puzzle(id: &str) -> Option<&'static Puzzle> {
    puzzles().iter().find(|p| p.id == id)
}

pub fn puzzle_share_link(p: &Puzzle) -> String {
    let json = serde_json::to_vec(p).expect("puzzle encode");
    format!("ironsmith://puzzle/{}", hex::encode(json))
}

pub fn puzzle_from_link(link: &str) -> Result<Puzzle> {
    let payload = link
        .trim()
        .strip_prefix("ironsmith://puzzle/")
        .ok_or_else(|| anyhow!("bad_link: expected ironsmith://puzzle/<hex>"))?;
    let bytes = hex::decode(payload).map_err(|e| anyhow!("bad_link: {e}"))?;
    let p: Puzzle = serde_json::from_slice(&bytes).map_err(|e| anyhow!("bad_link: {e}"))?;
    Ok(p)
}

// ---------------------------------------------------------------------------
// Lobbies, clocks, relay, reconnect
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LobbyPlayer {
    pub name: String,
    pub seat: usize,
    pub identity: String,
    pub ready: bool,
    pub disconnected_at: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChatMessage {
    pub sender: String,
    pub text: String,
    pub at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Lobby {
    pub code: String,
    pub host: String,
    pub format: String,
    pub public: bool,
    pub hide_ip: bool,
    pub state: String, // waiting | started | finished
    pub paused: bool,
    pub players: Vec<LobbyPlayer>,
    pub chat: Vec<ChatMessage>,
    pub created_at: i64,
    pub rematch_count: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RelayMessage {
    pub seq: u64,
    pub lobby: String,
    pub from: String,
    pub payload: Value,
    pub at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RelayLog {
    pub next_seq: u64,
    pub messages: Vec<RelayMessage>,
}

impl Default for RelayLog {
    fn default() -> Self {
        Self { next_seq: 1, messages: Vec::new() }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChessClock {
    pub base_ms: i64,
    pub increment_ms: i64,
    pub remaining_ms: Vec<i64>,
    pub tournament: bool,
    pub round_elapsed_ms: i64,
    pub round_limit_ms: Option<i64>,
    pub timed_out: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TimeoutCertificate {
    pub game_id: String,
    pub loser: usize,
    pub winner: usize,
    pub elapsed_ms: i64,
    pub remaining_ms: Vec<i64>,
    pub at_ms: i64,
    pub sha256: String,
}

#[derive(Clone, Debug)]
pub struct LobbyStore {
    pub lobbies: BTreeMap<String, Lobby>,
    pub relay: RelayLog,
    pub code_counter: u64,
}

impl Default for LobbyStore {
    fn default() -> Self {
        Self { lobbies: BTreeMap::new(), relay: RelayLog::default(), code_counter: 1 }
    }
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn identity_token(name: &str, code: &str, seat: usize) -> String {
    let mut h = Sha256::new();
    h.update(format!("p45:{code}:{seat}:{name}").as_bytes());
    hex::encode(&h.finalize()[..8])
}

impl LobbyStore {
    pub fn create(&mut self, host: &str, format: &str, public: bool, hide_ip: bool) -> Result<Lobby> {
        if host.trim().is_empty() {
            bail!("bad_request: lobby host name required");
        }
        let fmt = format.trim().to_ascii_lowercase();
        if !FORMATS.contains(&fmt.as_str()) {
            bail!("bad_format: unknown format '{format}'");
        }
        let code = format!("L{:04}", self.code_counter);
        self.code_counter += 1;
        let identity = identity_token(host, &code, 0);
        let lobby = Lobby {
            code: code.clone(),
            host: host.to_string(),
            format: fmt,
            public,
            hide_ip,
            state: "waiting".into(),
            paused: false,
            players: vec![LobbyPlayer {
                name: host.to_string(),
                seat: 0,
                identity,
                ready: false,
                disconnected_at: None,
            }],
            chat: Vec::new(),
            created_at: now_ms(),
            rematch_count: 0,
        };
        self.lobbies.insert(code, lobby.clone());
        Ok(lobby)
    }

    pub fn invite_link(&self, code: &str) -> Result<String> {
        let lobby = self.get(code)?;
        Ok(format!("ironsmith://lobby/{}?format={}", lobby.code, lobby.format))
    }

    pub fn get(&self, code: &str) -> Result<&Lobby> {
        self.lobbies
            .get(code)
            .ok_or_else(|| anyhow!("not_found: lobby '{code}' does not exist"))
    }

    pub fn get_mut(&mut self, code: &str) -> Result<&mut Lobby> {
        self.lobbies
            .get_mut(code)
            .ok_or_else(|| anyhow!("not_found: lobby '{code}' does not exist"))
    }

    pub fn list_public(&self, format: Option<&str>) -> Vec<Lobby> {
        self.lobbies
            .values()
            .filter(|l| l.public)
            .filter(|l| match format {
                Some(f) => l.format.eq_ignore_ascii_case(f.trim()),
                None => true,
            })
            .cloned()
            .collect()
    }

    pub fn join(&mut self, code: &str, name: &str) -> Result<Lobby> {
        if name.trim().is_empty() {
            bail!("bad_request: player name required");
        }
        let lobby = self.get_mut(code)?;
        if lobby.state != "waiting" {
            bail!("bad_state: lobby '{code}' is already {}", lobby.state);
        }
        if lobby.players.len() >= MAX_PLAYERS {
            bail!("lobby_full: lobby '{code}' already has {MAX_PLAYERS} players");
        }
        if let Some(existing) = lobby.players.iter_mut().find(|p| p.name == name) {
            if existing.disconnected_at.is_some() {
                existing.disconnected_at = None;
                return Ok(lobby.clone());
            }
            return Ok(lobby.clone());
        }
        let seat = lobby.players.len();
        let identity = identity_token(name, code, seat);
        lobby.players.push(LobbyPlayer {
            name: name.to_string(),
            seat,
            identity,
            ready: false,
            disconnected_at: None,
        });
        Ok(lobby.clone())
    }

    pub fn set_ready(&mut self, code: &str, name: &str, ready: bool) -> Result<Lobby> {
        let lobby = self.get_mut(code)?;
        let player = lobby
            .players
            .iter_mut()
            .find(|p| p.name == name)
            .ok_or_else(|| anyhow!("not_found: '{name}' is not in lobby '{code}'"))?;
        player.ready = ready;
        Ok(lobby.clone())
    }

    pub fn start(&mut self, code: &str, requester: &str) -> Result<Lobby> {
        let lobby = self.get_mut(code)?;
        if lobby.host != requester {
            bail!("bad_request: only the host can start the game");
        }
        if lobby.players.len() < 2 {
            bail!("bad_state: need at least 2 players to start");
        }
        if lobby.players.iter().any(|p| !p.ready) {
            bail!("bad_state: all players must be ready");
        }
        lobby.state = "started".into();
        Ok(lobby.clone())
    }

    pub fn rematch(&mut self, code: &str, requester: &str) -> Result<Lobby> {
        let lobby = self.get_mut(code)?;
        if lobby.host != requester {
            bail!("bad_request: only the host can call a rematch");
        }
        lobby.state = "waiting".into();
        lobby.rematch_count += 1;
        for p in &mut lobby.players {
            p.ready = false;
        }
        Ok(lobby.clone())
    }

    pub fn chat(&mut self, code: &str, sender: &str, text: &str) -> Result<ChatMessage> {
        if text.trim().is_empty() {
            bail!("bad_request: chat text required");
        }
        let lobby = self.get_mut(code)?;
        if !lobby.players.iter().any(|p| p.name == sender) {
            bail!("not_found: '{sender}' is not in lobby '{code}'");
        }
        let msg = ChatMessage { sender: sender.to_string(), text: text.to_string(), at: now_ms() };
        lobby.chat.push(msg.clone());
        Ok(msg)
    }

    pub fn disconnect(&mut self, code: &str, name: &str, at: i64) -> Result<Lobby> {
        let lobby = self.get_mut(code)?;
        let player = lobby
            .players
            .iter_mut()
            .find(|p| p.name == name)
            .ok_or_else(|| anyhow!("not_found: '{name}' is not in lobby '{code}'"))?;
        player.disconnected_at = Some(at);
        lobby.paused = true;
        Ok(lobby.clone())
    }

    pub fn reconnect(&mut self, code: &str, identity: &str) -> Result<Lobby> {
        let lobby = self.get_mut(code)?;
        let player = lobby
            .players
            .iter_mut()
            .find(|p| p.identity == identity)
            .ok_or_else(|| anyhow!("not_found: identity is not seated in lobby '{code}'"))?;
        player.disconnected_at = None;
        if lobby.players.iter().all(|p| p.disconnected_at.is_none()) {
            lobby.paused = false;
        }
        Ok(lobby.clone())
    }

    pub fn set_paused(&mut self, code: &str, host: &str, paused: bool) -> Result<Lobby> {
        let lobby = self.get_mut(code)?;
        if lobby.host != host {
            bail!("bad_request: only the host can pause or resume");
        }
        lobby.paused = paused;
        Ok(lobby.clone())
    }

    /// Advance disconnect grace timers at `now`; expired seats forfeit.
    pub fn tick_grace(&mut self, code: &str, now: i64) -> Result<(Lobby, Vec<String>)> {
        let lobby = self.get_mut(code)?;
        let mut forfeited = Vec::new();
        for p in &mut lobby.players {
            if let Some(at) = p.disconnected_at {
                if now - at >= DISCONNECT_GRACE_SECONDS * 1000 {
                    forfeited.push(p.name.clone());
                }
            }
        }
        let names: Vec<String> = forfeited.clone();
        if !names.is_empty() {
            // Forfeit keeps the seat (identity can reconnect) but records loss via state.
            lobby.state = "finished".into();
        }
        Ok((lobby.clone(), names))
    }

    pub fn relay_send(&mut self, lobby: &str, from: &str, payload: Value) -> Result<RelayMessage> {
        let exists = self.lobbies.get(lobby).is_some();
        let hide_ip = self.lobbies.get(lobby).map(|l| l.hide_ip).unwrap_or(false);
        if exists && self.lobbies.get(lobby).map(|l| !l.players.iter().any(|p| p.name == from)).unwrap_or(false) {
            bail!("not_found: '{from}' is not in lobby '{lobby}'");
        }
        let seq = self.relay.next_seq;
        self.relay.next_seq += 1;
        let message = RelayMessage {
            seq,
            lobby: lobby.to_string(),
            from: from.to_string(),
            payload,
            at: now_ms(),
        };
        let _ = hide_ip; // hide-IP mode is the default relay shape: no socket addresses are ever carried
        self.relay.messages.push(message.clone());
        Ok(message)
    }

    pub fn relay_poll(&self, lobby: &str, since: u64) -> Vec<RelayMessage> {
        self.relay
            .messages
            .iter()
            .filter(|m| m.lobby == lobby && m.seq > since)
            .cloned()
            .collect()
    }
}

impl ChessClock {
    pub fn new(players: usize, base_ms: i64, increment_ms: i64, tournament: bool, round_limit_ms: Option<i64>) -> Result<ChessClock> {
        if base_ms <= 0 {
            bail!("bad_clock: base_ms must be positive");
        }
        if players < 2 || players > MAX_PLAYERS {
            bail!("bad_clock: {players} players is not 2..=4");
        }
        Ok(ChessClock {
            base_ms,
            increment_ms,
            remaining_ms: vec![base_ms; players],
            tournament,
            round_elapsed_ms: 0,
            round_limit_ms,
            timed_out: None,
        })
    }

    /// Deduct `elapsed_ms` from the player on the clock; zero time flags timeout.
    pub fn tick(&mut self, active: usize, elapsed_ms: i64) -> Option<TimeoutCertificate> {
        if let Some(t) = self.timed_out {
            let _ = t;
            return None;
        }
        self.round_elapsed_ms += elapsed_ms.max(0);
        let remaining = self.remaining_ms.get_mut(active)?;
        *remaining -= elapsed_ms.max(0);
        if *remaining <= 0 {
            *remaining = 0;
            self.timed_out = Some(active);
            let winner = (active + 1) % self.remaining_ms.len();
            let at = now_ms();
            let mut cert = TimeoutCertificate {
                game_id: format!("game-clock-{at}"),
                loser: active,
                winner,
                elapsed_ms: self.round_elapsed_ms,
                remaining_ms: self.remaining_ms.clone(),
                at_ms: at,
                sha256: String::new(),
            };
            cert.sha256 = sha256_hex(certificate_payload(&cert).as_bytes());
            return Some(cert);
        }
        if self.tournament {
            if let Some(limit) = self.round_limit_ms {
                if self.round_elapsed_ms >= limit {
                    self.timed_out = Some(active);
                    let at = now_ms();
                    let mut cert = TimeoutCertificate {
                        game_id: format!("game-clock-{at}"),
                        loser: active,
                        winner: (active + 1) % self.remaining_ms.len(),
                        elapsed_ms: self.round_elapsed_ms,
                        remaining_ms: self.remaining_ms.clone(),
                        at_ms: at,
                        sha256: String::new(),
                    };
                    cert.sha256 = sha256_hex(certificate_payload(&cert).as_bytes());
                    return Some(cert);
                }
            }
        }
        None
    }

    pub fn certificate(&self, game_id: &str, loser: usize) -> TimeoutCertificate {
        let remaining = self.remaining_ms.clone();
        let mut cert = TimeoutCertificate {
            game_id: game_id.to_string(),
            loser,
            winner: (loser + 1) % remaining.len(),
            elapsed_ms: self.round_elapsed_ms,
            remaining_ms: remaining,
            at_ms: now_ms(),
            sha256: String::new(),
        };
        cert.sha256 = sha256_hex(certificate_payload(&cert).as_bytes());
        cert
    }
}

pub fn certificate_payload(c: &TimeoutCertificate) -> String {
    format!(
        "p45-timeout|{}|loser={}|winner={}|elapsed={}|at={}|remaining={:?}",
        c.game_id, c.loser, c.winner, c.elapsed_ms, c.at_ms, c.remaining_ms
    )
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex::encode(h.finalize())
}

// ---------------------------------------------------------------------------
// WASM/JS bridge (pure Rust cdylib, no Node runtime)
// ---------------------------------------------------------------------------

/// One JS-facing API (`ironsmith_api`) over JSON ops: compile / compile_card /
/// deck_parse / legality / catalogue / new_game / legal_actions / apply_action.
pub fn wasm_dispatch(op: &str, payload: &str) -> String {
    let result: Result<Value> = (|| {
        match op {
            "compile_oracle" => {
                let v: Value = serde_json::from_str(payload).unwrap_or_else(|_| json!({}));
                let text = v["oracle_text"].as_str().unwrap_or("");
                let abilities = compile_oracle(text)?;
                Ok(json!({"op": op, "abilities": abilities}))
            }
            "compile_card" => {
                let spec: CustomCardSpec = serde_json::from_str(payload)
                    .map_err(|e| anyhow!("bad_card: {e}"))?;
                let def = compile_custom_card(spec)?;
                Ok(json!({"op": op, "card": def}))
            }
            "deck_parse" => {
                let v: Value = serde_json::from_str(payload).unwrap_or_else(|_| json!({}));
                let text = v["text"].as_str().unwrap_or("");
                let deck = parse_decklist(text)?;
                Ok(json!({"op": op, "deck": deck, "total": deck.total()}))
            }
            "legality" => {
                let v: Value = serde_json::from_str(payload)?;
                let text = v["text"].as_str().unwrap_or("");
                let format = v["format"].as_str().unwrap_or("standard");
                let deck = parse_decklist(text)?;
                Ok(json!({"op": op, "report": check_legality(&deck, format)}))
            }
            "new_game" => {
                let v: Value = serde_json::from_str(payload).unwrap_or_else(|_| json!({}));
                let seed = v["seed"].as_u64().unwrap_or(45);
                let players: Vec<String> = v["players"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                    .unwrap_or_else(|| vec!["Player 1".into(), "Player 2".into()]);
                let game = new_game(seed, &players)?;
                Ok(json!({"op": op, "game": game}))
            }
            "legal_actions" => {
                let v: Value = serde_json::from_str(payload)?;
                let game: Game = serde_json::from_value(v["game"].clone())?;
                let player = v["player"].as_u64().unwrap_or(0) as usize;
                Ok(json!({"op": op, "actions": legal_actions(&game, player)}))
            }
            "apply_action" => {
                let v: Value = serde_json::from_str(payload)?;
                let mut game: Game = serde_json::from_value(v["game"].clone())?;
                let action: Action = serde_json::from_value(v["action"].clone())?;
                let events = apply_action(&mut game, action)?;
                Ok(json!({"op": op, "game": game, "events": events}))
            }
            "verify" => {
                let v: Value = serde_json::from_str(payload)?;
                let game: Game = serde_json::from_value(v["game"].clone())?;
                let (fresh, verified) = replay_and_verify(&game)?;
                Ok(json!({"op": op, "verified": verified, "state_hash": state_hash(&game), "replay_hash": state_hash(&fresh)}))
            }
            "version" => Ok(json!({"op": op, "version": APP_VERSION, "port": PORT_ID})),
            other => bail!("bad_op: unknown wasm op '{other}'"),
        }
    })();
    match result {
        Ok(v) => v.to_string(),
        Err(e) => json!({"error": format!("{e:#}")}).to_string(),
    }
}

#[cfg(target_arch = "wasm32")]
pub mod wasm_abi {
    use super::wasm_dispatch;
    use std::ffi::c_void;

    static mut LAST_LEN: usize = 0;

    #[no_mangle]
    pub extern "C" fn p45_alloc(len: usize) -> *mut u8 {
        let mut buf = Vec::<u8>::with_capacity(len);
        let ptr = buf.as_mut_ptr();
        std::mem::forget(buf);
        ptr
    }

    #[no_mangle]
    pub unsafe extern "C" fn p45_free(ptr: *mut u8, len: usize) {
        if !ptr.is_null() {
            let _ = Vec::from_raw_parts(ptr, 0, len);
        }
    }

    #[no_mangle]
    pub extern "C" fn p45_last_len() -> usize {
        unsafe { LAST_LEN }
    }

    #[no_mangle]
    pub unsafe extern "C" fn p45_call(op_ptr: *const u8, op_len: usize, payload_ptr: *const u8, payload_len: usize) -> *mut u8 {
        let op = String::from_utf8_lossy(std::slice::from_raw_parts(op_ptr, op_len)).to_string();
        let payload = String::from_utf8_lossy(std::slice::from_raw_parts(payload_ptr, payload_len)).to_string();
        let out = wasm_dispatch(&op, &payload).into_bytes();
        LAST_LEN = out.len();
        let boxed = out.into_boxed_slice();
        let len = boxed.len();
        let ptr = Box::into_raw(boxed) as *mut u8;
        std::ptr::write_bytes(ptr.add(len), 0, 0);
        ptr
    }

    #[no_mangle]
    pub extern "C" fn p45_probe(x: *mut c_void) -> *mut c_void {
        x
    }
}

#[cfg(test)]
mod tests;
