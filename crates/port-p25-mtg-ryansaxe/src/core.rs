//! P25 — clean-room mtg-ryansaxe behavior core.
//!
//! Pure deterministic logic: expansion/card normalization, feature extraction,
//! 17Lands-shaped CSV parsing and importance weighting, simple-bot draft
//! recommendation and simulation, deckbuilder helper/evaluation, offline
//! deterministic training and chart rendering. No network and no Python/TF.

use anyhow::{bail, Result};
use csv::{ReaderBuilder, WriterBuilder};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const EXPANSION_SCHEMA: &str = "port-p25-mtg-ryansaxe.expansion.v1";
pub const DRAFT_MODEL_SCHEMA: &str = "port-p25-mtg-ryansaxe.draft_model.v1";
pub const BUILDER_MODEL_SCHEMA: &str = "port-p25-mtg-ryansaxe.builder_model.v1";
pub const ATTRIBUTION: &str = "Clean-room behavior port of RyanSaxe/mtg for port-p25-mtg-ryansaxe. Embedded fixtures are synthetic authored test data (NOT 17Lands data) and no upstream code, weights or data are copied.";
pub const BASIC_NAMES: [&str; 5] = ["plains", "island", "swamp", "mountain", "forest"];
pub const COLOR_ORDER: [&str; 5] = ["W", "U", "B", "R", "G"];
pub const SOURCE_PERMISSIONS: &[(&str, &str)] = &[
    ("fixture", "embedded"),
    ("user_import", "permitted"),
    ("17lands_api", "disabled"),
    ("17lands_scrape", "disabled"),
];

// ---------------------------------------------------------------------------
// Fixture / dataset structs
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CardFace {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub mana_cost: String,
    #[serde(default)]
    pub type_line: String,
    #[serde(default)]
    pub oracle_text: String,
    #[serde(default)]
    pub colors: Vec<String>,
    #[serde(default)]
    pub power: Option<String>,
    #[serde(default)]
    pub toughness: Option<String>,
    #[serde(default)]
    pub flavor_text: Option<String>,
}

