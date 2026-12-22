//! P43 — clean-room local-first parity port of Sigmur/MTG_Scanner.
//!
//! Pure-Rust scan pipeline over authored clean-room BMP fixtures: 1-bit/24-bit
//! BMP decode, bitmap-glyph OCR, collector-number/set/language/type parsing,
//! filter-bin mapping (upstream filter configuration shape), a ~2 s/card scan
//! workflow model, batch queue, and upstream-shaped JSON results files.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

pub const PORT_ID: &str = "p43-mtg-scanner";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const ATTRIBUTION: &str = "Clean-room behavior port of Sigmur/MTG_Scanner (MIT) over authored clean-room BMP fixtures; no upstream code, model, image or fixture data copied.";
pub const RESULTS_SCHEMA: &str = "p43-results-v1";
pub const STATE_SCHEMA: &str = "p43-state-v1";
pub const REGRESSION_SCHEMA: &str = "p43-regression-v1";

pub const MIGRATION_SQL: &str = include_str!("../migrations/0001_init.sql");
pub const FIXTURE_SETS: &str = include_str!("../fixtures/sets.json");
pub const FIXTURE_FONT: &str = include_str!("../fixtures/font_5x7.json");
pub const FIXTURE_MANIFEST: &str = include_str!("../fixtures/regression/manifest.json");
pub const ASSET_INDEX: &[u8] = include_bytes!("../assets/index.html");
pub const ASSET_JS: &[u8] = include_bytes!("../assets/app.js");
pub const ASSET_CSS: &[u8] = include_bytes!("../assets/style.css");

pub const MAX_IMAGE_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_IMAGE_AXIS: usize = 12_000;
pub const MAX_IMAGE_PIXELS: usize = 40_000_000;
pub const MAX_FILTER_INDEX: u8 = 15; // upstream SERVO_TRANSMISSION_SIZE = 16
pub const DEFAULT_ANGLE: f64 = -10.0;
pub const NOMINAL_SECONDS_PER_CARD: f64 = 2.0;
pub const WORKFLOW_STATES: [&str; 4] = ["ROLL", "IMAGE_PROCESSING", "FILTER", "DROP"];
/// Stage durations authored from upstream's ~2 sec/card workflow: 0.9 s camera
/// settle + roll/filter/drop motion allowance.
pub const WORKFLOW_STAGE_SECONDS: [f64; 4] = [0.5, 0.9, 0.3, 0.3];
pub const RESERVED_FILTER_LABELS: [&str; 3] = [
    "Lands only",
    "Tokens only",
    "Unreadable - missing extention or totally empty",
];

pub fn fixture_image_entries() -> Vec<(&'static str, &'static [u8])> {
    vec![
        ("images/m20_common.bmp", include_bytes!("../fixtures/images/m20_common.bmp")),
        ("images/dom_mythic.bmp", include_bytes!("../fixtures/images/dom_mythic.bmp")),
        ("images/grn_uncommon_fr.bmp", include_bytes!("../fixtures/images/grn_uncommon_fr.bmp")),
        ("images/znr_land.bmp", include_bytes!("../fixtures/images/znr_land.bmp")),
        ("images/m19_token.bmp", include_bytes!("../fixtures/images/m19_token.bmp")),
        ("images/unreadable.bmp", include_bytes!("../fixtures/images/unreadable.bmp")),
    ]
}

/// Embedded fixture + asset hashes (name, sha256, bytes) for provenance/health.
pub fn fixture_hashes() -> Vec<(String, String, usize)> {
    let mut entries: Vec<(String, &[u8])> = vec![
        ("fixtures/sets.json".into(), FIXTURE_SETS.as_bytes()),
        ("fixtures/font_5x7.json".into(), FIXTURE_FONT.as_bytes()),
        ("fixtures/regression/manifest.json".into(), FIXTURE_MANIFEST.as_bytes()),
        ("assets/index.html".into(), ASSET_INDEX),
        ("assets/app.js".into(), ASSET_JS),
        ("assets/style.css".into(), ASSET_CSS),
    ];
    for (name, bytes) in fixture_image_entries() {
        entries.push((format!("fixtures/{name}"), bytes));
    }
    entries
        .into_iter()
        .map(|(name, bytes)| (name, port_core::sha256_hex(bytes), bytes.len()))
        .collect()
}

