//! Original-faithful batch folder workflow (clean-room).
//!
//! Observed black-box from the packaged Java release (`28a88b1`):
//! - `application.properties` configures per-output thresholds and toggles.
//! - Collection CSVs are dropped into `input/`; results are written under
//!   `output/<commander>/<pct>_<hash>.txt`, `output/_average/<pct>_<label>_<hash>.txt`
//!   and `output/_cube/<pct>_<name>_<id>.txt`.
//!
//! No upstream code, markup or output body was inspected or copied; the body
//! text below is authored for this port and the naming layout follows the
//! rendered upstream README.

use crate::core::{
    card_content_hash, format_usd, CardEntry, ReverseHit, ReverseResult,
};
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct BatchConfig {
    pub normal_deck_threshold: f64,
    pub months_to_look_back: u32,
    pub skip_normal_deck_lookup: bool,
    pub max_lands: usize,
    pub average_deck_threshold: f64,
    pub search_unowned_commanders: bool,
    pub skip_cube_lookup: bool,
    pub cube_threshold: f64,
    pub popular_cube_follower_count: usize,
    pub own_all_lands: bool,
    pub min_cube_card_count: usize,
    pub disable_normal_decks: bool,
    pub disable_average_decks: bool,
    pub disable_cubes: bool,
}

impl Default for BatchConfig {
    /// Defaults observed in the packaged release `application.properties`.
    fn default() -> Self {
        BatchConfig {
            normal_deck_threshold: 80.0,
            months_to_look_back: 1,
            skip_normal_deck_lookup: false,
            max_lands: 60,
            average_deck_threshold: 80.0,
            search_unowned_commanders: false,
            skip_cube_lookup: false,
            cube_threshold: 80.0,
            popular_cube_follower_count: 10,
            own_all_lands: false,
            min_cube_card_count: 120,
            disable_normal_decks: true,
            disable_average_decks: false,
            disable_cubes: false,
        }
    }
}

fn parse_bool(key: &str, value: &str) -> Result<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" => Ok(true),
        "false" => Ok(false),
        other => bail!("property `{key}` must be true or false, got `{other}`"),
    }
}

fn parse_f64(key: &str, value: &str) -> Result<f64> {
    let parsed: f64 = value
        .trim()
        .parse()
        .with_context(|| format!("property `{key}` is not a number: `{value}`"))?;
    if !parsed.is_finite() || !(0.0..=100.0).contains(&parsed) {
        bail!("property `{key}` must be between 0 and 100, got `{value}`");
    }
    Ok(parsed)
}

fn parse_usize(key: &str, value: &str) -> Result<usize> {
    value
        .trim()
        .parse()
        .with_context(|| format!("property `{key}` is not a non-negative integer: `{value}`"))
}

fn parse_u32(key: &str, value: &str) -> Result<u32> {
    value
        .trim()
        .parse()
        .with_context(|| format!("property `{key}` is not a non-negative integer: `{value}`"))
}

/// Parse the observed `application.properties` key set. Unknown keys are
/// ignored (Spring would also ignore unrelated properties); malformed known
/// values are rejected with a named error.
pub fn parse_properties(text: &str) -> Result<BatchConfig> {
    let mut cfg = BatchConfig::default();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        match key {
            "config.normalDeckThreshold" => {
                cfg.normal_deck_threshold = parse_f64(key, value)?;
            }
            "config.monthsToLookBack" => {
                cfg.months_to_look_back = parse_u32(key, value)?;
            }
            "config.skipNormalDeckLookup" => {
                cfg.skip_normal_deck_lookup = parse_bool(key, value)?;
            }
            "config.maxLands" => {
                cfg.max_lands = parse_usize(key, value)?;
            }
            "config.averageDeckThreshold" => {
                cfg.average_deck_threshold = parse_f64(key, value)?;
            }
            "config.searchUnownedCommanders" => {
                cfg.search_unowned_commanders = parse_bool(key, value)?;
            }
            "config.skipCubeLookup" => {
                cfg.skip_cube_lookup = parse_bool(key, value)?;
            }
            "config.cubeThreshold" => {
                cfg.cube_threshold = parse_f64(key, value)?;
            }
            "config.popularCubeFollowerCount" => {
                cfg.popular_cube_follower_count = parse_usize(key, value)?;
            }
            "config.ownAllLands" => {
                cfg.own_all_lands = parse_bool(key, value)?;
            }
            "config.minCubeCardCount" => {
                cfg.min_cube_card_count = parse_usize(key, value)?;
            }
            "config.disableNormalDecks" => {
                cfg.disable_normal_decks = parse_bool(key, value)?;
            }
            "config.disableAverageDecks" => {
                cfg.disable_average_decks = parse_bool(key, value)?;
            }
            "config.disableCubes" => {
                cfg.disable_cubes = parse_bool(key, value)?;
            }
            _ => {}
        }
    }
    Ok(cfg)
}