fn normal_layout() -> String {
    "normal".to_string()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RawCard {
    pub name: String,
    #[serde(default)]
    pub mana_cost: String,
    #[serde(default)]
    pub cmc: f64,
    #[serde(default)]
    pub colors: Vec<String>,
    #[serde(default)]
    pub type_line: String,
    #[serde(default)]
    pub rarity: String,
    #[serde(default)]
    pub oracle_text: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub power: Option<String>,
    #[serde(default)]
    pub toughness: Option<String>,
    #[serde(default = "normal_layout")]
    pub layout: String,
    #[serde(default)]
    pub produced_mana: Vec<String>,
    #[serde(default)]
    pub arena_id: Option<i64>,
    #[serde(default)]
    pub card_faces: Option<Vec<CardFace>>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Rating {
    pub name: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub gih_wr: f64,
    #[serde(default)]
    pub alsa: f64,
    #[serde(default)]
    pub iwd: f64,
    #[serde(default)]
    pub game_count: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PickRec {
    pub draft_id: String,
    pub pack_number: i64,
    pub pick_number: i64,
    #[serde(default)]
    pub offered: Vec<String>,
    pub picked: String,
    #[serde(default)]
    pub pool: Vec<String>,
    #[serde(default)]
    pub won: f64,
    #[serde(default)]
    pub rank: String,
    #[serde(default)]
    pub user_win_rate_bucket: Option<f64>,
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub importance: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CardCount {
    pub name: String,
    pub count: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeckRec {
    pub draft_id: String,
    #[serde(default)]
    pub deck: Vec<CardCount>,
    #[serde(default)]
    pub sideboard: Vec<CardCount>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExpansionFixture {
    pub schema: String,
    pub expansion: String,
    #[serde(default)]
    pub attribution: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub cards: Vec<RawCard>,
    #[serde(default)]
    pub ratings: Vec<Rating>,
    #[serde(default)]
    pub picks: Vec<PickRec>,
    #[serde(default)]
    pub decks: Vec<DeckRec>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CardRec {
    pub name: String,
    pub display_name: String,
    pub mana_cost: String,
    pub cmc: f64,
    pub colors: Vec<String>,
    pub type_line: String,
    pub rarity: String,
    pub oracle_text: String,
    pub keywords: Vec<String>,
    pub power: Option<String>,
    pub toughness: Option<String>,
    pub layout: String,
    pub produced_mana: Vec<String>,
    pub arena_id: Option<i64>,
    pub idx: i64,
    pub basic_land_search: bool,
    pub flip: f64,
    pub splash_colors: Vec<String>,
}

pub fn canonical_name(name: &str) -> String {
    name.split("//")
        .next()
        .unwrap_or(name)
        .trim()
        .to_lowercase()
}

pub fn is_basic_name(name: &str) -> bool {
    BASIC_NAMES.contains(&name)
}

pub fn parse_stat_value(value: &Option<String>) -> f64 {
    match value {
        None => 0.0,
        Some(raw) => {
            let text = raw.trim();
            if text == "*" || text == "1+*" || text == "*+1" || text == "?" {
                -1.0
            } else {
                text.parse::<f64>().unwrap_or(-1.0)
            }
        }
    }
}

pub fn normalize_card(raw: &RawCard) -> Result<CardRec> {
    let name = canonical_name(&raw.name);
    if name.is_empty() {
        bail!("bad_query: card with empty name");
    }
    let mut merged = raw.clone();
    if let Some(faces) = &raw.card_faces {
        if !faces.is_empty() {
            let mut type_line = faces[0].type_line.clone();
            let mut oracle_text = faces[0].oracle_text.clone();
            let mut flavor_text = faces[0].flavor_text.clone().unwrap_or_default();
            let mut power = faces[0].power.clone();
            let mut toughness = faces[0].toughness.clone();
            let mut colors: BTreeSet<String> = faces[0].colors.iter().cloned().collect();
            for face in faces.iter().skip(1) {
                if !face.type_line.is_empty() {
                    if type_line.is_empty() {
                        type_line = face.type_line.clone();
                    } else {
                        type_line.push_str("\n//\n");
                        type_line.push_str(&face.type_line);
                    }
                }
                if !face.oracle_text.is_empty() {
                    if oracle_text.is_empty() {
                        oracle_text = face.oracle_text.clone();
                    } else {
                        oracle_text.push_str("\n//\n");
                        oracle_text.push_str(&face.oracle_text);
                    }
                }
                if let Some(flavor) = &face.flavor_text {
                    if !flavor.is_empty() {
                        if flavor_text.is_empty() {
                            flavor_text = flavor.clone();
                        } else {
                            flavor_text.push_str("\n//\n");
                            flavor_text.push_str(flavor);
                        }
                    }
                }
                if power.is_none() {
                    power = face.power.clone();
                }
                if toughness.is_none() {
                    toughness = face.toughness.clone();
                }
                for color in &face.colors {
                    colors.insert(color.clone());
                }
            }
            if merged.type_line.is_empty() {
                merged.type_line = type_line;
            }
            if merged.oracle_text.is_empty() {
                merged.oracle_text = oracle_text;
            }
            if merged.power.is_none() {
                merged.power = power;
            }
            if merged.toughness.is_none() {
                merged.toughness = toughness;
            }
            if merged.colors.is_empty() {
                merged.colors = colors.into_iter().collect();
            }
        }
    }

    let oracle_lower = merged.oracle_text.to_lowercase();
    let basic_land_search =
        oracle_lower.contains("search your library") && oracle_lower.contains("basic land");
    let flip = if merged.layout == "normal" { 0.0 } else { 1.0 };
    let color_set: BTreeSet<String> = merged.colors.iter().cloned().collect();
    let mut splash_colors: Vec<String> = merged
        .produced_mana
        .iter()
        .filter(|c| c.as_str() != "C" && !color_set.contains(*c))
        .cloned()
        .collect();
    splash_colors.sort();
    splash_colors.dedup();

    Ok(CardRec {
        name,
        display_name: raw.name.clone(),
        mana_cost: merged.mana_cost,
        cmc: merged.cmc,
        colors: merged.colors,
        type_line: merged.type_line,
        rarity: merged.rarity.to_lowercase(),
        oracle_text: merged.oracle_text,
        keywords: merged.keywords,
        power: merged.power,
        toughness: merged.toughness,
        layout: merged.layout,
        produced_mana: merged.produced_mana,
        arena_id: merged.arena_id,
        idx: 0,
        basic_land_search,
        flip,
        splash_colors,
    })
}

pub fn normalize_cards(raw_cards: &[RawCard]) -> Result<Vec<CardRec>> {
    if raw_cards.is_empty() {
        bail!("bad_query: expansion has no cards");
    }
    let mut recs = Vec::new();
    let mut seen = BTreeSet::new();
    for raw in raw_cards {
        let rec = normalize_card(raw)?;
        if !seen.insert(rec.name.clone()) {
            bail!("bad_query: duplicate card `{}`", rec.name);
        }
        recs.push(rec);
    }
    let mut ordered = Vec::new();
    for basic in BASIC_NAMES {
        if let Some(pos) = recs.iter().position(|c| c.name == basic) {
            ordered.push(recs.remove(pos));
        }
    }
    recs.sort_by(|a, b| a.name.cmp(&b.name));
    ordered.extend(recs);
    for (idx, card) in ordered.iter_mut().enumerate() {
        card.idx = idx as i64;
    }
    Ok(ordered)
}

pub fn parse_expansion(raw: &str) -> Result<ExpansionFixture> {
    let fixture: ExpansionFixture =
        serde_json::from_str(raw).map_err(|e| anyhow::anyhow!("bad_query: invalid expansion JSON: {e}"))?;
    if fixture.schema != EXPANSION_SCHEMA {
        bail!(
            "bad_query: expected schema `{EXPANSION_SCHEMA}`, got `{}`",
            fixture.schema
        );
    }
    if fixture.expansion.trim().is_empty() {
        bail!("bad_query: expansion code is required");
    }
    if fixture.cards.is_empty() {
        bail!("bad_query: expansion cards are required");
    }
    let _ = normalize_cards(&fixture.cards)?;
    let mut rating_seen = BTreeSet::new();
    for rating in &fixture.ratings {
        if !rating.gih_wr.is_finite()
            || !rating.alsa.is_finite()
            || !rating.iwd.is_finite()
            || rating.game_count < 0
        {
            bail!("bad_query: invalid rating values for `{}`", rating.name);
        }
        if !rating_seen.insert((canonical_name(&rating.name), rating.color.to_uppercase())) {
            bail!(
                "bad_query: duplicate rating row for `{}`/`{}`",
                rating.name,
                rating.color
            );
        }
    }
    for pick in &fixture.picks {
        if pick.draft_id.trim().is_empty() || pick.picked.trim().is_empty() {
            bail!("bad_query: pick rows need draft_id and picked card");
        }
        if pick.offered.is_empty() {
            bail!("bad_query: pick row without offered cards");
        }
    }
    Ok(fixture)
}

// ---------------------------------------------------------------------------
// Feature extraction
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize)]
pub struct FeatureRow {
    pub name: String,
    pub idx: i64,
    pub values: Vec<f64>,
    pub is_bias: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct FeatureSet {
    pub columns: Vec<String>,
    pub rows: Vec<FeatureRow>,
}

impl FeatureSet {
    pub fn to_json(&self) -> Value {
        let rows: Vec<Value> = self
            .rows
            .iter()
            .map(|row| {
                json!({
                    "name": row.name,
                    "idx": row.idx,
                    "is_bias": row.is_bias,
                    "values": row.values,
                })
            })
            .collect();
        json!({
            "object": "features",
            "columns": self.columns,
            "dim": self.columns.len(),
            "count": self.rows.len(),
            "rows": rows,
        })
    }

    pub fn to_csv(&self) -> Result<String> {
        let mut writer = WriterBuilder::new().from_writer(Vec::new());
        let mut header = vec!["idx".to_string(), "name".to_string()];
        header.extend(self.columns.iter().cloned());
        writer.write_record(&header)?;
        for row in &self.rows {
            let mut record = vec![row.idx.to_string(), row.name.clone()];
            record.extend(row.values.iter().map(|v| format!("{v:.6}")));
            writer.write_record(&record)?;
        }
        let bytes = writer
            .into_inner()
            .map_err(|e| anyhow::anyhow!("bad_query: csv write failed: {e}"))?;
        Ok(String::from_utf8(bytes)?)
    }

    #[allow(dead_code)]
    pub fn value(&self, name: &str, column: &str) -> Option<f64> {
        let col_idx = self.columns.iter().position(|c| c == column)?;
        let target = if name == "bias" {
            "bias".to_string()
        } else {
            canonical_name(name)
        };
        let row = self.rows.iter().find(|r| r.name == target)?;
        row.values.get(col_idx).copied()
    }
}

fn expansion_extra_types(expansion: &str) -> Vec<&'static str> {
    match expansion.trim().to_ascii_lowercase().as_str() {
        "vow" => vec!["human", "zombie", "wolf", "werewolf", "spirit", "aura"],
        "snc" | "dmu" => vec!["citizen"],
        _ => Vec::new(),
    }
}

pub fn build_features(cards: &[CardRec], ratings: &[Rating], expansion: &str) -> FeatureSet {
    let rating_map: BTreeMap<(String, String), &Rating> = ratings
        .iter()
        .map(|r| {
            (
                (canonical_name(&r.name), r.color.trim().to_uppercase()),
                r,
            )
        })
        .collect();
    let mut suffix_set = BTreeSet::new();
    for r in ratings {
        let c = r.color.trim().to_uppercase();
        if !c.is_empty() {
            suffix_set.insert(c);
        }
    }
    let mut suffixes = vec![String::new()];
    suffixes.extend(suffix_set.into_iter());

    let mut columns = Vec::new();
    for metric in ["gih_wr", "alsa", "iwd", "game_count"] {
        for suffix in &suffixes {
            if suffix.is_empty() {
                columns.push(metric.to_string());
            } else {
                columns.push(format!("{metric}_{}", suffix.to_lowercase()));
            }
        }
    }
    columns.extend(
        ["power", "toughness", "basic_land_search", "flip", "cmc"]
            .iter()
            .map(|s| s.to_string()),
    );

    let mut keyword_cols = BTreeSet::new();
    for card in cards {
        for kw in &card.keywords {
            keyword_cols.insert(kw.to_lowercase());
        }
    }
    for kw in &keyword_cols {
        columns.push(kw.clone());
    }
    for color in COLOR_ORDER {
        columns.push(format!("{} pips", color.to_lowercase()));
        columns.push(format!("produces {}", color.to_lowercase()));
    }
    let mut types: Vec<String> = vec![
        "instant",
        "sorcery",
        "creature",
        "planeswalker",
        "artifact",
        "enchantment",
        "land",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();
    types.extend(expansion_extra_types(expansion).into_iter().map(str::to_string));
    for t in &types {
        columns.push(t.to_lowercase());
    }
    let rarity_set: BTreeSet<String> = cards
        .iter()
        .map(|c| c.rarity.to_lowercase())
        .filter(|r| !r.is_empty())
        .collect();
    for rarity in &rarity_set {
        columns.push(rarity.clone());
    }
    columns.push("produces c".to_string());
    columns.push("bias".to_string());

    let mut rows = Vec::new();
    for card in cards {
        let mut map: BTreeMap<String, f64> = BTreeMap::new();
        let key_name = card.name.clone();
        for metric in ["gih_wr", "alsa", "iwd", "game_count"] {
            for suffix in &suffixes {
                let column = if suffix.is_empty() {
                    metric.to_string()
                } else {
                    format!("{metric}_{}", suffix.to_lowercase())
                };
                let value = rating_map
                    .get(&(key_name.clone(), suffix.clone()))
                    .map(|r| match metric {
                        "game_count" => r.game_count as f64,
                        "gih_wr" => r.gih_wr,
                        "alsa" => r.alsa,
                        _ => r.iwd,
                    })
                    .unwrap_or(0.0);
                map.insert(column, value);
            }
        }
        map.insert("power".into(), parse_stat_value(&card.power));
        map.insert("toughness".into(), parse_stat_value(&card.toughness));
        map.insert(
            "basic_land_search".into(),
            if card.basic_land_search { 1.0 } else { 0.0 },
        );
        map.insert("flip".into(), card.flip);
        map.insert("cmc".into(), card.cmc);
        let card_keywords: BTreeSet<String> =
            card.keywords.iter().map(|k| k.to_lowercase()).collect();
        for kw in &keyword_cols {
            map.insert(
                kw.clone(),
                if card_keywords.contains(kw) { 1.0 } else { 0.0 },
            );
        }
        for color in COLOR_ORDER {
            let ch = color.chars().next().unwrap();
            let pips = card.mana_cost.matches(ch).count() as f64;
            map.insert(format!("{} pips", color.to_lowercase()), pips);
            map.insert(
                format!("produces {}", color.to_lowercase()),
                if card.produced_mana.iter().any(|p| p == color) {
                    1.0
                } else {
                    0.0
                },
            );
        }
        let type_lower = card.type_line.to_lowercase();
        for t in &types {
            map.insert(
                t.to_lowercase(),
                if type_lower.contains(t) { 1.0 } else { 0.0 },
            );
        }
        for rarity in &rarity_set {
            map.insert(
                rarity.clone(),
                if card.rarity.to_lowercase() == *rarity {
                    1.0
                } else {
                    0.0
                },
            );
        }
        map.insert(
            "produces c".into(),
            if card.produced_mana.iter().any(|p| p == "C") {
                1.0
            } else {
                0.0
            },
        );
        map.insert("bias".into(), 1.0);
        let values: Vec<f64> = columns
            .iter()
            .map(|c| map.get(c).copied().unwrap_or(0.0))
            .collect();
        rows.push(FeatureRow {
            name: card.name.clone(),
            idx: card.idx,
            values,
            is_bias: false,
        });
    }

    // 0-1 normalize columns representing counts (upstream `*_count` columns).
    let count_cols: Vec<usize> = columns
        .iter()
        .enumerate()
        .filter(|(_, c)| c.contains("_count"))
        .map(|(i, _)| i)
        .collect();
    for col in count_cols {
        let max = rows
            .iter()
            .map(|r| r.values[col])
            .fold(0.0_f64, f64::max);
        if max > 0.0 {
            for row in rows.iter_mut() {
                row.values[col] /= max;
            }
        }
    }

    let max_idx = cards.iter().map(|c| c.idx).max().unwrap_or(-1);
    let bias_col = columns.iter().position(|c| c == "bias").unwrap_or(0);
    let mut bias_values = vec![0.0; columns.len()];
    bias_values[bias_col] = 1.0;
    rows.push(FeatureRow {
        name: "bias".to_string(),
        idx: max_idx + 1,
        values: bias_values,
        is_bias: true,
    });

    FeatureSet { columns, rows }
}

// ---------------------------------------------------------------------------
// Importance weighting / dates / schedule
// ---------------------------------------------------------------------------

pub fn parse_date_days(raw: &str) -> Option<i64> {
    let text = raw.trim();
    if text.len() < 10 {
        return None;
    }
    let date = &text[..10];
    let parts: Vec<&str> = date.split('-').collect();
    if parts.len() != 3 {
        return None;
    }
    let y: i64 = parts[0].parse().ok()?;
    let m: i64 = parts[1].parse().ok()?;
    let d: i64 = parts[2].parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // Howard Hinnant days-from-civil.
    let y_adj = if m <= 2 { y - 1 } else { y };
    let era = if y_adj >= 0 { y_adj } else { y_adj - 399 } / 400;
    let yoe = y_adj - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146097 + doe - 719468)
}

pub fn importance_weight(
    rank: &str,
    win_rate: Option<f64>,
    won: f64,
    date_days: i64,
    last_date_days: i64,
    position: Option<i64>,
    max_position: Option<i64>,
) -> f64 {
    let rank_addition = match rank.trim().to_lowercase().as_str() {
        "bronze" => 0.01,
        "silver" => 0.1,
        "gold" => 0.25,
        "platinum" => 0.5,
        "diamond" => 0.75,
        "mythic" => 1.0,
        _ => 0.5,
    };
    let wr = win_rate.unwrap_or(0.5).clamp(0.0, 1.0);
    let scaled_win_rate = wr
        .powf(2.0 - rank_addition)
        .clamp(0.1, 1.0);
    let n_weeks = ((last_date_days - date_days) / 7).max(0);
    let position_scale = match (position, max_position) {
        (Some(pos), Some(max_pos)) => {
            let pack_size = (max_pos as f64 + 1.0) / 3.0;
            let pick_num = ((pos as f64) % pack_size) + 1.0;
            let alpha = std::f64::consts::E / 5.0;
            (pick_num.ln() + 1.0) / pick_num.powf(alpha)
        }
        _ => 1.0,
    };
    position_scale
        * scaled_win_rate
        * won.clamp(0.5, 1.0)
        * 0.9_f64.powi(n_weeks as i32)
}

pub fn custom_schedule(d_model: f64, warmup_steps: f64, step: f64) -> f64 {
    let arg1 = step.powf(-0.5);
    let arg2 = step * warmup_steps.powf(-1.5);
    d_model.powf(-0.5) * arg1.min(arg2)
}

// ---------------------------------------------------------------------------
// Deterministic RNG / packs / draft bot
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Rng {
    state: u64,
}

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng {
            state: seed ^ 0x9E37_79B9_7F4A_7C15,
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn next_f64(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64) / ((1u64 << 53) as f64)
    }

    pub fn range(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next_u64() % n as u64) as usize
        }
    }

    pub fn sample_indices(&mut self, n: usize, k: usize) -> Vec<usize> {
        let mut pool: Vec<usize> = (0..n).collect();
        let k = k.min(n);
        for i in 0..k {
            let j = i + self.range(n - i);
            pool.swap(i, j);
        }
        pool.truncate(k);
        pool
    }
}

fn round6(v: f64) -> f64 {
    (v * 1_000_000.0).round() / 1_000_000.0
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct DraftModel {
    pub schema: String,
    pub kind: String,
    pub weights: BTreeMap<String, f64>,
    pub color_weight: f64,
    pub cmc_penalty: f64,
    #[serde(default)]
    pub metadata: Value,
    #[serde(default)]
    pub metrics: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct BuilderModel {
    pub schema: String,
    pub kind: String,
    pub weights: BTreeMap<String, f64>,
    pub cmc_lambda: f64,
    pub basic_lambda: f64,
    #[serde(default)]
    pub metadata: Value,
    #[serde(default)]
    pub metrics: Value,
}

#[derive(Clone, Debug)]
pub struct DrafterTrainOpts {
    pub epochs: usize,
    pub batch_size: usize,
    pub train_p: f64,
    pub emb_dim: usize,
    pub num_encoder_heads: usize,
    pub num_decoder_heads: usize,
    pub pointwise_ffn_width: usize,
    pub num_encoder_layers: usize,
    pub num_decoder_layers: usize,
    pub emb_dropout: f64,
    pub transformer_dropout: f64,
    pub lr_warmup: f64,
    pub emb_margin: f64,
    pub emb_lambda: f64,
    pub rare_lambda: f64,
    pub cmc_lambda: f64,
    pub seed: u64,
}

impl Default for DrafterTrainOpts {
    fn default() -> Self {
        DrafterTrainOpts {
            epochs: 1,
            batch_size: 32,
            train_p: 1.0,
            emb_dim: 128,
            num_encoder_heads: 8,
            num_decoder_heads: 8,
            pointwise_ffn_width: 512,
            num_encoder_layers: 2,
            num_decoder_layers: 2,
            emb_dropout: 0.0,
            transformer_dropout: 0.1,
            lr_warmup: 2000.0,
            emb_margin: 1.0,
            emb_lambda: 0.5,
            rare_lambda: 10.0,
            cmc_lambda: 0.1,
            seed: 42,
        }
    }
}

#[derive(Clone, Debug)]
pub struct BuilderTrainOpts {
    pub epochs: usize,
    pub batch_size: usize,
    pub train_p: f64,
    pub emb_dim: usize,
    pub dropout: f64,
    pub lr_warmup: f64,
    pub cmc_lambda: f64,
    pub seed: u64,
}

impl Default for BuilderTrainOpts {
    fn default() -> Self {
        BuilderTrainOpts {
            epochs: 1,
            batch_size: 32,
            train_p: 1.0,
            emb_dim: 128,
            dropout: 0.2,
            lr_warmup: 4000.0,
            cmc_lambda: 0.1,
            seed: 42,
        }
    }
}

fn default_rating_map(ratings: &[Rating]) -> BTreeMap<String, &Rating> {
    ratings
        .iter()
        .filter(|r| r.color.trim().is_empty())
        .map(|r| (canonical_name(&r.name), r))
        .collect()
}

pub fn default_draft_model(cards: &[CardRec], ratings: &[Rating]) -> DraftModel {
    let defaults = default_rating_map(ratings);
    let mut weights = BTreeMap::new();
    for card in cards {
        if is_basic_name(&card.name) {
            continue;
        }
        let mut weight = if let Some(r) = defaults.get(&card.name) {
            r.gih_wr + 0.5 * r.iwd - 0.004 * r.alsa - 0.006 * card.cmc
        } else {
            0.5 - 0.006 * card.cmc
        };
        if card.rarity == "rare" || card.rarity == "mythic" {
            weight -= 0.01;
        }
        weights.insert(card.name.clone(), weight);
    }
    DraftModel {
        schema: DRAFT_MODEL_SCHEMA.to_string(),
        kind: "drafter".to_string(),
        weights,
        color_weight: 0.08,
        cmc_penalty: 0.02,
        metadata: json!({"seed": 42, "source": "derived-from-ratings"}),
        metrics: json!({}),
    }
}

pub fn default_builder_model(cards: &[CardRec], ratings: &[Rating]) -> BuilderModel {
    let defaults = default_rating_map(ratings);
    let mut weights = BTreeMap::new();
    for card in cards {
        if is_basic_name(&card.name) {
            continue;
        }
        let weight = if let Some(r) = defaults.get(&card.name) {
            r.gih_wr + 0.5 * r.iwd - 0.004 * r.alsa - 0.006 * card.cmc
        } else {
            0.5 - 0.006 * card.cmc
        };
        weights.insert(card.name.clone(), weight);
    }
    BuilderModel {
        schema: BUILDER_MODEL_SCHEMA.to_string(),
        kind: "builder".to_string(),
        weights,
        cmc_lambda: 0.1,
        basic_lambda: 1.0,
        metadata: json!({"seed": 42, "source": "derived-from-ratings"}),
        metrics: json!({}),
    }
}

fn card_map(cards: &[CardRec]) -> BTreeMap<String, CardRec> {
    cards.iter().map(|c| (c.name.clone(), c.clone())).collect()
}

fn pool_color_fractions(
    cards: &BTreeMap<String, CardRec>,
    pool: &[String],
) -> BTreeMap<String, f64> {
    let mut counts: BTreeMap<String, f64> = BTreeMap::new();
    for name in pool {
        if let Some(card) = cards.get(&canonical_name(name)) {
            for color in &card.colors {
                *counts.entry(color.clone()).or_insert(0.0) += 1.0;
            }
        }
    }
    let total = pool.len().max(1) as f64;
    counts
        .into_iter()
        .map(|(k, v)| (k, v / total))
        .collect()
}

fn overlap_for(card: Option<&CardRec>, pool_colors: &BTreeMap<String, f64>) -> f64 {
    match card {
        None => 0.0,
        Some(c) => c
            .colors
            .iter()
            .map(|col| pool_colors.get(col).copied().unwrap_or(0.0))
            .sum(),
    }
}

pub fn score_offer(
    model: &DraftModel,
    cards: &BTreeMap<String, CardRec>,
    name: &str,
    pool_colors: &BTreeMap<String, f64>,
) -> f64 {
    let key = canonical_name(name);
    let base = model.weights.get(&key).copied().unwrap_or(0.0);
    let card = cards.get(&key);
    let overlap = overlap_for(card, pool_colors);
    let cmc = card.map(|c| c.cmc).unwrap_or(0.0);
    base + model.color_weight * overlap
        - model.cmc_penalty * (cmc - 4.0).max(0.0)
}

pub fn rank_offer(
    model: &DraftModel,
    cards: &BTreeMap<String, CardRec>,
    offered: &[String],
    pool: &[String],
) -> Vec<(String, f64)> {
    let pool_colors = pool_color_fractions(cards, pool);
    let mut ranked: Vec<(String, f64)> = offered
        .iter()
        .map(|name| {
            let key = canonical_name(name);
            let score = score_offer(model, cards, &key, &pool_colors);
            (key, round6(score))
        })
        .collect();
    ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then(a.0.cmp(&b.0)));
    ranked
}

fn softmax(scores: &[f64]) -> Vec<f64> {
    if scores.is_empty() {
        return Vec::new();
    }
    let max = scores.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let exps: Vec<f64> = scores.iter().map(|s| (s - max).exp()).collect();
    let sum: f64 = exps.iter().sum();
    if sum <= 0.0 {
        vec![1.0 / scores.len() as f64; scores.len()]
    } else {
        exps.into_iter().map(|e| e / sum).collect()
    }
}

pub fn recommend(
    cards: &[CardRec],
    model: &DraftModel,
    pack: &[String],
    pool: &[String],
    position: usize,
) -> Result<Value> {
    let cards_map = card_map(cards);
    let mut offered: Vec<String> = BTreeSet::from_iter(
        pack.iter()
            .map(|n| canonical_name(n))
            .filter(|n| !n.is_empty()),
    )
    .into_iter()
    .collect();
    if offered.is_empty() {
        bail!("bad_query: pack must contain at least one card name");
    }
    for name in &offered {
        if !cards_map.contains_key(name) {
            bail!("bad_query: unknown card in pack `{name}`");
        }
    }
    let pool_canon: Vec<String> = pool
        .iter()
        .map(|n| canonical_name(n))
        .filter(|n| !n.is_empty())
        .collect();
    for name in &pool_canon {
        if !cards_map.contains_key(name) {
            bail!("bad_query: unknown card in pool `{name}`");
        }
    }
    let ranked = rank_offer(model, &cards_map, &offered, &pool_canon);
    offered.sort();
    let recommended = ranked
        .first()
        .map(|(name, _)| name.clone())
        .unwrap_or_default();
    let ranked_json: Vec<Value> = ranked
        .iter()
        .enumerate()
        .map(|(i, (name, score))| {
            json!({"rank": i + 1, "name": name, "score": score})
        })
        .collect();
    Ok(json!({
        "object": "recommendation",
        "pack_size": offered.len(),
        "pool_size": pool_canon.len(),
        "position": position,
        "recommended": recommended,
        "ranked": ranked_json,
        "model_kind": "drafter",
    }))
}

pub fn generate_pack(cards: &[CardRec], rng: &mut Rng) -> Result<Vec<String>> {
    let pool: Vec<&CardRec> = cards
        .iter()
        .filter(|c| !is_basic_name(&c.name))
        .collect();
    let rarity = |r: &str| -> Vec<&CardRec> { pool.iter().copied().filter(|c| c.rarity == r).collect() };
    let mythics = rarity("mythic");
    let rares = rarity("rare");
    let uncommons = rarity("uncommon");
    let commons = rarity("common");

    let rare_pick = if rng.next_f64() < 1.0 / 8.0 {
        if mythics.is_empty() {
            bail!("bad_query: expansion has no mythic cards for pack generation");
        }
        let idx = rng.range(mythics.len());
        vec![mythics[idx].name.clone()]
    } else {
        if rares.is_empty() {
            bail!("bad_query: expansion has no rare cards for pack generation");
        }
        let idx = rng.range(rares.len());
        vec![rares[idx].name.clone()]
    };
    if uncommons.len() < 3 {
        bail!("bad_query: expansion needs at least 3 uncommon cards for pack generation");
    }
    let uncommon_idx = rng.sample_indices(uncommons.len(), 3);
    let mut uncommons_pick: Vec<String> = uncommon_idx
        .into_iter()
        .map(|i| uncommons[i].name.clone())
        .collect();

    let mut chosen: BTreeSet<String> = BTreeSet::new();
    chosen.extend(rare_pick.iter().cloned());
    chosen.extend(uncommons_pick.iter().cloned());
    let mut commons_pick: Vec<String> = Vec::new();
    for color in COLOR_ORDER {
        let ch = color.chars().next().unwrap();
        let candidates: Vec<&CardRec> = commons
            .iter()
            .copied()
            .filter(|c| c.mana_cost.contains(ch) && !chosen.contains(&c.name))
            .collect();
        if candidates.is_empty() {
            bail!("bad_query: expansion needs a common card with {color} mana for pack generation");
        }
        let idx = rng.range(candidates.len());
        let name = candidates[idx].name.clone();
        chosen.insert(name.clone());
        commons_pick.push(name);
    }
    let others: Vec<&CardRec> = commons
        .iter()
        .copied()
        .filter(|c| !chosen.contains(&c.name))
        .collect();
    if others.len() < 5 {
        bail!("bad_query: expansion needs at least 5 additional commons for pack generation");
    }
    let other_idx = rng.sample_indices(others.len(), 5);
    for i in other_idx {
        let name = others[i].name.clone();
        chosen.insert(name.clone());
        commons_pick.push(name);
    }

    let mut names = rare_pick;
    names.append(&mut uncommons_pick);
    names.append(&mut commons_pick);
    names.sort();
    Ok(names)
}

pub fn draft_sim(
    cards: &[CardRec],
    model: &DraftModel,
    seed: u64,
    seats: usize,
    packs: usize,
    picks_per_pack: usize,
) -> Result<Value> {
    if seats == 0 || packs == 0 || picks_per_pack == 0 {
        bail!("bad_query: seats, packs and picks_per_pack must be positive");
    }
    let cards_map = card_map(cards);
    let mut rng = Rng::new(seed);
    let mut pools: Vec<BTreeMap<String, u32>> = vec![BTreeMap::new(); seats];
    let mut picks_log = Vec::new();
    for pack_number in 0..packs {
        let mut seat_packs: Vec<Vec<String>> = Vec::new();
        for _ in 0..seats {
            seat_packs.push(generate_pack(cards, &mut rng)?);
        }
        for pick_number in 0..picks_per_pack {
            for seat in 0..seats {
                let offered = seat_packs[seat].clone();
                if offered.is_empty() {
                    continue;
                }
                let pool_names: Vec<String> = pools[seat]
                    .keys()
                    .cloned()
                    .collect();
                let ranked = rank_offer(model, &cards_map, &offered, &pool_names);
                let picked = ranked[0].0.clone();
                if let Some(pos) = seat_packs[seat].iter().position(|n| *n == picked) {
                    seat_packs[seat].remove(pos);
                }
                *pools[seat].entry(picked.clone()).or_insert(0) += 1;
                picks_log.push(json!({
                    "pack_number": pack_number,
                    "pick_number": pick_number,
                    "seat": seat,
                    "picked": picked,
                    "offered": offered.len(),
                }));
            }
            // Rotate packs left around the table (deterministic wheel).
            seat_packs.rotate_left(1);
        }
    }
    let mut final_pools = Vec::new();
    for (seat, pool) in pools.iter().enumerate() {
        let mut entries: Vec<&String> = pool.keys().collect();
        entries.sort_by_key(|n| cards_map.get(*n).map(|c| c.idx).unwrap_or(i64::MAX));
        let cards_json: Vec<Value> = entries
            .iter()
            .map(|n| json!({"name": n, "count": pool[*n]}))
            .collect();
        let size: u32 = pool.values().sum();
        final_pools.push(json!({"seat": seat, "size": size, "cards": cards_json}));
    }
    Ok(json!({
        "object": "draft_sim",
        "seed": seed,
        "seats": seats,
        "packs": packs,
        "picks_per_pack": picks_per_pack,
        "total_picks": picks_log.len(),
        "picks": picks_log,
        "final_pools": final_pools,
        "model_kind": "drafter",
    }))
}

// ---------------------------------------------------------------------------
// Trainer / evaluation (deterministic lightweight offline models)
// ---------------------------------------------------------------------------

fn sorted_picks(picks: &[PickRec]) -> Vec<PickRec> {
    let mut out = picks.to_vec();
    out.sort_by(|a, b| {
        a.draft_id
            .cmp(&b.draft_id)
            .then(a.pack_number.cmp(&b.pack_number))
            .then(a.pick_number.cmp(&b.pick_number))
    });
    out
}

pub fn evaluate_drafter(
    cards: &[CardRec],
    _ratings: &[Rating],
    picks: &[PickRec],
    model: &DraftModel,
) -> Value {
    let cards_map = card_map(cards);
    let ordered = sorted_picks(picks);
    let rare_lambda = model
        .metadata
        .get("rare_lambda")
        .and_then(|v| v.as_f64())
        .unwrap_or(10.0);
    let cmc_lambda = model
        .metadata
        .get("cmc_lambda")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.1);
    let cmc_margin = model
        .metadata
        .get("cmc_margin")
        .and_then(|v| v.as_f64())
        .unwrap_or(1.0);
    let mut count = 0usize;
    let mut top1 = 0.0;
    let mut top2 = 0.0;
    let mut top3 = 0.0;
    let mut log_loss = 0.0;
    let mut rare_loss = 0.0;
    let mut cmc_loss = 0.0;
    for pick in &ordered {
        let offered: Vec<String> = pick
            .offered
            .iter()
            .map(|n| canonical_name(n))
            .collect();
        let picked = canonical_name(&pick.picked);
        if offered.is_empty() || !offered.contains(&picked) {
            continue;
        }
        let pool_colors = pool_color_fractions(&cards_map, &pick.pool);
        let scores: Vec<f64> = offered
            .iter()
            .map(|n| score_offer(model, &cards_map, n, &pool_colors))
            .collect();
        let probs = softmax(&scores);
        let mut order: Vec<usize> = (0..offered.len()).collect();
        order.sort_by(|&a, &b| {
            probs[b]
                .partial_cmp(&probs[a])
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(offered[a].cmp(&offered[b]))
        });
        let target = offered.iter().position(|n| *n == picked).unwrap_or(0);
        let rank = order.iter().position(|&i| i == target).unwrap_or(usize::MAX);
        if rank == 0 {
            top1 += 1.0;
        }
        if rank < 2 {
            top2 += 1.0;
        }
        if rank < 3 {
            top3 += 1.0;
        }
        log_loss += -probs[target].max(1e-12).ln();
        let rare_flags: Vec<f64> = offered
            .iter()
            .map(|n| {
                cards_map
                    .get(n)
                    .map(|c| {
                        if c.rarity == "rare" || c.rarity == "mythic" {
                            1.0
                        } else {
                            0.0
                        }
                    })
                    .unwrap_or(0.0)
            })
            .collect();
        let human_took_rare = rare_flags[target];
        let pred_rare: f64 = probs
            .iter()
            .zip(rare_flags.iter())
            .map(|(p, f)| p * f)
            .sum();
        rare_loss += (1.0 - human_took_rare) * pred_rare * rare_lambda;
        let cmcs: Vec<f64> = offered
            .iter()
            .map(|n| cards_map.get(n).map(|c| c.cmc).unwrap_or(0.0))
            .collect();
        let true_cmc = cmcs[target];
        let pred_cmc: f64 = probs.iter().zip(cmcs.iter()).map(|(p, c)| p * c).sum();
        cmc_loss += (pred_cmc - true_cmc + cmc_margin).max(0.0) * cmc_lambda;
        count += 1;
    }
    let denom = count.max(1) as f64;
    let accuracy = if count == 0 { 0.0 } else { top1 / count as f64 };
    json!({
        "object": "draft_eval",
        "pick_count": count,
        "top1": round6(if count == 0 { 0.0 } else { top1 / denom }),
        "top2": round6(if count == 0 { 0.0 } else { top2 / denom }),
        "top3": round6(if count == 0 { 0.0 } else { top3 / denom }),
        "accuracy_percent": round6(accuracy * 100.0),
        "log_loss": round6(if count == 0 { 0.0 } else { log_loss / denom }),
        "rare_loss": round6(if count == 0 { 0.0 } else { rare_loss / denom }),
        "cmc_loss": round6(if count == 0 { 0.0 } else { cmc_loss / denom }),
    })
}

pub fn train_drafter(
    cards: &[CardRec],
    ratings: &[Rating],
    picks: &[PickRec],
    opts: &DrafterTrainOpts,
) -> Result<DraftModel> {
    if picks.is_empty() {
        bail!("bad_query: no picks available for training");
    }
    let cards_map = card_map(cards);
    let ordered = sorted_picks(picks);
    let draft_ids: BTreeSet<String> = ordered.iter().map(|p| p.draft_id.clone()).collect();
    let train_p = opts.train_p.clamp(0.0, 1.0);
    let n_train = ((draft_ids.len() as f64) * train_p).ceil() as usize;
    let train_ids: BTreeSet<String> = draft_ids
        .iter()
        .take(n_train.max(1).min(draft_ids.len()))
        .cloned()
        .collect();
    let train_picks: Vec<PickRec> = ordered
        .iter()
        .filter(|p| train_ids.contains(&p.draft_id))
        .cloned()
        .collect();
    let mut model = default_draft_model(cards, ratings);
    let mut step = 1u64;
    let epochs = opts.epochs.max(1);
    for _ in 0..epochs {
        for pick in &train_picks {
            let offered: Vec<String> = pick
                .offered
                .iter()
                .map(|n| canonical_name(n))
                .collect();
            let picked = canonical_name(&pick.picked);
            if offered.is_empty() || !offered.contains(&picked) {
                continue;
            }
            let pool_colors = pool_color_fractions(&cards_map, &pick.pool);
            let scores: Vec<f64> = offered
                .iter()
                .map(|n| score_offer(&model, &cards_map, n, &pool_colors))
                .collect();
            let probs = softmax(&scores);
            let lr = 1000.0 * custom_schedule(opts.emb_dim as f64, opts.lr_warmup, step as f64);
            for (i, name) in offered.iter().enumerate() {
                let delta = (if *name == picked { 1.0 } else { 0.0 }) - probs[i];
                *model.weights.entry(name.clone()).or_insert(0.0) += lr * delta;
                let overlap = overlap_for(cards_map.get(name), &pool_colors);
                model.color_weight += lr * 0.1 * delta * overlap;
            }
            step += 1;
        }
    }
    model.metadata = json!({
        "seed": opts.seed,
        "epochs": opts.epochs,
        "batch_size": opts.batch_size,
        "train_p": opts.train_p,
        "emb_dim": opts.emb_dim,
        "num_encoder_heads": opts.num_encoder_heads,
        "num_decoder_heads": opts.num_decoder_heads,
        "pointwise_ffn_width": opts.pointwise_ffn_width,
        "num_encoder_layers": opts.num_encoder_layers,
        "num_decoder_layers": opts.num_decoder_layers,
        "emb_dropout": opts.emb_dropout,
        "transformer_dropout": opts.transformer_dropout,
        "lr_warmup": opts.lr_warmup,
        "emb_margin": opts.emb_margin,
        "emb_lambda": opts.emb_lambda,
        "rare_lambda": opts.rare_lambda,
        "cmc_lambda": opts.cmc_lambda,
        "cmc_margin": 1.0,
        "optimizer": "deterministic-sgd-with-custom-schedule-x1000",
        "runtime": "rust-inference-only",
    });
    let metrics = evaluate_drafter(cards, ratings, picks, &model);
    model.metrics = metrics;
    Ok(model)
}

// ---------------------------------------------------------------------------
// Deckbuilder helper
// ---------------------------------------------------------------------------

pub fn allocate_basics(weights: &[f64; 5], n_basics: usize) -> [usize; 5] {
    let mut out = [0usize; 5];
    if n_basics == 0 {
        return out;
    }
    let mut w = *weights;
    let sum: f64 = w.iter().sum();
    if sum <= 0.0 {
        w = [1.0, 0.0, 0.0, 0.0, 0.0];
    }
    let total: f64 = w.iter().sum();
    let mut assigned = 0usize;
    let mut remainders: Vec<(usize, f64)> = Vec::new();
    for (i, weight) in w.iter().enumerate() {
        let exact = (weight / total) * n_basics as f64;
        let floor = exact.floor() as usize;
        out[i] = floor;
        assigned += floor;
        remainders.push((i, exact - floor as f64));
    }
    remainders.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.0.cmp(&b.0))
    });
    let mut idx = 0usize;
    while assigned < n_basics && !remainders.is_empty() {
        out[remainders[idx % remainders.len()].0] += 1;
        assigned += 1;
        idx += 1;
    }
    out
}