pub fn embedded_fixture_bytes(image: &str) -> Option<&'static [u8]> {
    let image = image.trim_start_matches('/');
    fixture_image_entries()
        .into_iter()
        .find(|(name, _)| *name == image || name.strip_prefix("images/") == Some(image))
        .map(|(_, bytes)| bytes)
}

// ---------------------------------------------------------------------------
// Set catalog and OCR text parsing
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SetRecord {
    pub code: String,
    pub name: String,
    pub release_date: String,
    #[serde(default)]
    pub card_count: i64,
}

#[derive(Debug, Deserialize)]
struct SetsDocument {
    sets: Vec<SetRecord>,
}

pub fn parse_sets(raw: &str) -> Result<Vec<SetRecord>> {
    let doc: SetsDocument = serde_json::from_str(raw).context("parse sets fixture")?;
    if doc.sets.is_empty() {
        bail!("sets fixture is empty");
    }
    Ok(doc.sets)
}

pub fn embedded_sets() -> Result<Vec<SetRecord>> {
    parse_sets(FIXTURE_SETS)
}

pub fn known_extensions() -> Result<BTreeSet<String>> {
    Ok(embedded_sets()?
        .into_iter()
        .map(|s| s.code.to_ascii_uppercase())
        .collect())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct CardData {
    pub number: String,
    pub extention: String,
    pub lang: String,
    #[serde(rename = "type")]
    pub card_type: String,
}

impl CardData {
    pub fn is_empty(&self) -> bool {
        self.number.is_empty()
            && self.extention.is_empty()
            && self.lang.is_empty()
            && self.card_type.is_empty()
    }
}

pub fn card_type_name(code: &str) -> Option<&'static str> {
    match code {
        "C" => Some("common"),
        "U" => Some("uncommon"),
        "R" => Some("rare"),
        "M" => Some("mythic rare"),
        "L" => Some("land"),
        "T" => Some("token"),
        "S" => Some("special"),
        "E" => Some("emblem"),
        _ => None,
    }
}

pub fn is_valid_card_type(code: &str) -> bool {
    card_type_name(code).is_some()
}

pub fn is_valid_ext(code: &str, known: &BTreeSet<String>) -> bool {
    let upper = code.to_ascii_uppercase();
    upper.len() == 3 && upper.bytes().all(|b| b.is_ascii_alphanumeric()) && known.contains(&upper)
}

fn clean_ocr_token(token: &str) -> String {
    token
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '/')
        .collect::<String>()
        .to_ascii_uppercase()
}

/// Parse OCR text in the upstream output shape `{number, extention, lang, type}`.
///
/// Upstream tokenizes Tesseract output with regexes for `NNN/NNN`, a single
/// rarity/type code, a set trigram validated against the extension table and
/// `EN`/`FR`. This clean-room tokenizer accepts reordered or noisy tokens while
/// preserving the same output keys, uppercase values, leading collector zeros,
/// and upstream's `extention` spelling.
pub fn parse_ocr(text: &str, known: &BTreeSet<String>) -> CardData {
    let tokens: Vec<String> = text
        .split_whitespace()
        .map(clean_ocr_token)
        .filter(|t| !t.is_empty())
        .collect();
    let mut data = CardData::default();
    let mut consumed: Vec<bool> = vec![false; tokens.len()];

    for (i, token) in tokens.iter().enumerate() {
        if let Some((left, right)) = token.split_once('/') {
            if left.len() >= 2
                && right.len() >= 2
                && left.bytes().all(|b| b.is_ascii_digit())
                && right.bytes().all(|b| b.is_ascii_digit())
            {
                data.number = left.to_string();
                consumed[i] = true;
                break;
            }
        }
    }

    for (i, token) in tokens.iter().enumerate() {
        if consumed[i] {
            continue;
        }
        if data.lang.is_empty() && (token == "EN" || token == "FR") {
            data.lang = token.clone();
            consumed[i] = true;
        } else if data.extention.is_empty() && is_valid_ext(token, known) {
            data.extention = token.clone();
            consumed[i] = true;
        } else if data.card_type.is_empty() && token.len() == 1 && is_valid_card_type(token) {
            data.card_type = token.clone();
            consumed[i] = true;
        }
    }
    data
}

// ---------------------------------------------------------------------------
// Filter mapping configuration (upstream filters config shape)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FilterRule {
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub card_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ext: Option<String>,
}