pub fn config_json(cfg: &BatchConfig) -> Value {
    json!({
        "normalDeckThreshold": cfg.normal_deck_threshold,
        "monthsToLookBack": cfg.months_to_look_back,
        "skipNormalDeckLookup": cfg.skip_normal_deck_lookup,
        "maxLands": cfg.max_lands,
        "averageDeckThreshold": cfg.average_deck_threshold,
        "searchUnownedCommanders": cfg.search_unowned_commanders,
        "skipCubeLookup": cfg.skip_cube_lookup,
        "cubeThreshold": cfg.cube_threshold,
        "popularCubeFollowerCount": cfg.popular_cube_follower_count,
        "ownAllLands": cfg.own_all_lands,
        "minCubeCardCount": cfg.min_cube_card_count,
        "disableNormalDecks": cfg.disable_normal_decks,
        "disableAverageDecks": cfg.disable_average_decks,
        "disableCubes": cfg.disable_cubes
    })
}

/// Filesystem-safe path component (keeps readable commander/cube names while
/// refusing separators and control characters).
pub fn sanitize_component(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.trim().chars() {
        if ch.is_control() || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    let trimmed = out.trim().trim_matches('.').trim().to_string();
    if trimmed.is_empty() {
        "unnamed".to_string()
    } else {
        trimmed
    }
}

fn cost_text(total_usd: Option<&str>, priced: bool) -> String {
    match (total_usd, priced) {
        (Some(usd), true) => format!("${usd}"),
        _ => "unpriced".to_string(),
    }
}

fn hit_body(kind: &str, label: &str, sublabel: &str, hit: &ReverseHit) -> String {
    let mut out = String::new();
    out.push_str(&format!("{kind}: {}\n", hit.name));
    if sublabel != kind {
        out.push_str(&format!("{sublabel}: {label}\n"));
    }
    if let Some(vis) = &hit.visibility {
        out.push_str(&format!("Visibility: {vis}\n"));
    }
    out.push_str(&format!(
        "Owned: {:.1}% ({}/{} required non-basic cards)\n",
        hit.owned_pct, hit.owned_required, hit.required
    ));
    out.push_str(&format!("Missing: {}\n", hit.missing));
    out.push_str(&format!("Basics excluded: {}\n", hit.basics_excluded));
    out.push_str(&format!(
        "Cost: {}\n",
        cost_text(hit.total_usd.as_deref(), hit.priced)
    ));
    out.push_str(&format!(
        "Status: {}, {}\n",
        if hit.complete { "complete" } else { "incomplete" },
        if hit.priced { "priced" } else { "unpriced" }
    ));
    out.push_str(&format!("Hash: {}\n", hit.decklist_hash));
    out.push_str("Missing cards:\n");
    let mut any = false;
    for line in &hit.lines {
        if line.missing <= 0 {
            continue;
        }
        any = true;
        let cost = match line.cost_cents {
            Some(c) => format!("${}", format_usd(c)),
            None => "unpriced".to_string(),
        };
        let set = line
            .set_code
            .as_deref()
            .map(|s| format!(" [{s}]"))
            .unwrap_or_default();
        out.push_str(&format!(
            "  {}x {}{} ({})\n",
            line.missing, line.name, set, cost
        ));
    }
    if !any {
        out.push_str("  (none)\n");
    }
    if !hit.unpriced.is_empty() {
        out.push_str(&format!("Unpriced cards: {}\n", hit.unpriced.join(", ")));
    }
    out
}

fn average_body(avg: &crate::core::AverageHit, hash: &str) -> String {
    let mut out = String::new();
    out.push_str(&format!("Average deck: {}\n", avg.commander));
    out.push_str(&format!("Commander: {}\n", avg.commander));
    out.push_str(&format!("Decks: {}\n", avg.deck_count));
    out.push_str(&format!(
        "Owned: {:.1}% ({}/{} required non-basic cards)\n",
        avg.owned_pct, avg.owned_required, avg.required
    ));
    out.push_str(&format!("Missing: {}\n", avg.missing));
    out.push_str(&format!("Basics excluded: {}\n", avg.basics_excluded));
    out.push_str(&format!(
        "Cost: {}\n",
        cost_text(avg.total_usd.as_deref(), avg.priced)
    ));
    out.push_str(&format!(
        "Status: {}, {}\n",
        if avg.complete { "complete" } else { "incomplete" },
        if avg.priced { "priced" } else { "unpriced" }
    ));
    out.push_str(&format!("Hash: {hash}\n"));
    out.push_str("Cards:\n");
    for card in &avg.cards {
        out.push_str(&format!(
            "  {}x {} (in {} of {} decks, {:.1}%)\n",
            card.qty, card.name, card.decks_present, avg.deck_count, card.inclusion_pct
        ));
    }
    if !avg.unpriced.is_empty() {
        out.push_str(&format!("Unpriced cards: {}\n", avg.unpriced.join(", ")));
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct BatchOutput {
    pub kind: String,
    pub group: String,
    pub relative_path: String,
    pub owned_pct: f64,
    pub content: String,
}

/// Plan output files from a reverse result using the original per-output
/// thresholds. `minCubeCardCount` filters candidate cubes; when it is met the
/// cube still needs to reach `cubeThreshold`.
pub fn plan_batch(result: &ReverseResult, cfg: &BatchConfig) -> Vec<BatchOutput> {
    let mut out = Vec::new();
    if !cfg.disable_normal_decks {
        for hit in &result.decks {
            if hit.owned_pct < cfg.normal_deck_threshold {
                continue;
            }
            if hit.basics_excluded as usize > cfg.max_lands {
                continue;
            }
            let group = hit
                .commander
                .clone()
                .unwrap_or_else(|| "(no commander)".to_string());
            let dir = sanitize_component(&group);
            let file = format!("{:.1}_{}.txt", hit.owned_pct, hit.decklist_hash);
            out.push(BatchOutput {
                kind: "deck".to_string(),
                group: group.clone(),
                relative_path: format!("{dir}/{file}"),
                owned_pct: hit.owned_pct,
                content: hit_body("Deck", &group, "Commander", hit),
            });
        }
    }
    if !cfg.disable_average_decks {
        for avg in &result.averages {
            if avg.owned_pct < cfg.average_deck_threshold {
                continue;
            }
            let cards: Vec<CardEntry> = avg
                .cards
                .iter()
                .map(|c| CardEntry {
                    name: c.name.clone(),
                    qty: c.qty,
                })
                .collect();
            let hash = card_content_hash(&cards);
            let file = format!(
                "{:.1}_{}_{}.txt",
                avg.owned_pct,
                sanitize_component(&avg.commander),
                hash
            );
            out.push(BatchOutput {
                kind: "average".to_string(),
                group: avg.commander.clone(),
                relative_path: format!("_average/{file}"),
                owned_pct: avg.owned_pct,
                content: average_body(avg, &hash),
            });
        }
    }
    if !cfg.disable_cubes {
        for hit in &result.cubes {
            if (hit.cards_total as usize) < cfg.min_cube_card_count {
                continue;
            }
            if hit.owned_pct < cfg.cube_threshold {
                continue;
            }
            let file = format!(
                "{:.1}_{}_{}.txt",
                hit.owned_pct,
                sanitize_component(&hit.name),
                sanitize_component(&hit.id)
            );
            out.push(BatchOutput {
                kind: "cube".to_string(),
                group: hit.name.clone(),
                relative_path: format!("_cube/{file}"),
                owned_pct: hit.owned_pct,
                content: hit_body("Cube", &hit.name, "Cube", hit),
            });
        }
    }
    out
}

/// Write planned outputs under `output_dir`, creating commander, `_average`
/// and `_cube` folders. Returns absolute/joined paths actually written.
pub fn write_batch(output_dir: &Path, planned: &[BatchOutput]) -> Result<Vec<PathBuf>> {
    let mut written = Vec::new();
    for item in planned {
        let path = output_dir.join(&item.relative_path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("create output dir {}", parent.display()))?;
        }
        fs::write(&path, item.content.as_bytes())
            .with_context(|| format!("write {}", path.display()))?;
        written.push(path);
    }
    Ok(written)
}