#[derive(Clone, Debug, Serialize)]
pub struct BuiltDeck {
    pub deck: Vec<CardCount>,
    pub sideboard: Vec<CardCount>,
    pub spells: u32,
    pub basics: u32,
    pub total: u32,
    pub curve: BTreeMap<String, u32>,
    pub pips: BTreeMap<String, f64>,
    pub text: String,
}

impl BuiltDeck {
    pub fn to_json(&self) -> Value {
        let deck: Vec<Value> = self
            .deck
            .iter()
            .map(|c| json!({"name": c.name, "count": c.count}))
            .collect();
        let sideboard: Vec<Value> = self
            .sideboard
            .iter()
            .map(|c| json!({"name": c.name, "count": c.count}))
            .collect();
        json!({
            "object": "deck_build",
            "deck": deck,
            "sideboard": sideboard,
            "spells": self.spells,
            "basics": self.basics,
            "total": self.total,
            "curve": self.curve,
            "pips": self.pips,
            "text": self.text,
            "model_kind": "builder",
        })
    }
}

pub fn build_deck(
    cards: &[CardRec],
    model: &BuilderModel,
    pool: &BTreeMap<String, u32>,
) -> Result<BuiltDeck> {
    let cards_map = card_map(cards);
    let mut remaining: BTreeMap<String, u32> = BTreeMap::new();
    for (raw_name, qty) in pool {
        if *qty == 0 {
            continue;
        }
        let name = canonical_name(raw_name);
        if !cards_map.contains_key(&name) {
            bail!("bad_query: unknown card in pool `{raw_name}`");
        }
        if !is_basic_name(&name) {
            *remaining.entry(name).or_insert(0) += *qty;
        }
    }
    let total_nonbasic: u32 = remaining.values().sum();
    if total_nonbasic == 0 {
        bail!("bad_query: pool has no non-basic cards to build a deck from");
    }
    let target_spells = 23u32.min(total_nonbasic);
    let mut selected: BTreeMap<String, u32> = BTreeMap::new();
    let mut selected_count = 0u32;
    while selected_count < target_spells {
        let mut best: Option<(String, f64)> = None;
        for (name, qty) in remaining.iter() {
            if *qty == 0 {
                continue;
            }
            let card = cards_map.get(name).expect("validated pool");
            let score = model.weights.get(name).copied().unwrap_or(0.0)
                - model.cmc_lambda * (card.cmc - 3.0).max(0.0);
            match &best {
                None => best = Some((name.clone(), score)),
                Some((best_name, best_score)) => {
                    if score > *best_score + 1e-12
                        || ((score - *best_score).abs() <= 1e-12 && name < best_name)
                    {
                        best = Some((name.clone(), score));
                    }
                }
            }
        }
        let Some((name, _)) = best else { break };
        *remaining.get_mut(&name).unwrap() -= 1;
        *selected.entry(name).or_insert(0) += 1;
        selected_count += 1;
    }

    let mut pips = [0.0_f64; 5];
    let mut color_counts = [0.0_f64; 5];
    for (name, qty) in &selected {
        let card = cards_map.get(name).expect("selected card");
        for (i, color) in COLOR_ORDER.iter().enumerate() {
            let ch = color.chars().next().unwrap();
            pips[i] += card.mana_cost.matches(ch).count() as f64 * *qty as f64;
            if card.colors.iter().any(|c| c == color) {
                color_counts[i] += *qty as f64;
            }
        }
    }
    let basics_needed = 40u32.saturating_sub(selected_count);
    let weights = if pips.iter().sum::<f64>() > 0.0 {
        pips
    } else {
        color_counts
    };
    let basic_alloc = allocate_basics(&weights, basics_needed as usize);

    let mut deck_counts: BTreeMap<String, u32> = selected.clone();
    for (i, count) in basic_alloc.iter().enumerate() {
        if *count > 0 {
            *deck_counts.entry(BASIC_NAMES[i].to_string()).or_insert(0) += *count as u32;
        }
    }
    let mut deck_entries: Vec<CardCount> = deck_counts
        .into_iter()
        .map(|(name, count)| CardCount { name, count })
        .collect();
    deck_entries.sort_by_key(|c| cards_map.get(&c.name).map(|card| card.idx).unwrap_or(i64::MAX));

    let sideboard: Vec<CardCount> = remaining
        .iter()
        .filter(|(_, qty)| **qty > 0)
        .map(|(name, qty)| CardCount {
            name: name.clone(),
            count: *qty,
        })
        .collect();
    let mut sideboard = sideboard;
    sideboard.sort_by_key(|c| cards_map.get(&c.name).map(|card| card.idx).unwrap_or(i64::MAX));

    let mut curve: BTreeMap<String, u32> = BTreeMap::new();
    for (name, qty) in &selected {
        let card = cards_map.get(name).expect("selected card");
        let bucket = card.cmc.floor() as i64;
        let key = if bucket >= 6 {
            "6+".to_string()
        } else {
            bucket.max(0).to_string()
        };
        *curve.entry(key).or_insert(0) += *qty;
    }
    let pips_json: BTreeMap<String, f64> = COLOR_ORDER
        .iter()
        .enumerate()
        .map(|(i, c)| (c.to_string(), round6(pips[i])))
        .collect();
    let total: u32 = deck_entries.iter().map(|c| c.count).sum();
    let basics = total.saturating_sub(selected_count);
    let mut text = String::from("DECK\n\n");
    for entry in &deck_entries {
        text.push_str(&format!("{} {}\n", entry.count, entry.name));
    }
    text.push_str("\nSIDEBOARD\n\n");
    for entry in &sideboard {
        text.push_str(&format!("{} {}\n", entry.count, entry.name));
    }
    Ok(BuiltDeck {
        deck: deck_entries,
        sideboard,
        spells: selected_count,
        basics,
        total,
        curve,
        pips: pips_json,
        text,
    })
}