impl FilterRule {
    pub fn matches(&self, card: &CardData) -> bool {
        let has_rule = self.card_type.is_some() || self.ext.is_some();
        let type_ok = self
            .card_type
            .as_deref()
            .map(|t| t == card.card_type)
            .unwrap_or(true);
        let ext_ok = self
            .ext
            .as_deref()
            .map(|e| e == card.extention)
            .unwrap_or(true);
        has_rule && type_ok && ext_ok
    }

    pub fn label(&self) -> String {
        let mut parts = Vec::new();
        if let Some(t) = &self.card_type {
            parts.push(format!("type={t}"));
        }
        if let Some(e) = &self.ext {
            parts.push(format!("ext={e}"));
        }
        parts.join(" ")
    }
}

pub fn validate_filter_rule(
    index: u8,
    rule: &FilterRule,
    known: &BTreeSet<String>,
) -> Result<FilterRule> {
    if !(3..=MAX_FILTER_INDEX).contains(&index) {
        bail!(
            "filter index {index} is invalid: 0-2 are reserved and custom filters are 3..={MAX_FILTER_INDEX}"
        );
    }
    if rule.card_type.is_none() && rule.ext.is_none() {
        bail!("filter {index} needs at least one of type or ext");
    }
    let card_type = match &rule.card_type {
        Some(raw) => {
            let t = raw.trim().to_ascii_uppercase();
            if !is_valid_card_type(&t) {
                bail!("invalid card type {raw:?}: expected one of C,U,R,M,L,T,S,E");
            }
            Some(t)
        }
        None => None,
    };
    let ext = match &rule.ext {
        Some(raw) => {
            let e = raw.trim().to_ascii_uppercase();
            if !is_valid_ext(&e, known) {
                bail!("invalid extension {raw:?}: not in local set fixture catalog");
            }
            Some(e)
        }
        None => None,
    };
    Ok(FilterRule { card_type, ext })
}

/// Map a parsed card to its upstream filter bin: 0 lands, 1 tokens, 2 unreadable,
/// configured custom bins 3..=15, or `end_of_line` when the extension was read
/// but no filter matches / other data is missing.
pub fn map_filter(card: &CardData, rules: &BTreeMap<u8, FilterRule>) -> (String, String) {
    if card.extention.is_empty() {
        return ("2".into(), RESERVED_FILTER_LABELS[2].into());
    }
    if card.number.is_empty() || card.card_type.is_empty() || card.lang.is_empty() {
        return (
            "end_of_line".into(),
            "Extention read, but no filter assigend or missing other data".into(),
        );
    }
    if card.card_type == "L" {
        return ("0".into(), RESERVED_FILTER_LABELS[0].into());
    }
    if card.card_type == "T" {
        return ("1".into(), RESERVED_FILTER_LABELS[1].into());
    }
    for (index, rule) in rules {
        if rule.matches(card) {
            return (index.to_string(), rule.label());
        }
    }
    (
        "end_of_line".into(),
        "Extention read, but no filter assigend or missing other data".into(),
    )
}

pub fn filters_to_config(rules: &BTreeMap<u8, FilterRule>) -> BTreeMap<String, FilterRule> {
    rules
        .iter()
        .map(|(idx, rule)| (idx.to_string(), rule.clone()))
        .collect()
}

pub fn filters_from_config(
    value: &Value,
    known: &BTreeSet<String>,
) -> Result<BTreeMap<u8, FilterRule>> {
    let mut rules = BTreeMap::new();
    let Some(obj) = value.as_object() else {
        bail!("filters must be an object of index -> rule or null");
    };
    for (key, raw) in obj {
        let index: u8 = key.parse().with_context(|| format!("filter index {key:?}"))?;
        if raw.is_null() {
            continue;
        }
        let rule: FilterRule =
            serde_json::from_value(raw.clone()).with_context(|| format!("filter {index}"))?;
        rules.insert(index, validate_filter_rule(index, &rule, known)?);
    }
    Ok(rules)
}

pub fn config_document(angle: f64, rules: &BTreeMap<u8, FilterRule>) -> Value {
    json!({
        "angle": angle,
        "filters": filters_to_config(rules),
    })
}

pub fn validate_angle(value: &Value) -> Result<f64> {
    let angle = match value {
        Value::Number(n) => n.as_f64().context("angle is not finite")?,
        Value::String(s) => s.trim().parse::<f64>().context("angle must be numeric")?,
        _ => bail!("angle must be a number"),
    };
    if !angle.is_finite() || !(-180.0..=180.0).contains(&angle) {
        bail!("angle must be between -180 and 180");
    }
    Ok(angle)
}