pub fn train_builder(
    cards: &[CardRec],
    ratings: &[Rating],
    decks: &[DeckRec],
    opts: &BuilderTrainOpts,
) -> Result<BuilderModel> {
    if decks.is_empty() {
        bail!("bad_query: no decks available for builder training");
    }
    let cards_map = card_map(cards);
    let mut model = default_builder_model(cards, ratings);
    let mut ordered = decks.to_vec();
    ordered.sort_by(|a, b| a.draft_id.cmp(&b.draft_id));
    let mut step = 1u64;
    let epochs = opts.epochs.max(1);
    for _ in 0..epochs {
        for deck in &ordered {
            for entry in &deck.deck {
                let name = canonical_name(&entry.name);
                if is_basic_name(&name) || !cards_map.contains_key(&name) {
                    continue;
                }
                let lr = 100.0 * custom_schedule(opts.emb_dim as f64, opts.lr_warmup, step as f64);
                *model.weights.entry(name).or_insert(0.0) += lr * entry.count as f64;
                step += 1;
            }
            for entry in &deck.sideboard {
                let name = canonical_name(&entry.name);
                if is_basic_name(&name) || !cards_map.contains_key(&name) {
                    continue;
                }
                let lr = 100.0 * custom_schedule(opts.emb_dim as f64, opts.lr_warmup, step as f64);
                *model.weights.entry(name).or_insert(0.0) -= lr * 0.5 * entry.count as f64;
                step += 1;
            }
        }
    }
    model.cmc_lambda = opts.cmc_lambda;
    let metrics = evaluate_builder(cards, &model, decks);
    model.metrics = metrics;
    model.metadata = json!({
        "seed": opts.seed,
        "epochs": opts.epochs,
        "batch_size": opts.batch_size,
        "train_p": opts.train_p,
        "emb_dim": opts.emb_dim,
        "dropout": opts.dropout,
        "lr_warmup": opts.lr_warmup,
        "cmc_lambda": opts.cmc_lambda,
        "optimizer": "deterministic-sgd-with-custom-schedule-x100",
        "runtime": "rust-inference-only",
    });
    Ok(model)
}

pub fn evaluate_builder(cards: &[CardRec], model: &BuilderModel, decks: &[DeckRec]) -> Value {
    let _cards_map = card_map(cards);
    let mut basics_off_total = 0.0;
    let mut spells_off_total = 0.0;
    let mut per_deck = Vec::new();
    for deck in decks {
        let mut pool: BTreeMap<String, u32> = BTreeMap::new();
        for entry in deck.deck.iter().chain(deck.sideboard.iter()) {
            let name = canonical_name(&entry.name);
            if !is_basic_name(&name) {
                *pool.entry(name).or_insert(0) += entry.count;
            }
        }
        let built = match build_deck(cards, model, &pool) {
            Ok(b) => b,
            Err(_) => continue,
        };
        let mut true_counts: BTreeMap<String, u32> = BTreeMap::new();
        for entry in &deck.deck {
            *true_counts
                .entry(canonical_name(&entry.name))
                .or_insert(0) += entry.count;
        }
        let mut pred_counts: BTreeMap<String, u32> = BTreeMap::new();
        for entry in &built.deck {
            *pred_counts.entry(entry.name.clone()).or_insert(0) += entry.count;
        }
        let mut basics_off = 0.0;
        for basic in BASIC_NAMES {
            let t = true_counts.get(basic).copied().unwrap_or(0) as f64;
            let p = pred_counts.get(basic).copied().unwrap_or(0) as f64;
            basics_off += (p - t).abs();
        }
        let mut names: BTreeSet<String> = BTreeSet::new();
        for name in true_counts.keys().chain(pred_counts.keys()) {
            if !is_basic_name(name) {
                names.insert(name.clone());
            }
        }
        let mut spells_off = 0.0;
        for name in names {
            let t = true_counts.get(&name).copied().unwrap_or(0) as f64;
            let p = pred_counts.get(&name).copied().unwrap_or(0) as f64;
            spells_off += (p - t).abs();
        }
        basics_off_total += basics_off;
        spells_off_total += spells_off;
        per_deck.push(json!({
            "draft_id": deck.draft_id,
            "basics_off": round6(basics_off),
            "spells_off": round6(spells_off),
        }));
    }
    let n = per_deck.len().max(1) as f64;
    json!({
        "object": "builder_eval",
        "deck_count": decks.len(),
        "evaluated": per_deck.len(),
        "basics_off": round6(basics_off_total / n),
        "spells_off": round6(spells_off_total / n),
        "decks": per_deck,
        "runtime": "rust-inference-only",
    })
}