// ---------------------------------------------------------------------------
// Workflow and results files
// ---------------------------------------------------------------------------

pub fn workflow_plan() -> Value {
    let seconds: f64 = WORKFLOW_STAGE_SECONDS.iter().sum();
    json!({
        "states": WORKFLOW_STATES,
        "stage_seconds": WORKFLOW_STAGE_SECONDS,
        "camera_settle_seconds": 0.9,
        "seconds_per_card": seconds,
        "nominal_target_seconds": NOMINAL_SECONDS_PER_CARD,
        "source": "upstream README ~2sec per card + scanner constructor 0.9s camera settle",
    })
}

/// Upstream JSON results file shape: a JSON array of
/// `{number, extention, lang, type}` objects, pretty printed.
pub fn results_json(cards: &[CardData]) -> Result<String> {
    let mut out = serde_json::to_string_pretty(cards)?;
    out.push('\n');
    Ok(out)
}

pub fn write_results_file(path: &Path, cards: &[CardData]) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .with_context(|| format!("create results dir {}", parent.display()))?;
        }
    }
    fs::write(path, results_json(cards)?).with_context(|| format!("write {}", path.display()))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Pure-Rust BMP decode + bitmap glyph OCR
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ImageInfo {
    pub format: String,
    pub width: usize,
    pub height: usize,
    pub bits_per_pixel: u16,
}