// ---------------------------------------------------------------------------
// Permitted data import parsing
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct DraftCsvRow {
    pub draft_id: String,
    pub pack_number: i64,
    pub pick_number: i64,
    pub offered: Vec<String>,
    pub picked: String,
    pub pool: Vec<String>,
    pub won: f64,
    pub rank: String,
    pub user_win_rate_bucket: f64,
    pub date: String,
    pub position: i64,
    pub importance: f64,
}

fn required_index(headers_lower: &[String], name: &str) -> Result<usize> {
    headers_lower
        .iter()
        .position(|h| h == name)
        .ok_or_else(|| anyhow::anyhow!("bad_query: missing required column `{name}`"))
}

pub fn parse_draft_csv(raw: &str) -> Result<Vec<DraftCsvRow>> {
    let mut reader = ReaderBuilder::new()
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(raw.as_bytes());
    let headers = reader.headers()?.clone();
    let headers_lower: Vec<String> = headers.iter().map(|h| h.trim().to_lowercase()).collect();
    let idx_draft = required_index(&headers_lower, "draft_id")?;
    let idx_time = required_index(&headers_lower, "draft_time")?;
    let idx_wins = required_index(&headers_lower, "event_match_wins")?;
    let idx_losses = required_index(&headers_lower, "event_match_losses")?;
    let idx_pack = required_index(&headers_lower, "pack_number")?;
    let idx_pick = required_index(&headers_lower, "pick_number")?;
    let idx_picked = required_index(&headers_lower, "pick")?;
    let idx_wr = headers_lower
        .iter()
        .position(|h| h == "user_game_win_rate_bucket")
        .or_else(|| headers_lower.iter().position(|h| h == "user_win_rate_bucket"))
        .ok_or_else(|| anyhow::anyhow!("bad_query: missing required column `user_game_win_rate_bucket`"))?;
    let idx_rank = required_index(&headers_lower, "rank")?;

    let pack_cols: Vec<(usize, String)> = headers_lower
        .iter()
        .enumerate()
        .filter_map(|(i, h)| {
            h.strip_prefix("pack_card_")
                .map(|suffix| (i, canonical_name(suffix)))
        })
        .collect();
    let pool_cols: Vec<(usize, String)> = headers_lower
        .iter()
        .enumerate()
        .filter_map(|(i, h)| h.strip_prefix("pool_").map(|s| (i, canonical_name(s))))
        .collect();

    let mut parsed = Vec::new();
    for record in reader.records() {
        let record = record?;
        let field = |idx: usize| -> String {
            record.get(idx).unwrap_or("").trim().to_string()
        };
        let draft_id = field(idx_draft);
        if draft_id.is_empty() {
            continue;
        }
        let date = field(idx_time);
        let pack_number: i64 = field(idx_pack)
            .parse()
            .map_err(|_| anyhow::anyhow!("bad_query: invalid pack_number `{}`", field(idx_pack)))?;
        let pick_number: i64 = field(idx_pick)
            .parse()
            .map_err(|_| anyhow::anyhow!("bad_query: invalid pick_number `{}`", field(idx_pick)))?;
        if pack_number < 0 || pick_number < 0 {
            bail!("bad_query: pack_number and pick_number must be non-negative");
        }
        let wins: f64 = field(idx_wins)
            .parse()
            .map_err(|_| anyhow::anyhow!("bad_query: invalid event_match_wins"))?;
        let losses: f64 = field(idx_losses)
            .parse()
            .map_err(|_| anyhow::anyhow!("bad_query: invalid event_match_losses"))?;
        if wins < 0.0 || losses < 0.0 {
            bail!("bad_query: event match counts must be non-negative");
        }
        let won = if wins + losses > 0.0 {
            wins / (wins + losses)
        } else {
            0.0
        };
        let win_rate = field(idx_wr).parse::<f64>().unwrap_or(0.5);
        let win_rate = if win_rate.is_finite() { win_rate } else { 0.5 };
        let rank = field(idx_rank).to_lowercase();
        let picked = canonical_name(&field(idx_picked));
        if picked.is_empty() {
            bail!("bad_query: pick column is empty");
        }
        let mut offered = Vec::new();
        for (idx, name) in &pack_cols {
            let val = field(*idx).parse::<f64>().unwrap_or(0.0);
            if val > 0.0 {
                offered.push(name.clone());
            }
        }
        if offered.is_empty() {
            bail!("bad_query: no pack_card_* cards marked in draft CSV row");
        }
        let mut pool = Vec::new();
        for (idx, name) in &pool_cols {
            let val = field(*idx).parse::<f64>().unwrap_or(0.0);
            if val > 0.0 {
                let copies = val.round().max(1.0).min(20.0) as usize;
                for _ in 0..copies {
                    pool.push(name.clone());
                }
            }
        }
        if parse_date_days(&date).is_none() {
            bail!("bad_query: invalid draft_time date `{date}`");
        }
        parsed.push(DraftCsvRow {
            draft_id,
            pack_number,
            pick_number,
            offered,
            picked,
            pool,
            won,
            rank,
            user_win_rate_bucket: win_rate,
            date,
            position: 0,
            importance: 0.0,
        });
    }
    if parsed.is_empty() {
        bail!("bad_query: draft CSV has no rows");
    }
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for row in &parsed {
        *counts.entry(row.draft_id.clone()).or_insert(0) += 1;
    }
    let max_count = counts.values().copied().max().unwrap_or(0);
    let mut rows: Vec<DraftCsvRow> = parsed
        .into_iter()
        .filter(|row| counts.get(&row.draft_id).copied() == Some(max_count))
        .collect();
    if rows.is_empty() {
        bail!("bad_query: no complete drafts in draft CSV");
    }
    let max_pick_num = rows.iter().map(|r| r.pick_number).max().unwrap_or(0);
    let max_pack_num = rows.iter().map(|r| r.pack_number).max().unwrap_or(0);
    let max_position = max_pack_num * (max_pick_num + 1) + max_pick_num;
    let last_date = rows
        .iter()
        .filter_map(|r| parse_date_days(&r.date))
        .max()
        .unwrap_or(0);
    for row in rows.iter_mut() {
        row.position = row.pack_number * (max_pick_num + 1) + row.pick_number;
        let date_days = parse_date_days(&row.date).unwrap_or(last_date);
        row.importance = importance_weight(
            &row.rank,
            Some(row.user_win_rate_bucket),
            row.won,
            date_days,
            last_date,
            Some(row.position),
            Some(max_position),
        );
    }
    Ok(rows)
}

pub struct GameCsv {
    pub rows: Vec<BTreeMap<String, String>>,
    pub summary: Value,
}

pub fn parse_game_csv(raw: &str) -> Result<GameCsv> {
    let mut reader = ReaderBuilder::new()
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(raw.as_bytes());
    let headers = reader.headers()?.clone();
    let headers_lower: Vec<String> = headers.iter().map(|h| h.trim().to_lowercase()).collect();
    let required = [
        "draft_id",
        "draft_time",
        "won",
        "user_game_win_rate_bucket",
        "rank",
        "on_play",
        "num_turns",
        "num_mulligans",
        "opp_num_mulligans",
    ];
    let mut indices = Vec::new();
    for name in required {
        indices.push((name, required_index(&headers_lower, name)?));
    }
    let mut rows = Vec::new();
    let mut wins = 0.0;
    let mut turns = 0.0;
    let mut drafts = BTreeSet::new();
    for record in reader.records() {
        let record = record?;
        let mut map = BTreeMap::new();
        for (i, header) in headers_lower.iter().enumerate() {
            map.insert(header.clone(), record.get(i).unwrap_or("").trim().to_string());
        }
        for (name, _idx) in &indices {
            if map.get(*name).map(|s| s.is_empty()).unwrap_or(true) {
                bail!("bad_query: game CSV row missing `{name}`");
            }
        }
        let won: f64 = map
            .get("won")
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| anyhow::anyhow!("bad_query: invalid `won` value"))?;
        if won < 0.0 || won > 1.0 {
            bail!("bad_query: `won` must be between 0 and 1");
        }
        let turn: f64 = map
            .get("num_turns")
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| anyhow::anyhow!("bad_query: invalid `num_turns` value"))?;
        wins += won;
        turns += turn;
        if let Some(d) = map.get("draft_id") {
            drafts.insert(d.clone());
        }
        rows.push(map);
    }
    if rows.is_empty() {
        bail!("bad_query: game CSV has no rows");
    }
    let n = rows.len() as f64;
    let summary = json!({
        "games": rows.len(),
        "drafts": drafts.len(),
        "wins": round6(wins),
        "avg_won": round6(wins / n),
        "avg_turns": round6(turns / n),
    });
    Ok(GameCsv { rows, summary })
}

pub fn parse_ratings_csv(raw: &str) -> Result<Vec<Rating>> {
    let mut reader = ReaderBuilder::new()
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(raw.as_bytes());
    let headers = reader.headers()?.clone();
    let headers_lower: Vec<String> = headers.iter().map(|h| h.trim().to_lowercase()).collect();
    let idx_name = required_index(&headers_lower, "name")?;
    let idx_color = headers_lower.iter().position(|h| h == "color");
    let idx_gih = required_index(&headers_lower, "gih_wr")?;
    let idx_alsa = required_index(&headers_lower, "alsa")?;
    let idx_iwd = required_index(&headers_lower, "iwd")?;
    let idx_gc = required_index(&headers_lower, "game_count")?;
    let mut rows = Vec::new();
    let mut seen = BTreeSet::new();
    for record in reader.records() {
        let record = record?;
        let name = canonical_name(record.get(idx_name).unwrap_or(""));
        if name.is_empty() {
            bail!("bad_query: ratings row with empty name");
        }
        let color = idx_color
            .and_then(|i| record.get(i))
            .unwrap_or("")
            .trim()
            .to_uppercase();
        if !color.chars().all(|c| matches!(c, 'W' | 'U' | 'B' | 'R' | 'G')) {
            bail!("bad_query: invalid rating color `{color}`");
        }
        let parse_num = |idx: usize, label: &str| -> Result<f64> {
            let value: f64 = record
                .get(idx)
                .unwrap_or("")
                .trim()
                .parse()
                .map_err(|_| anyhow::anyhow!("bad_query: invalid `{label}` value"))?;
            if !value.is_finite() {
                bail!("bad_query: non-finite `{label}` value");
            }
            Ok(value)
        };
        let gih_wr = parse_num(idx_gih, "gih_wr")?;
        let alsa = parse_num(idx_alsa, "alsa")?;
        let iwd = parse_num(idx_iwd, "iwd")?;
        let game_count = parse_num(idx_gc, "game_count")?;
        if game_count < 0.0 {
            bail!("bad_query: game_count must be non-negative");
        }
        if !seen.insert((name.clone(), color.clone())) {
            bail!("bad_query: duplicate ratings row for `{name}`/`{color}`");
        }
        rows.push(Rating {
            name,
            color,
            gih_wr,
            alsa,
            iwd,
            game_count: game_count.round() as i64,
        });
    }
    if rows.is_empty() {
        bail!("bad_query: ratings CSV has no rows");
    }
    Ok(rows)
}

pub fn detect_import_kind(raw: &str) -> &'static str {
    let trimmed = raw.trim_start();
    if trimmed.starts_with('{') {
        return "expansion";
    }
    let first_line = raw.lines().next().unwrap_or("").to_lowercase();
    if first_line.contains("pack_card_") || first_line.contains("pack_number") {
        return "draft";
    }
    if first_line.contains("draft_id")
        && (first_line.contains("deck_")
            || first_line.contains("opening_hand_")
            || first_line.contains("won"))
    {
        return "game";
    }
    if first_line.contains("name") && first_line.contains("gih_wr") {
        return "ratings";
    }
    "unknown"
}

pub fn check_source_permission(source: &str) -> Result<()> {
    let lower = source.trim().to_lowercase();
    match SOURCE_PERMISSIONS.iter().find(|(name, _)| *name == lower) {
        Some((_, mode)) if *mode == "disabled" => {
            bail!("source_refused: source `{source}` is disabled (permission mode disabled); no scraping or network fetch is performed")
        }
        Some(_) => Ok(()),
        None => bail!("source_refused: unknown source `{source}`"),
    }
}