#[derive(Debug, Clone)]
pub struct GrayImage {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

impl GrayImage {
    pub fn ink(&self, x: usize, y: usize, threshold: u8) -> bool {
        x < self.width && y < self.height && self.pixels[y * self.width + x] < threshold
    }
}

pub fn validate_image_bytes(bytes: &[u8]) -> Result<ImageInfo> {
    if bytes.len() > MAX_IMAGE_BYTES {
        bail!(
            "image is {} bytes; maximum is {} bytes",
            bytes.len(),
            MAX_IMAGE_BYTES
        );
    }
    if bytes.len() < 54 || &bytes[0..2] != b"BM" {
        bail!("invalid image: expected a BMP (BM) file");
    }
    let dib = u32::from_le_bytes(bytes[14..18].try_into().unwrap());
    if dib < 40 {
        bail!("invalid BMP: unsupported DIB header size {dib}");
    }
    let width_i = i32::from_le_bytes(bytes[18..22].try_into().unwrap());
    let height_i = i32::from_le_bytes(bytes[22..26].try_into().unwrap());
    if width_i <= 0 || height_i == 0 {
        bail!("invalid BMP dimensions: {width_i}x{height_i}");
    }
    let width = width_i as usize;
    let height = height_i.unsigned_abs() as usize;
    if width > MAX_IMAGE_AXIS || height > MAX_IMAGE_AXIS {
        bail!("image dimensions {width}x{height} exceed axis limit {MAX_IMAGE_AXIS}");
    }
    if width.saturating_mul(height) > MAX_IMAGE_PIXELS {
        bail!("image pixels exceed limit {MAX_IMAGE_PIXELS}");
    }
    let bpp = u16::from_le_bytes(bytes[28..30].try_into().unwrap());
    if !matches!(bpp, 1 | 24 | 32) {
        bail!("unsupported BMP bit depth {bpp}: expected 1, 24 or 32");
    }
    let compression = u32::from_le_bytes(bytes[30..34].try_into().unwrap());
    if compression != 0 {
        bail!("unsupported BMP compression {compression}: expected uncompressed");
    }
    let offset = u32::from_le_bytes(bytes[10..14].try_into().unwrap()) as usize;
    let row_stride = ((width * bpp as usize + 31) / 32) * 4;
    if offset > bytes.len() || offset + row_stride * height > bytes.len() {
        bail!("invalid BMP: pixel data is truncated");
    }
    Ok(ImageInfo {
        format: "bmp".into(),
        width,
        height,
        bits_per_pixel: bpp,
    })
}

/// Decode uncompressed 1-bit, 24-bit or 32-bit BMP bytes into grayscale
/// (0 = ink, 255 = paper).
pub fn decode_bmp(bytes: &[u8]) -> Result<GrayImage> {
    let info = validate_image_bytes(bytes)?;
    let width = info.width;
    let height = info.height;
    let bpp = info.bits_per_pixel;
    let offset = u32::from_le_bytes(bytes[10..14].try_into().unwrap()) as usize;
    let height_i = i32::from_le_bytes(bytes[22..26].try_into().unwrap());
    let top_down = height_i < 0;
    let row_stride = ((width * bpp as usize + 31) / 32) * 4;
    if offset > bytes.len() || offset + row_stride * height > bytes.len() {
        bail!("invalid BMP: pixel data is truncated");
    }
    let mut pixels = vec![255u8; width * height];
    for y in 0..height {
        let src_y = if top_down { y } else { height - 1 - y };
        let row_start = offset + src_y * row_stride;
        for x in 0..width {
            let value = match bpp {
                1 => {
                    let byte = bytes[row_start + x / 8];
                    if byte & (0x80 >> (x % 8)) != 0 {
                        0u8
                    } else {
                        255u8
                    }
                }
                24 | 32 => {
                    let step = (bpp / 8) as usize;
                    let p = row_start + x * step;
                    let b = bytes[p] as u32;
                    let g = bytes[p + 1] as u32;
                    let r = bytes[p + 2] as u32;
                    let lum = (r * 299 + g * 587 + b * 114) / 1000;
                    lum.min(255) as u8
                }
                _ => unreachable!(),
            };
            pixels[y * width + x] = value;
        }
    }
    Ok(GrayImage {
        width,
        height,
        pixels,
    })
}

#[derive(Debug, Clone)]
struct Pattern {
    ch: char,
    bits: [bool; 35],
}

#[derive(Debug, Clone)]
pub struct Font {
    patterns: Vec<Pattern>,
}

fn normalize_5x7(
    ink: &dyn Fn(usize, usize) -> bool,
    min_x: usize,
    min_y: usize,
    max_x: usize,
    max_y: usize,
    cell: usize,
) -> [bool; 35] {
    let cell = cell.max(1);
    let mut out = [false; 35];
    for ty in 0..7 {
        for tx in 0..5 {
            let x0 = min_x + tx * cell;
            let y0 = min_y + ty * cell;
            if x0 > max_x || y0 > max_y {
                continue;
            }
            let x1 = (x0 + cell).min(max_x + 1);
            let y1 = (y0 + cell).min(max_y + 1);
            let mut count = 0usize;
            let mut area = 0usize;
            for y in y0..y1 {
                for x in x0..x1 {
                    area += 1;
                    if ink(x, y) {
                        count += 1;
                    }
                }
            }
            out[ty * 5 + tx] = area > 0 && count * 2 >= area;
        }
    }
    out
}

fn trim_bounds(
    ink: &dyn Fn(usize, usize) -> bool,
    min_x: usize,
    max_x: usize,
    min_y: usize,
    max_y: usize,
) -> Option<(usize, usize, usize, usize)> {
    let mut bx0 = usize::MAX;
    let mut bx1 = 0usize;
    let mut by0 = usize::MAX;
    let mut by1 = 0usize;
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            if ink(x, y) {
                bx0 = bx0.min(x);
                bx1 = bx1.max(x);
                by0 = by0.min(y);
                by1 = by1.max(y);
            }
        }
    }
    if bx0 == usize::MAX {
        None
    } else {
        Some((bx0, bx1, by0, by1))
    }
}

pub fn parse_font(raw: &str) -> Result<Font> {
    let map: BTreeMap<String, Vec<String>> =
        serde_json::from_str(raw).context("parse font fixture")?;
    let mut patterns = Vec::new();
    for (key, rows) in map {
        let ch = key.chars().next().context("empty font key")?;
        if ch == ' ' {
            continue;
        }
        let h = rows.len();
        if h == 0 {
            continue;
        }
        let w = rows.iter().map(|r| r.len()).max().unwrap_or(0);
        if w == 0 || w > 32 || h > 32 {
            continue;
        }
        let grid: Vec<Vec<bool>> = rows
            .iter()
            .map(|r| r.chars().map(|c| c == '1').collect())
            .collect();
        let ink = |x: usize, y: usize| -> bool {
            grid.get(y)
                .and_then(|row| row.get(x))
                .copied()
                .unwrap_or(false)
        };
        let Some((x0, x1, y0, y1)) = trim_bounds(&ink, 0, w - 1, 0, h - 1) else {
            continue;
        };
        // Re-sample trimmed glyph into 5x7 with the same normalizer used for OCR;
        // fixture glyphs are authored at native 5x7 resolution (cell = 1).
        let bits = normalize_5x7(&ink, x0, y0, x1, y1, 1);
        patterns.push(Pattern { ch, bits });
    }
    if patterns.is_empty() {
        bail!("font fixture contains no glyphs");
    }
    Ok(Font { patterns })
}