pub fn ensure_permitted_source(source: &str, payload: &str) -> Result<()> {
    let src = source.trim().to_lowercase();
    let payload_trim = payload.trim_start().to_lowercase();
    if src.contains("://")
        || payload_trim.starts_with("http://")
        || payload_trim.starts_with("https://")
    {
        bail!("source_refused: URL sources are refused; import a user-supplied CSV/JSON file instead");
    }
    if src == "17lands_api" || src == "17lands_scrape" || src.contains("17lands_scrape") {
        bail!("source_refused: 17Lands scraping/api permission mode is disabled; use a permitted CSV/JSON import");
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Exploration and visualisation
// ---------------------------------------------------------------------------

pub fn explore_value(cards: &[CardRec], ratings: &[Rating], picks: &[PickRec]) -> Value {
    let cards_map = card_map(cards);
    let mut rating_rows: Vec<&Rating> = ratings.iter().collect();
    rating_rows.sort_by(|a, b| {
        b.gih_wr
            .partial_cmp(&a.gih_wr)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.name.cmp(&b.name))
            .then(a.color.cmp(&b.color))
    });
    let rows_json: Vec<Value> = rating_rows
        .iter()
        .map(|r| {
            json!({
                "name": canonical_name(&r.name),
                "color": r.color.to_uppercase(),
                "gih_wr": round6(r.gih_wr),
                "alsa": round6(r.alsa),
                "iwd": round6(r.iwd),
                "game_count": r.game_count,
            })
        })
        .collect();

    let mut colors_json = Vec::new();
    for color in COLOR_ORDER {
        let mut sum = 0.0;
        let mut count = 0usize;
        for rating in ratings.iter().filter(|r| r.color.trim().is_empty()) {
            let key = canonical_name(&rating.name);
            if let Some(card) = cards_map.get(&key) {
                if card.colors.iter().any(|c| c == color) {
                    sum += rating.gih_wr;
                    count += 1;
                }
            }
        }
        colors_json.push(json!({
            "color": color,
            "avg_gih_wr": round6(if count > 0 { sum / count as f64 } else { 0.0 }),
            "card_count": count,
        }));
    }

    let mut cmc_labels = vec!["0", "1", "2", "3", "4", "5", "6+"];
    let mut cmc_json = Vec::new();
    for (i, label) in cmc_labels.iter().enumerate() {
        let mut sum = 0.0;
        let mut count = 0usize;
        for rating in ratings.iter().filter(|r| r.color.trim().is_empty()) {
            let key = canonical_name(&rating.name);
            if let Some(card) = cards_map.get(&key) {
                if is_basic_name(&key) {
                    continue;
                }
                let bucket = (card.cmc.floor() as usize).min(6);
                if bucket == i {
                    sum += rating.gih_wr;
                    count += 1;
                }
            }
        }
        cmc_json.push(json!({
            "cmc": label,
            "avg_gih_wr": round6(if count > 0 { sum / count as f64 } else { 0.0 }),
            "card_count": count,
        }));
    }
    let _ = &mut cmc_labels;

    let sorted = sorted_picks(picks);
    let drafts: BTreeSet<String> = sorted.iter().map(|p| p.draft_id.clone()).collect();
    let max_pick_num = sorted.iter().map(|p| p.pick_number).max().unwrap_or(0);
    let max_pack_num = sorted.iter().map(|p| p.pack_number).max().unwrap_or(0);
    let max_position = max_pack_num * (max_pick_num + 1) + max_pick_num;
    let last_date = sorted
        .iter()
        .filter_map(|p| parse_date_days(&p.date))
        .max()
        .unwrap_or(0);
    let mut importance_rows: Vec<(f64, Value)> = Vec::new();
    let mut importance_sum = 0.0;
    for pick in &sorted {
        let date_days = parse_date_days(&pick.date).unwrap_or(last_date);
        let position = pick.pack_number * (max_pick_num + 1) + pick.pick_number;
        let importance = pick.importance.unwrap_or_else(|| {
            importance_weight(
                &pick.rank,
                pick.user_win_rate_bucket,
                pick.won,
                date_days,
                last_date,
                Some(position),
                Some(max_position),
            )
        });
        importance_sum += importance;
        importance_rows.push((
            importance,
            json!({
                "draft_id": pick.draft_id,
                "pack_number": pick.pack_number,
                "pick_number": pick.pick_number,
                "picked": canonical_name(&pick.picked),
                "rank": pick.rank,
                "won": round6(pick.won),
                "importance": round6(importance),
            }),
        ));
    }
    importance_rows.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.1["draft_id"].as_str().cmp(&b.1["draft_id"].as_str()))
            .then(a.1["pack_number"].as_i64().cmp(&b.1["pack_number"].as_i64()))
            .then(a.1["pick_number"].as_i64().cmp(&b.1["pick_number"].as_i64()))
    });
    let top: Vec<Value> = importance_rows
        .iter()
        .take(8)
        .map(|(_, row)| row.clone())
        .collect();
    let mean_importance = if sorted.is_empty() {
        0.0
    } else {
        importance_sum / sorted.len() as f64
    };

    json!({
        "object": "explore",
        "ratings": rows_json,
        "colors": colors_json,
        "cmc_curve": cmc_json,
        "draft": {
            "pick_count": sorted.len(),
            "draft_count": drafts.len(),
            "importance_mean": round6(mean_importance),
            "importance_top": top,
        },
        "attribution": ATTRIBUTION,
    })
}

pub fn chart_data(
    cards: &[CardRec],
    ratings: &[Rating],
    picks: &[PickRec],
    chart: &str,
) -> Result<(String, String, Vec<String>, Vec<f64>)> {
    let cards_map = card_map(cards);
    match chart.trim().to_lowercase().as_str() {
        "colors" => {
            let mut labels = Vec::new();
            let mut values = Vec::new();
            for color in COLOR_ORDER {
                let mut sum = 0.0;
                let mut count = 0usize;
                for rating in ratings.iter().filter(|r| r.color.trim().is_empty()) {
                    let key = canonical_name(&rating.name);
                    if let Some(card) = cards_map.get(&key) {
                        if card.colors.iter().any(|c| c == color) {
                            sum += rating.gih_wr;
                            count += 1;
                        }
                    }
                }
                labels.push(color.to_string());
                values.push(round6(if count > 0 { sum / count as f64 } else { 0.0 }));
            }
            Ok((
                "Average GIH WR by color".to_string(),
                "gih_wr".to_string(),
                labels,
                values,
            ))
        }
        "cmc" => {
            let labels: Vec<String> = (0..=6)
                .map(|i| if i == 6 { "6+".to_string() } else { i.to_string() })
                .collect();
            let mut values = Vec::new();
            for i in 0..=6usize {
                let mut sum = 0.0;
                let mut count = 0usize;
                for rating in ratings.iter().filter(|r| r.color.trim().is_empty()) {
                    let key = canonical_name(&rating.name);
                    if is_basic_name(&key) {
                        continue;
                    }
                    if let Some(card) = cards_map.get(&key) {
                        let bucket = (card.cmc.floor() as usize).min(6);
                        if bucket == i {
                            sum += rating.gih_wr;
                            count += 1;
                        }
                    }
                }
                values.push(round6(if count > 0 { sum / count as f64 } else { 0.0 }));
            }
            Ok((
                "Average GIH WR by mana value".to_string(),
                "gih_wr".to_string(),
                labels,
                values,
            ))
        }
        "picks" => {
            let max_pick = picks.iter().map(|p| p.pick_number).max().unwrap_or(0);
            let mut labels = Vec::new();
            let mut values = Vec::new();
            for pick in 0..=max_pick {
                labels.push(format!("P{}", pick + 1));
                let count = picks.iter().filter(|p| p.pick_number == pick).count();
                values.push(count as f64);
            }
            Ok((
                "Draft picks by pick position".to_string(),
                "picks".to_string(),
                labels,
                values,
            ))
        }
        other => bail!("bad_query: unknown chart `{other}`; expected colors|cmc|picks"),
    }
}

pub fn chart_json(
    cards: &[CardRec],
    ratings: &[Rating],
    picks: &[PickRec],
    chart: &str,
) -> Result<Value> {
    let (title, unit, labels, values) = chart_data(cards, ratings, picks, chart)?;
    Ok(json!({
        "object": "chart",
        "chart": chart.trim().to_lowercase(),
        "title": title,
        "unit": unit,
        "labels": labels,
        "values": values,
    }))
}

pub fn render_svg(title: &str, labels: &[String], values: &[f64], unit: &str) -> String {
    let width = 640.0;
    let height = 360.0;
    let left = 60.0;
    let bottom = 60.0;
    let top = 50.0;
    let chart_w = width - left - 20.0;
    let chart_h = height - top - bottom;
    let max_val = values
        .iter()
        .cloned()
        .fold(0.0_f64, f64::max)
        .max(1e-9);
    let mut svg = String::new();
    svg.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" viewBox=\"0 0 {width} {height}\" role=\"img\" aria-label=\"{}\">\n",
        xml_escape(title)
    ));
    svg.push_str("<rect width=\"100%\" height=\"100%\" fill=\"#ffffff\"/>\n");
    svg.push_str(&format!(
        "<text x=\"{left}\" y=\"28\" font-family=\"sans-serif\" font-size=\"18\" fill=\"#111111\">{}</text>\n",
        xml_escape(title)
    ));
    let n = labels.len().max(1);
    let slot = chart_w / n as f64;
    let bar_w = (slot * 0.65).max(8.0);
    for (i, (label, value)) in labels.iter().zip(values.iter()).enumerate() {
        let bar_h = if *value > 0.0 {
            (*value / max_val) * chart_h
        } else {
            0.0
        };
        let x = left + slot * i as f64 + (slot - bar_w) / 2.0;
        let y = top + chart_h - bar_h;
        svg.push_str(&format!(
            "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{bar_w:.1}\" height=\"{bar_h:.1}\" fill=\"#3b6ea5\" data-label=\"{}\" data-value=\"{value:.4}\"/>\n",
            xml_escape(label)
        ));
        svg.push_str(&format!(
            "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"12\" fill=\"#222222\">{}</text>\n",
            left + slot * i as f64 + slot / 2.0,
            height - 25.0,
            xml_escape(label)
        ));
        svg.push_str(&format!(
            "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"11\" fill=\"#444444\">{:.3}</text>\n",
            left + slot * i as f64 + slot / 2.0,
            y - 6.0,
            value
        ));
    }
    svg.push_str(&format!(
        "<text x=\"{left}\" y=\"{height}\" font-family=\"sans-serif\" font-size=\"11\" fill=\"#555555\">unit: {}</text>\n",
        xml_escape(unit)
    ));
    svg.push_str("</svg>\n");
    svg
}

pub fn render_ascii(title: &str, labels: &[String], values: &[f64], unit: &str) -> String {
    let max_val = values
        .iter()
        .cloned()
        .fold(0.0_f64, f64::max)
        .max(1e-9);
    let mut out = format!("{title} (unit: {unit})\n");
    for (label, value) in labels.iter().zip(values.iter()) {
        let width = if *value > 0.0 {
            ((*value / max_val) * 30.0).round() as usize
        } else {
            2
        };
        out.push_str(&format!(
            "{label:>6} | {} {:.4}\n",
            "#".repeat(width.max(2)),
            value
        ));
    }
    out
}

fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn source_list() -> Vec<Value> {
    SOURCE_PERMISSIONS
        .iter()
        .map(|(name, mode)| {
            json!({
                "name": name,
                "permission_mode": mode,
                "enabled": *mode != "disabled",
                "scrapes_network": false,
            })
        })
        .collect()
}

pub fn sources_value() -> Value {
    json!({
        "object": "sources",
        "sources": source_list(),
        "disabled_sources": ["17lands_api", "17lands_scrape"],
        "scraping": "refused",
        "network": false,
        "python_runtime": false,
    })
}