pub fn embedded_font() -> Result<Font> {
    parse_font(FIXTURE_FONT)
}

fn match_glyph(bits: &[bool; 35], font: &Font) -> Option<(char, f64)> {
    let mut best: Option<(char, usize)> = None;
    for pattern in &font.patterns {
        let dist = bits
            .iter()
            .zip(pattern.bits.iter())
            .filter(|(a, b)| a != b)
            .count();
        if best.map(|(_, d)| dist < d).unwrap_or(true) {
            best = Some((pattern.ch, dist));
        }
    }
    let (ch, dist) = best?;
    // Accept a match up to ~20% of the 5x7 cell.
    if dist <= 7 {
        Some((ch, 1.0 - dist as f64 / 35.0))
    } else {
        None
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TextBand {
    pub y: usize,
    pub height: usize,
    pub text: String,
    pub confidence: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OcrResult {
    pub image: ImageInfo,
    pub text: String,
    pub bands: Vec<TextBand>,
    pub confidence: f64,
}

/// Segment dark ink rows into text lines, ink columns into glyphs, and match
/// 5x7 normalized glyphs against the embedded clean-room bitmap font.
pub fn extract_text_bands(gray: &GrayImage, font: &Font, threshold: u8) -> Vec<TextBand> {
    let mut bands = Vec::new();
    let mut y = 0usize;
    while y < gray.height {
        let row_has_ink = (0..gray.width).any(|x| gray.ink(x, y, threshold));
        if !row_has_ink {
            y += 1;
            continue;
        }
        let start = y;
        let mut end = y;
        let mut blank_run = 0usize;
        y += 1;
        while y < gray.height {
            let has_ink = (0..gray.width).any(|x| gray.ink(x, y, threshold));
            if has_ink {
                end = y;
                blank_run = 0;
            } else {
                blank_run += 1;
                if blank_run >= 3 {
                    break;
                }
            }
            y += 1;
        }
        let band_h = end - start + 1;
        let scale = ((band_h as f64 / 7.0).round() as usize).max(1);
        let mut col_has_ink = vec![false; gray.width];
        for x in 0..gray.width {
            col_has_ink[x] = (start..=end).any(|yy| gray.ink(x, yy, threshold));
        }
        let mut runs: Vec<(usize, usize)> = Vec::new();
        let mut x = 0usize;
        while x < gray.width {
            if !col_has_ink[x] {
                x += 1;
                continue;
            }
            let xs = x;
            while x < gray.width && col_has_ink[x] {
                x += 1;
            }
            runs.push((xs, x - 1));
        }
        let mut text = String::new();
        let mut conf_sum = 0.0;
        let mut conf_n = 0usize;
        let mut prev_end: Option<usize> = None;
        for (xs, xe) in runs {
            if let Some(pe) = prev_end {
                let gap = xs.saturating_sub(pe + 1);
                if gap >= 5 * scale {
                    text.push(' ');
                }
            }
            let ink = |x: usize, y: usize| gray.ink(x, y, threshold);
            if let Some((x0, x1, y0, y1)) = trim_bounds(&ink, xs, xe, start, end) {
                let bits = normalize_5x7(&ink, x0, y0, x1, y1, scale);
                if let Some((ch, confidence)) = match_glyph(&bits, font) {
                    text.push(ch);
                    conf_sum += confidence;
                    conf_n += 1;
                } else {
                    text.push('?');
                    conf_n += 1;
                }
                prev_end = Some(xe);
            }
        }
        let text = text.trim().to_string();
        if !text.is_empty() {
            let confidence = if conf_n == 0 { 0.0 } else { conf_sum / conf_n as f64 };
            bands.push(TextBand {
                y: start,
                height: band_h,
                text,
                confidence,
            });
        }
    }
    bands
}

pub fn ocr_bmp(bytes: &[u8], font: &Font, threshold: u8) -> Result<OcrResult> {
    let info = validate_image_bytes(bytes)?;
    let gray = decode_bmp(bytes)?;
    let bands = extract_text_bands(&gray, font, threshold);
    let text = bands
        .iter()
        .map(|b| b.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    let confidence = if bands.is_empty() {
        0.0
    } else {
        bands.iter().map(|b| b.confidence).sum::<f64>() / bands.len() as f64
    };
    Ok(OcrResult {
        image: info,
        text,
        bands,
        confidence,
    })
}

// ---------------------------------------------------------------------------
// Manifest / regression
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
pub struct ExpectedFields {
    pub number: String,
    pub extention: String,
    pub lang: String,
    #[serde(rename = "type")]
    pub card_type: String,
    pub filter_bin: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FixtureCase {
    pub id: String,
    pub image: String,
    pub text: String,
    pub expected: ExpectedFields,
}

#[derive(Debug, Deserialize)]
struct ManifestDoc {
    fixtures: Vec<FixtureCase>,
}

pub fn parse_manifest(raw: &str) -> Result<Vec<FixtureCase>> {
    let doc: ManifestDoc = serde_json::from_str(raw).context("parse regression manifest")?;
    if doc.fixtures.is_empty() {
        bail!("regression manifest is empty");
    }
    for case in &doc.fixtures {
        if case.id.trim().is_empty() || case.image.trim().is_empty() {
            bail!("regression manifest case has empty id/image");
        }
        if embedded_fixture_bytes(&case.image).is_none() {
            bail!("regression manifest references missing fixture {}", case.image);
        }
    }
    Ok(doc.fixtures)
}

pub fn embedded_manifest() -> Result<Vec<FixtureCase>> {
    parse_manifest(FIXTURE_MANIFEST)
}

pub fn run_regression(
    font: &Font,
    known: &BTreeSet<String>,
    rules: &BTreeMap<u8, FilterRule>,
    threshold: u8,
) -> Result<Value> {
    let cases = embedded_manifest()?;
    let mut results = Vec::new();
    let mut passed = 0usize;
    for case in &cases {
        let bytes = embedded_fixture_bytes(&case.image)
            .with_context(|| format!("missing fixture {}", case.image))?;
        let ocr = ocr_bmp(bytes, font, threshold)?;
        let card = parse_ocr(&ocr.text, known);
        let (bin, _label) = map_filter(&card, rules);
        let expected_card = CardData {
            number: case.expected.number.clone(),
            extention: case.expected.extention.clone(),
            lang: case.expected.lang.clone(),
            card_type: case.expected.card_type.clone(),
        };
        let ok = ocr.text == case.text
            && card == expected_card
            && bin == case.expected.filter_bin;
        if ok {
            passed += 1;
        }
        results.push(json!({
            "id": case.id,
            "image": case.image,
            "expected_text": case.text,
            "ocr_text": ocr.text,
            "confidence": ocr.confidence,
            "expected": expected_card,
            "actual": card,
            "filter_bin": bin,
            "expected_filter_bin": case.expected.filter_bin,
            "passed": ok,
            "sha256": port_core::sha256_hex(bytes),
        }));
    }
    Ok(json!({
        "schema": REGRESSION_SCHEMA,
        "total": results.len(),
        "passed": passed,
        "failed": results.len() - passed,
        "cases": results,
    }))
}

// ---------------------------------------------------------------------------
// Base64 (for UI image upload / JSON API)
// ---------------------------------------------------------------------------

pub fn decode_base64(input: &str) -> Result<Vec<u8>> {
    let raw = input.trim();
    let raw = raw.split_once(',').map(|(_, b)| b).unwrap_or(raw);
    let filtered: Vec<u8> = raw
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if filtered.len() % 4 != 0 {
        bail!("invalid base64 length");
    }
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let mut out = Vec::new();
    for chunk in filtered.chunks(4) {
        let pad = chunk.iter().filter(|b| **b == b'=').count();
        if pad > 2 {
            bail!("invalid base64 padding");
        }
        let mut nums = [0u8; 4];
        for (i, b) in chunk.iter().enumerate() {
            nums[i] = if *b == b'=' {
                0
            } else {
                val(*b).context("invalid base64 character")?
            };
        }
        out.push((nums[0] << 2) | (nums[1] >> 4));
        if pad < 2 {
            out.push((nums[1] << 4) | (nums[2] >> 2));
        }
        if pad < 1 {
            out.push((nums[2] << 6) | nums[3]);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
