//! P42 — clean-room MTG card analyzer parity port.
//!
//! Pure domain logic: configuration validation, image signature/dimension limits,
//! a deterministic 1-bit/8-bit/24-bit BMP decoder, clean-room layout and bitmap-glyph
//! extraction, fuzzy name matching with upstream policy constants, printing
//! selection, card text/mana/color/curve/synergy analysis, regression manifest
//! parsing and fixture hashes. No network, no Node/Python/Tesseract runtime.

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::Path;

pub const PORT_ID: &str = "p42-mtg-card-analyzer";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const ATTRIBUTION: &str = "Clean-room behavior port of dills122/MTG-Card-Analyzer (MIT) over authored clean-room BMP fixtures; no upstream code, model, images or JSON copied.";
pub const REPORT_SCHEMA: &str = "p42-report-v1";
pub const MIGRATION_SQL: &str = include_str!("../migrations/0001_init.sql");
pub const FIXTURE_CARDS: &str = include_str!("../fixtures/cards.json");
pub const FIXTURE_FONT: &str = include_str!("../fixtures/font_5x7.json");
pub const FIXTURE_MANIFEST: &str = include_str!("../fixtures/regression/manifest.json");

pub const MAX_IMAGE_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_IMAGE_AXIS: u32 = 12_000;
pub const MAX_IMAGE_PIXELS: u64 = 40_000_000;

pub const FIXTURE_IMAGE_NAMES: &[&str] = &[
    "pacifism_m20.bmp",
    "pacifism_m10.bmp",
    "platinum_angel.bmp",
    "llanowar_elves.bmp",
    "shivan_dragon.bmp",
    "angel_of_sanctions.bmp",
    "unsummon.bmp",
    "fireball.bmp",
    "forest.bmp",
    "thought_reflection.bmp",
];

macro_rules! fixture_image {
    ($name:literal) => {
        (
            concat!("fixtures/images/", $name),
            include_bytes!(concat!("../fixtures/images/", $name)),
        )
    };
}

pub fn fixture_image_entries() -> Vec<(&'static str, &'static [u8])> {
    vec![
        fixture_image!("pacifism_m20.bmp"),
        fixture_image!("pacifism_m10.bmp"),
        fixture_image!("platinum_angel.bmp"),
        fixture_image!("llanowar_elves.bmp"),
        fixture_image!("shivan_dragon.bmp"),
        fixture_image!("angel_of_sanctions.bmp"),
        fixture_image!("unsummon.bmp"),
        fixture_image!("fireball.bmp"),
        fixture_image!("forest.bmp"),
        fixture_image!("thought_reflection.bmp"),
    ]
}

/// `(name, sha256, bytes)` for every embedded fixture.
pub fn fixture_hashes() -> Vec<(String, String, usize)> {
    let mut out = Vec::new();
    for (name, bytes) in [
        ("fixtures/cards.json", FIXTURE_CARDS.as_bytes()),
        ("fixtures/font_5x7.json", FIXTURE_FONT.as_bytes()),
        (
            "fixtures/regression/manifest.json",
            FIXTURE_MANIFEST.as_bytes(),
        ),
    ] {
        out.push((
            name.to_string(),
            port_core::sha256_hex(bytes),
            bytes.len(),
        ));
    }
    for (name, bytes) in fixture_image_entries() {
        out.push((name.to_string(), port_core::sha256_hex(bytes), bytes.len()));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

// ---------------------------------------------------------------------------
// Catalog fixture
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CardRecord {
    pub name: String,
    pub set_code: String,
    pub set_name: String,
    pub collector_number: String,
    pub rarity: String,
    pub mana_cost: String,
    pub mana_value: f64,
    #[serde(default)]
    pub colors: Vec<String>,
    #[serde(default)]
    pub color_identity: Vec<String>,
    pub type_line: String,
    #[serde(default)]
    pub oracle_text: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub price_usd: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CatalogFixture {
    pub schema: String,
    pub source: String,
    pub cards: Vec<CardRecord>,
}

fn valid_card_record(card: &CardRecord) -> Result<()> {
    if normalize_for_match(&card.name).is_empty() {
        bail!("invalid card name");
    }
    if card.set_code.trim().is_empty() {
        bail!("missing set_code for {}", card.name);
    }
    if card.collector_number.trim().is_empty() {
        bail!("missing collector_number for {}", card.name);
    }
    if !(0.0..=100.0).contains(&card.mana_value) {
        bail!("bad mana_value for {}", card.name);
    }
    Ok(())
}

/// Parse and validate a committed/imported catalog document. Also accepts a bare
/// JSON array of card records (user-supplied import shape).
pub fn parse_catalog(raw: &str) -> Result<Vec<CardRecord>> {
    let value: Value = serde_json::from_str(raw).context("catalog is not valid JSON")?;
    let cards: Vec<CardRecord> = if let Some(arr) = value.as_array() {
        serde_json::from_value(Value::Array(arr.clone())).context("invalid card array")?
    } else {
        let fixture: CatalogFixture =
            serde_json::from_value(value).context("invalid catalog object")?;
        if fixture.schema != "p42-cards-fixture-v1" {
            bail!("unsupported catalog schema: {}", fixture.schema);
        }
        fixture.cards
    };
    if cards.is_empty() {
        bail!("catalog contains no cards");
    }
    for card in &cards {
        valid_card_record(card)?;
    }
    Ok(cards)
}

pub fn embedded_catalog() -> Result<Vec<CardRecord>> {
    parse_catalog(FIXTURE_CARDS)
}

/// Normalized name rows used by analysis and the name index.
pub fn unique_names(cards: &[CardRecord]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for card in cards {
        let n = normalize_for_match(&card.name);
        if !n.is_empty() && seen.insert(n) {
            out.push(card.name.clone());
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Config schema (upstream key names + strict types)
// ---------------------------------------------------------------------------

pub const KNOWN_STORAGE_ADAPTERS: &[&str] = &["nedb", "rds"];

pub const CONFIG_KEYS: &[&str] = &[
    "storageAdapter",
    "cardNamesDbPath",
    "cardHashDbPath",
    "localCacheEnabled",
    "collectionEnabled",
    "queryingEnabled",
    "prettyLogging",
    "debugLogging",
];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Config {
    pub storage_adapter: String,
    pub card_names_db_path: String,
    pub card_hash_db_path: String,
    pub local_cache_enabled: bool,
    pub collection_enabled: bool,
    pub querying_enabled: bool,
    pub pretty_logging: bool,
    pub debug_logging: bool,
    pub config_path: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            storage_adapter: "nedb".into(),
            card_names_db_path: String::new(),
            card_hash_db_path: String::new(),
            local_cache_enabled: true,
            collection_enabled: false,
            querying_enabled: false,
            pretty_logging: true,
            debug_logging: false,
            config_path: String::new(),
        }
    }
}

/// Parse an upstream-style config layer with strict type checking and unknown-key
/// rejection. Values are JSON values (file contents or CLI override strings).
pub fn validate_config_layer(value: &Value, label: &str) -> Result<BTreeMap<String, Value>> {
    let obj = value
        .as_object()
        .ok_or_else(|| anyhow!("Invalid {label}: configuration must be a JSON object"))?;
    let mut out = BTreeMap::new();
    for (key, val) in obj {
        match key.as_str() {
            "storageAdapter" => {
                let s = val.as_str().ok_or_else(|| {
                    anyhow!("Invalid {label}: storageAdapter must be a string")
                })?;
                if !KNOWN_STORAGE_ADAPTERS.contains(&s) {
                    bail!(
                        "Invalid storageAdapter \"{s}\". Expected one of: {}",
                        KNOWN_STORAGE_ADAPTERS.join(", ")
                    );
                }
                out.insert(key.clone(), json!(s));
            }
            "cardNamesDbPath" | "cardHashDbPath" => {
                let s = val
                    .as_str()
                    .ok_or_else(|| anyhow!("Invalid {label}: {key} must be a string"))?;
                out.insert(key.clone(), json!(s));
            }
            "localCacheEnabled"
            | "collectionEnabled"
            | "queryingEnabled"
            | "prettyLogging"
            | "debugLogging" => {
                let b = val
                    .as_bool()
                    .ok_or_else(|| anyhow!("Invalid {label}: {key} must be a boolean"))?;
                out.insert(key.clone(), json!(b));
            }
            "configPath" => {
                let s = val
                    .as_str()
                    .ok_or_else(|| anyhow!("Invalid {label}: configPath must be a string"))?;
                out.insert(key.clone(), json!(s));
            }
            other => bail!("Invalid {label}: \"{other}\" is not allowed"),
        }
    }
    Ok(out)
}

pub fn parse_env_bool(raw: &str, label: &str) -> Result<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" => Ok(true),
        "false" | "0" => Ok(false),
        _ => bail!("{label} must be true or false, got \"{raw}\""),
    }
}

pub fn coerce_settable_value(key: &str, raw: &str) -> Result<Value> {
    match key {
        "storageAdapter" => {
            if !KNOWN_STORAGE_ADAPTERS.contains(&raw) {
                bail!(
                    "\"storageAdapter\" must be one of: {} (got \"{raw}\")",
                    KNOWN_STORAGE_ADAPTERS.join(", ")
                );
            }
            Ok(json!(raw))
        }
        "cardNamesDbPath" | "cardHashDbPath" => Ok(json!(raw)),
        "localCacheEnabled"
        | "collectionEnabled"
        | "queryingEnabled"
        | "prettyLogging"
        | "debugLogging" => match raw.trim() {
            "true" => Ok(json!(true)),
            "false" => Ok(json!(false)),
            _ => bail!("\"{key}\" expects true or false, got \"{raw}\""),
        },
        other => bail!(
            "Unknown config key \"{other}\". Known keys: {}",
            CONFIG_KEYS.join(", ")
        ),
    }
}

pub fn config_key_value(config: &Config, key: &str) -> Result<Value> {
    match key {
        "storageAdapter" => Ok(json!(config.storage_adapter)),
        "cardNamesDbPath" => Ok(json!(config.card_names_db_path)),
        "cardHashDbPath" => Ok(json!(config.card_hash_db_path)),
        "localCacheEnabled" => Ok(json!(config.local_cache_enabled)),
        "collectionEnabled" => Ok(json!(config.collection_enabled)),
        "queryingEnabled" => Ok(json!(config.querying_enabled)),
        "prettyLogging" => Ok(json!(config.pretty_logging)),
        "debugLogging" => Ok(json!(config.debug_logging)),
        "configPath" => Ok(json!(config.config_path)),
        other => bail!("Unknown config key \"{other}\""),
    }
}

/// Config file discovery matching upstream: explicit path, `MTG_CONFIG_PATH`,
/// `./mtg.config.json`, then `~/.mtg-card-analyzer/config.json`.
pub fn discover_config_path(explicit: Option<&Path>) -> String {
    if let Some(p) = explicit {
        return p.display().to_string();
    }
    if let Ok(p) = std::env::var("MTG_CONFIG_PATH") {
        if !p.trim().is_empty() {
            return p;
        }
    }
    let cwd = std::env::current_dir().unwrap_or_default().join("mtg.config.json");
    if cwd.is_file() {
        return cwd.display().to_string();
    }
    if let Ok(home) = std::env::var("HOME") {
        let home_cfg = Path::new(&home)
            .join(".mtg-card-analyzer")
            .join("config.json");
        if home_cfg.is_file() {
            return home_cfg.display().to_string();
        }
    }
    String::new()
}

/// Resolve config from environment/file/defaults plus explicit overrides.
/// Returns `(config, source-by-key)`.
pub fn resolve_config(
    explicit_config: Option<&Path>,
    overrides: &BTreeMap<String, Value>,
) -> Result<(Config, BTreeMap<String, String>)> {
    let config_path = discover_config_path(explicit_config);
    let mut layers: Vec<(String, BTreeMap<String, Value>)> = Vec::new();

    let mut env_layer = BTreeMap::new();
    for (env_key, key, boolean) in [
        ("STORAGE_ADAPTER", "storageAdapter", false),
        ("CARD_NAMES_DB_PATH", "cardNamesDbPath", false),
        ("CARD_HASH_DB_PATH", "cardHashDbPath", false),
        ("LOCAL_CACHE_ENABLED", "localCacheEnabled", true),
        ("COLLECTION_ENABLED", "collectionEnabled", true),
        ("QUERYING_ENABLED", "queryingEnabled", true),
        ("PRETTY_LOGGING", "prettyLogging", true),
        ("DEBUG_LOGGING", "debugLogging", true),
    ] {
        if let Ok(raw) = std::env::var(env_key) {
            if raw.trim().is_empty() {
                continue;
            }
            if boolean {
                env_layer.insert(key.to_string(), json!(parse_env_bool(&raw, env_key)?));
            } else {
                env_layer.insert(key.to_string(), json!(raw));
            }
        }
    }
    env_layer = validate_config_layer(&Value::Object(env_layer.into_iter().collect()), "environment")?;

    let mut file_layer = BTreeMap::new();
    if !config_path.is_empty() {
        let path = Path::new(&config_path);
        if path.exists() {
            let meta = fs::metadata(path)
                .with_context(|| format!("Config file at \"{config_path}\" could not be read"))?;
            if !meta.is_file() {
                bail!("Config file at \"{config_path}\" could not be read: not a regular file");
            }
            if meta.len() > 1024 * 1024 {
                bail!("Config file at \"{config_path}\" exceeds the 1048576-byte size limit");
            }
            let raw = fs::read_to_string(path)
                .with_context(|| format!("Config file at \"{config_path}\" could not be read"))?;
            let value: Value = serde_json::from_str(&raw).map_err(|e| {
                anyhow!("Config file at \"{config_path}\" is not valid JSON: {e}")
            })?;
            file_layer = validate_config_layer(&value, &format!("config file at \"{config_path}\""))?;
        }
    }
    layers.push(("file".into(), file_layer));
    layers.push(("env".into(), env_layer));

    let cli_layer = validate_config_layer(
        &Value::Object(overrides.clone().into_iter().collect()),
        "configuration overrides",
    )?;
    layers.push(("cli".into(), cli_layer));

    let mut config = Config {
        config_path,
        ..Config::default()
    };
    let mut sources = BTreeMap::new();
    for key in CONFIG_KEYS {
        sources.insert(key.to_string(), "default".to_string());
    }
    sources.insert("configPath".to_string(), "default".to_string());

    // Precedence low -> high so later layers overwrite.
    for (source, layer) in layers {
        for (key, value) in layer {
            match key.as_str() {
                "storageAdapter" => {
                    config.storage_adapter = value.as_str().unwrap_or("nedb").to_string();
                }
                "cardNamesDbPath" => {
                    config.card_names_db_path = value.as_str().unwrap_or("").to_string();
                }
                "cardHashDbPath" => {
                    config.card_hash_db_path = value.as_str().unwrap_or("").to_string();
                }
                "localCacheEnabled" => {
                    config.local_cache_enabled = value.as_bool().unwrap_or(true);
                }
                "collectionEnabled" => {
                    config.collection_enabled = value.as_bool().unwrap_or(false);
                }
                "queryingEnabled" => {
                    config.querying_enabled = value.as_bool().unwrap_or(false);
                }
                "prettyLogging" => config.pretty_logging = value.as_bool().unwrap_or(true),
                "debugLogging" => config.debug_logging = value.as_bool().unwrap_or(false),
                "configPath" => config.config_path = value.as_str().unwrap_or("").to_string(),
                _ => {}
            }
            if key != "configPath" {
                sources.insert(key, source.clone());
            }
        }
    }
    Ok((config, sources))
}

pub fn config_list_value(config: &Config, sources: &BTreeMap<String, String>) -> Value {
    let mut items = serde_json::Map::new();
    for key in CONFIG_KEYS {
        let value = config_key_value(config, key).unwrap_or(Value::Null);
        let source = sources.get(*key).cloned().unwrap_or_else(|| "default".into());
        items.insert(key.to_string(), json!({"value": value, "source": source}));
    }
    items.insert(
        "configPath".to_string(),
        json!({
            "value": if config.config_path.is_empty() { Value::Null } else { json!(config.config_path) },
            "source": if config.config_path.is_empty() { "default" } else { "file" }
        }),
    );
    json!({"config": items, "storage_adapter": config.storage_adapter})
}

/// Write one config key to the active config file, preserving other keys.
pub fn write_config_value(
    explicit_config: Option<&Path>,
    key: &str,
    raw_value: &str,
) -> Result<(String, Value)> {
    if !CONFIG_KEYS.contains(&key) {
        bail!(
            "Unknown config key \"{key}\". Known keys: {}",
            CONFIG_KEYS.join(", ")
        );
    }
    let value = coerce_settable_value(key, raw_value)?;
    let target = {
        let existing = discover_config_path(explicit_config);
        if !existing.is_empty() {
            existing
        } else if let Some(p) = explicit_config {
            p.display().to_string()
        } else if let Ok(p) = std::env::var("MTG_CONFIG_PATH") {
            if p.trim().is_empty() {
                std::env::current_dir()?.join("mtg.config.json").display().to_string()
            } else {
                p
            }
        } else {
            std::env::current_dir()?.join("mtg.config.json").display().to_string()
        }
    };
    let path = Path::new(&target);
    let mut doc = Value::Object(Default::default());
    if path.exists() {
        let raw = fs::read_to_string(path)?;
        doc = serde_json::from_str(&raw)
            .map_err(|e| anyhow!("Config file at \"{target}\" is not valid JSON: {e}"))?;
        validate_config_layer(&doc, &format!("config file at \"{target}\""))?;
    }
    let obj = doc
        .as_object_mut()
        .ok_or_else(|| anyhow!("Config file at \"{target}\" is not a JSON object"))?;
    obj.insert(key.to_string(), value.clone());
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
    fs::write(&tmp, format!("{}\n", serde_json::to_string_pretty(&doc)?))?;
    fs::rename(&tmp, path)?;
    Ok((target, value))
}

// ---------------------------------------------------------------------------
// Image validation and BMP decode
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ImageInfo {
    pub format: String,
    pub width: u32,
    pub height: u32,
    pub bytes: usize,
}

fn read_u16_le(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(o)?, *b.get(o + 1)?]))
}
fn read_u32_le(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes([
        *b.get(o)?,
        *b.get(o + 1)?,
        *b.get(o + 2)?,
        *b.get(o + 3)?,
    ]))
}
fn read_i32_le(b: &[u8], o: usize) -> Option<i32> {
    Some(i32::from_le_bytes([
        *b.get(o)?,
        *b.get(o + 1)?,
        *b.get(o + 2)?,
        *b.get(o + 3)?,
    ]))
}
fn read_u32_be(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_be_bytes([
        *b.get(o)?,
        *b.get(o + 1)?,
        *b.get(o + 2)?,
        *b.get(o + 3)?,
    ]))
}
fn read_u16_be(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*b.get(o)?, *b.get(o + 1)?]))
}

fn jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut i = 2usize;
    while i + 3 < bytes.len() {
        if bytes[i] != 0xFF {
            i += 1;
            continue;
        }
        let mut marker = bytes[i + 1];
        while marker == 0xFF && i + 2 < bytes.len() {
            i += 1;
            marker = bytes[i + 1];
        }
        i += 2;
        if marker == 0xD8 || marker == 0xD9 || (0xD0..=0xD7).contains(&marker) {
            continue;
        }
        if marker == 0xDA || marker == 0x00 {
            break;
        }
        let len = read_u16_le(bytes, i)? as usize;
        if len < 2 {
            return None;
        }
        let is_sof = matches!(
            marker,
            0xC0 | 0xC1 | 0xC2 | 0xC3 | 0xC5 | 0xC6 | 0xC7 | 0xC9 | 0xCA | 0xCB | 0xCD | 0xCE | 0xCF
        );
        if is_sof {
            let h = read_u16_be(bytes, i + 3)? as u32;
            let w = read_u16_be(bytes, i + 5)? as u32;
            return Some((w, h));
        }
        i += len;
    }
    None
}

/// Validate an image by signature and dimensions before decoding.
pub fn validate_image_bytes(bytes: &[u8]) -> Result<ImageInfo> {
    if bytes.len() > MAX_IMAGE_BYTES {
        bail!(
            "bad_image: input exceeds the 32 MiB size limit ({} bytes)",
            bytes.len()
        );
    }
    if bytes.len() < 8 {
        bail!("bad_image: file is too small to identify an image");
    }
    let (format, width, height) = if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        let (w, h) = jpeg_dimensions(bytes)
            .ok_or_else(|| anyhow!("bad_image: could not read JPEG dimensions"))?;
        ("JPEG", w, h)
    } else if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        if bytes.len() < 24 || &bytes[12..16] != b"IHDR" {
            bail!("bad_image: malformed PNG header");
        }
        let w = read_u32_be(bytes, 16).ok_or_else(|| anyhow!("bad_image: malformed PNG"))?;
        let h = read_u32_be(bytes, 20).ok_or_else(|| anyhow!("bad_image: malformed PNG"))?;
        ("PNG", w, h)
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        let w = read_u16_le(bytes, 6).ok_or_else(|| anyhow!("bad_image: malformed GIF"))? as u32;
        let h = read_u16_le(bytes, 8).ok_or_else(|| anyhow!("bad_image: malformed GIF"))? as u32;
        ("GIF", w, h)
    } else if bytes.starts_with(b"BM") {
        if bytes.len() < 30 {
            bail!("bad_image: malformed BMP header");
        }
        let dib = read_u32_le(bytes, 14).ok_or_else(|| anyhow!("bad_image: malformed BMP"))?;
        if dib < 40 {
            bail!("bad_image: unsupported BMP header size {dib}");
        }
        let w = read_i32_le(bytes, 18).ok_or_else(|| anyhow!("bad_image: malformed BMP"))?;
        let h = read_i32_le(bytes, 22).ok_or_else(|| anyhow!("bad_image: malformed BMP"))?;
        let bpp = read_u16_le(bytes, 28).ok_or_else(|| anyhow!("bad_image: malformed BMP"))?;
        if !matches!(bpp, 1 | 8 | 24 | 32) {
            bail!("bad_image: unsupported BMP bit depth {bpp}");
        }
        if w <= 0 || h == 0 {
            bail!("bad_image: invalid BMP dimensions {w}x{h}");
        }
        ("BMP", w as u32, h.unsigned_abs())
    } else {
        bail!("bad_image: unsupported image format (expected JPEG, PNG, GIF, or BMP)");
    };
    if width == 0 || height == 0 {
        bail!("bad_image: invalid dimensions {width}x{height}");
    }
    if width > MAX_IMAGE_AXIS || height > MAX_IMAGE_AXIS {
        bail!(
            "bad_image: dimensions {width}x{height} exceed the 12000-pixel axis limit"
        );
    }
    if width as u64 * height as u64 > MAX_IMAGE_PIXELS {
        bail!(
            "bad_image: dimensions {width}x{height} exceed the 40-megapixel limit"
        );
    }
    Ok(ImageInfo {
        format: format.to_string(),
        width,
        height,
        bytes: bytes.len(),
    })
}

#[derive(Clone, Debug)]
pub struct GrayImage {
    pub width: usize,
    pub height: usize,
    /// 0 = black, 255 = white, row-major top-down.
    pub pixels: Vec<u8>,
}

impl GrayImage {
    pub fn ink(&self, x: usize, y: usize) -> bool {
        self.pixels[y * self.width + x] < 128
    }
}

/// Decode a 1/8/24/32-bit uncompressed BMP. JPEG/PNG/GIF pass validation but
/// are not OCR-decoded by this clean-room lightweight recognizer.
pub fn decode_bmp(bytes: &[u8]) -> Result<GrayImage> {
    if !bytes.starts_with(b"BM") {
        bail!("bad_image: not a BMP file");
    }
    let offset = read_u32_le(bytes, 10).ok_or_else(|| anyhow!("bad_image: malformed BMP"))? as usize;
    let dib = read_u32_le(bytes, 14).ok_or_else(|| anyhow!("bad_image: malformed BMP"))? as usize;
    if dib < 40 {
        bail!("bad_image: unsupported BMP header size {dib}");
    }
    let w_i = read_i32_le(bytes, 18).ok_or_else(|| anyhow!("bad_image: malformed BMP"))?;
    let h_i = read_i32_le(bytes, 22).ok_or_else(|| anyhow!("bad_image: malformed BMP"))?;
    let planes = read_u16_le(bytes, 26).ok_or_else(|| anyhow!("bad_image: malformed BMP"))?;
    let bpp = read_u16_le(bytes, 28).ok_or_else(|| anyhow!("bad_image: malformed BMP"))?;
    let compression = read_u32_le(bytes, 30).ok_or_else(|| anyhow!("bad_image: malformed BMP"))?;
    let colors_used = read_u32_le(bytes, 46).unwrap_or(0) as usize;
    if planes != 1 {
        bail!("bad_image: unsupported BMP plane count {planes}");
    }
    if compression != 0 {
        bail!("bad_image: compressed BMP is not supported");
    }
    if !matches!(bpp, 1 | 8 | 24 | 32) {
        bail!("bad_image: unsupported BMP bit depth {bpp}");
    }
    if w_i <= 0 || h_i == 0 {
        bail!("bad_image: invalid BMP dimensions");
    }
    let width = w_i as usize;
    let height = h_i.unsigned_abs() as usize;
    let top_down = h_i < 0;
    let stride = ((width * bpp as usize + 31) / 32) * 4;
    let needed = offset
        .checked_add(stride.checked_mul(height).ok_or_else(|| anyhow!("bad_image: BMP too large"))?)
        .ok_or_else(|| anyhow!("bad_image: BMP too large"))?;
    if bytes.len() < needed {
        bail!("bad_image: truncated BMP pixel data");
    }

    let palette: Vec<[u8; 3]> = if bpp <= 8 {
        let count = if colors_used == 0 { 1usize << bpp } else { colors_used };
        if count > 256 {
            bail!("bad_image: invalid BMP palette size {count}");
        }
        let pal_off = 14 + dib;
        if pal_off + count * 4 > bytes.len() {
            bail!("bad_image: truncated BMP palette");
        }
        let mut pal = Vec::with_capacity(count);
        for i in 0..count {
            let base = pal_off + i * 4;
            pal.push([bytes[base + 2], bytes[base + 1], bytes[base]]);
        }
        pal
    } else {
        Vec::new()
    };

    let mut pixels = vec![0u8; width * height];
    for out_y in 0..height {
        let src_row = if top_down { out_y } else { height - 1 - out_y };
        let row = &bytes[offset + src_row * stride..offset + (src_row + 1) * stride];
        for x in 0..width {
            let luma: u8 = match bpp {
                1 => {
                    let bit = (row[x / 8] >> (7 - (x % 8))) & 1;
                    let rgb = palette.get(bit as usize).copied().unwrap_or([255, 255, 255]);
                    ((rgb[0] as u32 * 77 + rgb[1] as u32 * 150 + rgb[2] as u32 * 29) >> 8) as u8
                }
                8 => {
                    let idx = row[x] as usize;
                    let rgb = palette.get(idx).copied().unwrap_or([255, 255, 255]);
                    ((rgb[0] as u32 * 77 + rgb[1] as u32 * 150 + rgb[2] as u32 * 29) >> 8) as u8
                }
                24 => {
                    let b = row[x * 3] as u32;
                    let g = row[x * 3 + 1] as u32;
                    let r = row[x * 3 + 2] as u32;
                    ((r * 77 + g * 150 + b * 29) >> 8) as u8
                }
                _ => {
                    let b = row[x * 4] as u32;
                    let g = row[x * 4 + 1] as u32;
                    let r = row[x * 4 + 2] as u32;
                    ((r * 77 + g * 150 + b * 29) >> 8) as u8
                }
            };
            pixels[out_y * width + x] = luma;
        }
    }
    Ok(GrayImage {
        width,
        height,
        pixels,
    })
}

/// Deterministic local image fingerprint: 8x8 dHash over 9x8 block averages.
pub fn image_dhash(gray: &GrayImage) -> String {
    let mut sampled = [[0u32; 9]; 8];
    for (y, row) in sampled.iter_mut().enumerate() {
        for (x, cell) in row.iter_mut().enumerate() {
            let sx0 = x * gray.width / 9;
            let sx1 = ((x + 1) * gray.width / 9).max(sx0 + 1).min(gray.width);
            let sy0 = y * gray.height / 8;
            let sy1 = ((y + 1) * gray.height / 8).max(sy0 + 1).min(gray.height);
            let mut sum = 0u64;
            let mut count = 0u64;
            for sy in sy0..sy1 {
                for sx in sx0..sx1 {
                    sum += gray.pixels[sy * gray.width + sx] as u64;
                    count += 1;
                }
            }
            *cell = if count > 0 { (sum / count) as u32 } else { 0 };
        }
    }
    let mut bits: u64 = 0;
    let mut idx = 0;
    for row in sampled {
        for x in 0..8 {
            if row[x] > row[x + 1] {
                bits |= 1 << idx;
            }
            idx += 1;
        }
    }
    format!("{bits:016x}")
}

// ---------------------------------------------------------------------------
// Clean-room layout + bitmap-glyph OCR
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Font {
    glyphs: HashMap<char, Vec<Vec<bool>>>,
}

#[derive(Clone, Debug)]
struct GlyphTemplate {
    ch: char,
    rows: usize,
    cols: usize,
    bits: Vec<bool>,
}

pub fn parse_font(raw: &str) -> Result<Font> {
    let map: HashMap<String, Vec<String>> =
        serde_json::from_str(raw).context("invalid font fixture")?;
    let mut glyphs = HashMap::new();
    for (k, rows) in map {
        let Some(ch) = k.chars().next() else { continue };
        if rows.len() != 7 {
            bail!("font glyph {k:?} must have 7 rows");
        }
        let mut grid = Vec::new();
        for r in rows {
            if r.chars().count() != 5 {
                bail!("font glyph {k:?} rows must be 5 columns");
            }
            grid.push(r.chars().map(|c| c == '1').collect::<Vec<bool>>());
        }
        glyphs.insert(ch, grid);
    }
    Ok(Font { glyphs })
}

fn trim_glyph(grid: &[Vec<bool>]) -> (usize, usize, Vec<bool>) {
    let (mut r0, mut r1, mut c0, mut c1) = (usize::MAX, 0usize, usize::MAX, 0usize);
    for (r, row) in grid.iter().enumerate() {
        for (c, &v) in row.iter().enumerate() {
            if v {
                r0 = r0.min(r);
                r1 = r1.max(r);
                c0 = c0.min(c);
                c1 = c1.max(c);
            }
        }
    }
    if r0 == usize::MAX {
        return (0, 0, Vec::new());
    }
    let rows = r1 - r0 + 1;
    let cols = c1 - c0 + 1;
    let mut bits = Vec::with_capacity(rows * cols);
    for r in r0..=r1 {
        for c in c0..=c1 {
            bits.push(grid[r][c]);
        }
    }
    (rows, cols, bits)
}

fn templates(font: &Font) -> Vec<GlyphTemplate> {
    let mut out = Vec::new();
    for (&ch, grid) in &font.glyphs {
        if ch == ' ' {
            continue;
        }
        let (rows, cols, bits) = trim_glyph(grid);
        if rows > 0 && cols > 0 {
            out.push(GlyphTemplate { ch, rows, cols, bits });
        }
    }
    out
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct TextBand {
    pub y0: usize,
    pub y1: usize,
    pub x0: usize,
    pub x1: usize,
    pub text: String,
    pub confidence: f64,
}

#[derive(Clone, Debug, PartialEq)]
struct Component {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
    pixels: Vec<(usize, usize)>,
}

fn connected_components(gray: &GrayImage, y0: usize, y1: usize, x_lo: usize, x_hi: usize) -> Vec<Component> {
    let h = y1 - y0;
    let w = x_hi.saturating_sub(x_lo);
    if w == 0 || h == 0 {
        return Vec::new();
    }
    let mut seen = vec![false; w * h];
    let mut comps = Vec::new();
    let mut stack = Vec::new();
    for sy in 0..h {
        for sx in 0..w {
            if seen[sy * w + sx] || !gray.ink(x_lo + sx, y0 + sy) {
                continue;
            }
            seen[sy * w + sx] = true;
            stack.push((sx, sy));
            let (mut cx0, mut cy0, mut cx1, mut cy1) = (sx, sy, sx, sy);
            let mut pixels = Vec::new();
            while let Some((x, y)) = stack.pop() {
                pixels.push((x_lo + x, y0 + y));
                cx0 = cx0.min(x);
                cy0 = cy0.min(y);
                cx1 = cx1.max(x);
                cy1 = cy1.max(y);
                for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let nx = x as i32 + dx;
                        let ny = y as i32 + dy;
                        if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                            continue;
                        }
                        let (nx, ny) = (nx as usize, ny as usize);
                        if !seen[ny * w + nx] && gray.ink(x_lo + nx, y0 + ny) {
                            seen[ny * w + nx] = true;
                            stack.push((nx, ny));
                        }
                    }
                }
            }
            comps.push(Component {
                x0: x_lo + cx0,
                y0: y0 + cy0,
                x1: x_lo + cx1,
                y1: y0 + cy1,
                pixels,
            });
        }
    }
    comps
}

fn recognize_glyph(
    comp: &Component,
    templates: &[GlyphTemplate],
) -> Option<(char, f64)> {
    let bw = comp.x1 - comp.x0 + 1;
    let bh = comp.y1 - comp.y0 + 1;
    if bw == 0 || bh == 0 {
        return None;
    }
    let mut ink_set: BTreeSet<(usize, usize)> = BTreeSet::new();
    for &(x, y) in &comp.pixels {
        ink_set.insert((x - comp.x0, y - comp.y0));
    }
    let actual_density = comp.pixels.len() as f64 / (bw * bh) as f64;
    let actual_ratio = (bw as f64 / bh as f64).ln();
    let mut best: Option<(char, f64, usize)> = None;
    for tpl in templates {
        // Sample the component bounding box onto the trimmed template grid.
        let mut matches = 0usize;
        let total = tpl.rows * tpl.cols;
        let mut tpl_ones = 0usize;
        for &b in &tpl.bits {
            if b {
                tpl_ones += 1;
            }
        }
        for ty in 0..tpl.rows {
            let sy0 = ty * bh / tpl.rows;
            let sy1 = ((ty + 1) * bh / tpl.rows).max(sy0 + 1).min(bh);
            for tx in 0..tpl.cols {
                let sx0 = tx * bw / tpl.cols;
                let sx1 = ((tx + 1) * bw / tpl.cols).max(sx0 + 1).min(bw);
                let mut has_ink = false;
                'sample: for y in sy0..sy1 {
                    for x in sx0..sx1 {
                        if ink_set.contains(&(x, y)) {
                            has_ink = true;
                            break 'sample;
                        }
                    }
                }
                if has_ink == tpl.bits[ty * tpl.cols + tx] {
                    matches += 1;
                }
            }
        }
        let cell_score = matches as f64 / total as f64;
        let tpl_ratio = (tpl.cols as f64 / tpl.rows as f64).ln();
        let aspect_factor = (1.0 - (actual_ratio - tpl_ratio).abs()).max(0.0);
        let tpl_density = tpl_ones as f64 / total as f64;
        let density_factor = (1.0 - (actual_density - tpl_density).abs() * 2.0).max(0.0);
        let score = cell_score * aspect_factor * density_factor;
        // Prefer higher score; break ties deterministically by char/total cells.
        let better = match &best {
            None => true,
            Some((bch, bscore, btotal)) => {
                score > *bscore + 1e-9
                    || ((score - *bscore).abs() <= 1e-9
                        && (*btotal > total || (*btotal == total && tpl.ch < *bch)))
            }
        };
        if better {
            best = Some((tpl.ch, score, total));
        }
    }
    best.map(|(ch, score, _)| (ch, score))
}

/// Extract horizontal text bands with per-glyph bitmap recognition.
pub fn extract_text_bands(gray: &GrayImage, font: &Font) -> Vec<TextBand> {
    if gray.width < 8 || gray.height < 8 {
        return Vec::new();
    }
    let margin = 4usize;
    let x_lo = margin.min(gray.width.saturating_sub(1));
    let x_hi = gray.width.saturating_sub(margin).max(x_lo + 1);
    let width = x_hi - x_lo;
    let min_row_ink = ((width / 50) as usize).max(6);

    let mut row_counts = vec![0usize; gray.height];
    for (y, count) in row_counts.iter_mut().enumerate() {
        let mut c = 0;
        for x in x_lo..x_hi {
            if gray.ink(x, y) {
                c += 1;
            }
        }
        *count = c;
    }
    // Find row runs with enough ink, merging tiny gaps.
    let mut raw_runs: Vec<(usize, usize)> = Vec::new();
    let mut start: Option<usize> = None;
    for y in 0..gray.height {
        if row_counts[y] >= min_row_ink {
            if start.is_none() {
                start = Some(y);
            }
        } else if let Some(s) = start {
            raw_runs.push((s, y));
            start = None;
        }
    }
    if let Some(s) = start {
        raw_runs.push((s, gray.height));
    }
    let mut bands_runs: Vec<(usize, usize)> = Vec::new();
    for run in raw_runs {
        if let Some(last) = bands_runs.last_mut() {
            if run.0 <= last.1 + 2 {
                last.1 = run.1;
                continue;
            }
        }
        bands_runs.push(run);
    }
    let tpls = templates(font);
    let mut out = Vec::new();
    for (y0, y1) in bands_runs {
        if y1 - y0 < 8 {
            continue; // border / rule lines
        }
        let mut comps = connected_components(gray, y0, y1, x_lo, x_hi);
        if comps.is_empty() {
            continue;
        }
        comps.sort_by_key(|c| (c.x0, c.y0));
        // Merge components whose x-ranges overlap or nearly touch (e.g. broken strokes).
        let mut clusters: Vec<Component> = Vec::new();
        for comp in comps {
            let merge = clusters
                .last()
                .map(|last| comp.x0 <= last.x1 + 1 && comp.y0 <= last.y1 + 2 && comp.y1 + 2 >= last.y0)
                .unwrap_or(false);
            if merge {
                let last = clusters.last_mut().unwrap();
                last.x0 = last.x0.min(comp.x0);
                last.y0 = last.y0.min(comp.y0);
                last.x1 = last.x1.max(comp.x1);
                last.y1 = last.y1.max(comp.y1);
                last.pixels.extend(comp.pixels);
            } else {
                clusters.push(comp);
            }
        }
        let heights: Vec<usize> = clusters.iter().map(|c| c.y1 - c.y0 + 1).collect();
        let mut sorted_h = heights.clone();
        sorted_h.sort_unstable();
        let median_h = sorted_h[sorted_h.len() / 2] as f64;
        let space_gap = (median_h * 0.35).max(2.0);
        let mut text = String::new();
        let mut conf_sum = 0.0;
        let mut conf_count = 0usize;
        let mut prev_x1: Option<usize> = None;
        for cluster in &clusters {
            if let Some(px1) = prev_x1 {
                let gap = cluster.x0.saturating_sub(px1 + 1);
                if gap as f64 > space_gap && !text.ends_with(' ') {
                    text.push(' ');
                }
            }
            if let Some((ch, score)) = recognize_glyph(cluster, &tpls) {
                if score >= 0.55 {
                    text.push(ch);
                    conf_sum += score;
                    conf_count += 1;
                } else {
                    text.push('?');
                    conf_sum += score;
                    conf_count += 1;
                }
            }
            prev_x1 = Some(cluster.x1);
        }
        let x0 = clusters.iter().map(|c| c.x0).min().unwrap_or(x_lo);
        let x1 = clusters.iter().map(|c| c.x1).max().unwrap_or(x_lo);
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if !text.is_empty() {
            out.push(TextBand {
                y0,
                y1,
                x0,
                x1,
                text,
                confidence: if conf_count > 0 { conf_sum / conf_count as f64 } else { 0.0 },
            });
        }
    }
    out.sort_by_key(|b| b.y0);
    out
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ExtractedCard {
    pub title_text: String,
    pub type_line: String,
    pub set_code: String,
    pub collector_number: String,
    pub rarity: String,
    pub bands: Vec<String>,
    pub ocr_confidence: f64,
}

pub fn normalize_collector_number(raw: &str) -> String {
    let s = raw.trim().to_ascii_uppercase();
    let trimmed = s.trim_start_matches('0');
    if trimmed.is_empty() {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

fn rarity_from_letter(letter: &str) -> Option<String> {
    match letter.to_ascii_uppercase().as_str() {
        "C" => Some("common".into()),
        "U" => Some("uncommon".into()),
        "R" => Some("rare".into()),
        "M" => Some("mythic".into()),
        "S" => Some("special".into()),
        "B" => Some("bonus".into()),
        _ => None,
    }
}

fn parse_collector_line(line: &str) -> Option<(String, String, String)> {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    if tokens.len() < 2 {
        return None;
    }
    let set_code = tokens[0].to_ascii_uppercase();
    if set_code.len() < 2
        || set_code.len() > 5
        || !set_code.chars().all(|c| c.is_ascii_alphanumeric())
    {
        return None;
    }
    let number = tokens[1].to_ascii_uppercase();
    if number.is_empty() || number.len() > 8 {
        return None;
    }
    let has_digit = number.chars().any(|c| c.is_ascii_digit());
    if !has_digit {
        return None;
    }
    let rarity = tokens
        .get(2)
        .and_then(|t| rarity_from_letter(t))
        .unwrap_or_default();
    Some((set_code, number, rarity))
}

/// Classify extracted text bands into title, type line and collector line.
pub fn extract_card_fields(bands: &[TextBand]) -> ExtractedCard {
    if bands.is_empty() {
        return ExtractedCard {
            title_text: String::new(),
            type_line: String::new(),
            set_code: String::new(),
            collector_number: String::new(),
            rarity: String::new(),
            bands: Vec::new(),
            ocr_confidence: 0.0,
        };
    }
    let mut collector_idx: Option<usize> = None;
    let mut collector_parse: Option<(String, String, String)> = None;
    for (idx, band) in bands.iter().enumerate().rev() {
        if let Some(parsed) = parse_collector_line(&band.text) {
            collector_idx = Some(idx);
            collector_parse = Some(parsed);
            break;
        }
    }
    let title_band = &bands[0];
    let type_line = if bands.len() >= 3 {
        bands[1].text.clone()
    } else if bands.len() == 2 && collector_idx != Some(1) {
        bands[1].text.clone()
    } else {
        String::new()
    };
    let (set_code, collector_number, rarity) = match collector_parse {
        Some((s, n, r)) => (s, n, r),
        None => (String::new(), String::new(), String::new()),
    };
    let conf_values: Vec<f64> = bands
        .iter()
        .enumerate()
        .filter(|(idx, _)| Some(*idx) != collector_idx)
        .map(|(_, b)| b.confidence)
        .collect();
    let ocr_confidence = if conf_values.is_empty() {
        0.0
    } else {
        conf_values.iter().sum::<f64>() / conf_values.len() as f64
    };
    ExtractedCard {
        title_text: title_band.text.clone(),
        type_line,
        set_code,
        collector_number,
        rarity,
        bands: bands.iter().map(|b| b.text.clone()).collect(),
        ocr_confidence,
    }
}

// ---------------------------------------------------------------------------
// Name normalization, matching and analysis
// ---------------------------------------------------------------------------

/// Upstream `cleanString(...).toUpperCase().trim()`: strip extra spaces,
/// newlines and punctuation (keeping alphanumerics and spaces), uppercase.
pub fn normalize_for_match(text: &str) -> String {
    let mut cleaned = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            cleaned.push(ch.to_ascii_uppercase());
        } else {
            cleaned.push(' ');
        }
    }
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn name_aliases(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let trimmed = name.trim();
    if !trimmed.is_empty() {
        out.push(trimmed.to_string());
    }
    for part in name.split("//") {
        let p = part.trim();
        if !p.is_empty() && !out.iter().any(|x| x == p) {
            out.push(p.to_string());
        }
    }
    if out.is_empty() {
        out.push(name.to_string());
    }
    out
}

pub fn build_name_index(names: &[String]) -> BTreeMap<String, String> {
    let mut canonical: BTreeMap<String, String> = BTreeMap::new();
    let mut canonical_names: BTreeSet<String> = BTreeSet::new();
    for record in names {
        let norm = normalize_for_match(record);
        if norm.is_empty() {
            continue;
        }
        canonical_names.insert(norm.clone());
        canonical.entry(norm).or_insert_with(|| record.clone());
    }
    let mut alias_owners: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for record in names {
        for alias in name_aliases(record).into_iter().skip(1) {
            let norm = normalize_for_match(&alias);
            if !norm.is_empty() {
                alias_owners.entry(norm).or_default().insert(record.clone());
            }
        }
    }
    for (norm, owners) in alias_owners {
        if owners.len() == 1 && !canonical_names.contains(&norm) {
            let owner = owners.into_iter().next().unwrap();
            canonical.entry(norm).or_insert(owner);
        }
    }
    canonical
}

fn bigrams(s: &str) -> Vec<String> {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() < 2 {
        return vec![s.to_string()];
    }
    let mut out = Vec::with_capacity(chars.len() - 1);
    for w in chars.windows(2) {
        out.push(w.iter().collect());
    }
    out
}

/// Dice coefficient over bigrams, matching `string-similarity.compareTwoStrings`.
pub fn dice_similarity(left: &str, right: &str) -> f64 {
    if left == right {
        return 1.0;
    }
    if left.is_empty() || right.is_empty() {
        return 0.0;
    }
    let a = bigrams(left);
    let b = bigrams(right);
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let mut counts: HashMap<&str, i32> = HashMap::new();
    for g in &a {
        *counts.entry(g.as_str()).or_insert(0) += 1;
    }
    let mut intersection = 0i32;
    for g in &b {
        if let Some(c) = counts.get_mut(g.as_str()) {
            if *c > 0 {
                *c -= 1;
                intersection += 1;
            }
        }
    }
    (2 * intersection) as f64 / (a.len() + b.len()) as f64
}

fn round4(v: f64) -> f64 {
    (v * 10_000.0).round() / 10_000.0
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct MatchPolicy {
    pub high_confidence: f64,
    pub min_confidence: f64,
    pub max_matches: usize,
    pub disambiguation_min_top_percent: f64,
    pub disambiguation_min_top_first_token_similarity: f64,
    pub disambiguation_max_score_delta: f64,
    pub disambiguation_min_first_token_similarity: f64,
    pub disambiguation_max_first_token_drop: f64,
}

impl Default for MatchPolicy {
    fn default() -> Self {
        Self {
            high_confidence: 0.95,
            min_confidence: 0.70,
            max_matches: 5,
            disambiguation_min_top_percent: 0.80,
            disambiguation_min_top_first_token_similarity: 0.60,
            disambiguation_max_score_delta: 0.12,
            disambiguation_min_first_token_similarity: 0.40,
            disambiguation_max_first_token_drop: 0.15,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct NameMatch {
    pub name: String,
    pub percentage: f64,
    pub score: f64,
    pub first_token_similarity: f64,
    pub query: String,
}

fn tokenize(text: &str) -> Vec<String> {
    text.split_whitespace().map(|s| s.to_string()).collect()
}

pub fn match_names(
    queries: &[String],
    name_index: &BTreeMap<String, String>,
    policy: &MatchPolicy,
) -> Vec<NameMatch> {
    let mut unique_queries: Vec<String> = Vec::new();
    for q in queries {
        let norm = normalize_for_match(q);
        if !norm.is_empty() && !unique_queries.contains(&norm) {
            unique_queries.push(norm);
        }
    }
    if unique_queries.is_empty() || name_index.is_empty() {
        return Vec::new();
    }
    let mut best_by_name: BTreeMap<String, NameMatch> = BTreeMap::new();
    for query in &unique_queries {
        let q_tokens = tokenize(query);
        for (norm_name, canonical_name) in name_index {
            let percentage = if norm_name == query {
                1.0
            } else {
                let p = dice_similarity(query, norm_name);
                if p < 0.5 {
                    continue;
                }
                p
            };
            let c_tokens = tokenize(norm_name);
            let first_token_similarity = if q_tokens.is_empty() || c_tokens.is_empty() {
                0.0
            } else {
                dice_similarity(&q_tokens[0], &c_tokens[0])
            };
            let token_coverage = if q_tokens.is_empty() || c_tokens.is_empty() {
                0.0
            } else {
                let total: f64 = q_tokens
                    .iter()
                    .map(|qt| {
                        c_tokens
                            .iter()
                            .map(|ct| dice_similarity(qt, ct))
                            .fold(0.0, f64::max)
                    })
                    .sum();
                total / q_tokens.len() as f64
            };
            let score = round4(
                percentage * 0.6 + token_coverage * 0.3 + first_token_similarity * 0.1,
            );
            let candidate = NameMatch {
                name: canonical_name.clone(),
                percentage: round4(percentage),
                score,
                first_token_similarity: round4(first_token_similarity),
                query: query.clone(),
            };
            let replace = match best_by_name.get(canonical_name) {
                None => true,
                Some(current) => {
                    let c_eligible = candidate.percentage >= policy.min_confidence;
                    let cur_eligible = current.percentage >= policy.min_confidence;
                    (c_eligible && !cur_eligible)
                        || (c_eligible == cur_eligible
                            && (candidate.score > current.score
                                || (candidate.score == current.score
                                    && candidate.percentage > current.percentage)))
                }
            };
            if replace {
                best_by_name.insert(canonical_name.clone(), candidate);
            }
        }
    }
    let mut ranked: Vec<NameMatch> = best_by_name
        .into_values()
        .filter(|m| m.percentage >= policy.min_confidence)
        .collect();
    ranked.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                b.percentage
                    .partial_cmp(&a.percentage)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| a.name.cmp(&b.name))
    });
    // Ambiguity narrowing from upstream title matcher.
    if let Some(top) = ranked.first() {
        let top_tokens = tokenize(&top.query);
        if top_tokens.len() >= 2
            && top.percentage >= policy.disambiguation_min_top_percent
            && top.first_token_similarity >= policy.disambiguation_min_top_first_token_similarity
        {
            let floor = (top.first_token_similarity - policy.disambiguation_max_first_token_drop)
                .max(policy.disambiguation_min_first_token_similarity);
            let best_score = top.score;
            ranked.retain(|c| {
                c.score >= best_score - policy.disambiguation_max_score_delta
                    && c.first_token_similarity >= floor
            });
        }
    }
    ranked.truncate(policy.max_matches);
    ranked
}

/// Parse card mana cost into generic/colored/hybrid pips and mana value.
pub fn parse_mana_cost(cost: &str) -> Value {
    let mut generic = 0u32;
    let mut pips: BTreeMap<String, u32> = BTreeMap::new();
    let mut hybrid: Vec<String> = Vec::new();
    let mut x_symbols = 0u32;
    let mut mana_value = 0.0f64;
    let mut colors: BTreeSet<String> = BTreeSet::new();
    let mut rest = cost;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else { break };
        let sym = after[..end].trim().to_ascii_uppercase();
        rest = &after[end + 1..];
        if sym.is_empty() {
            continue;
        }
        if sym.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(n) = sym.parse::<u32>() {
                generic += n;
                mana_value += n as f64;
            }
        } else if sym == "X" {
            x_symbols += 1;
        } else if sym.contains('/') {
            hybrid.push(sym.clone());
            mana_value += 1.0;
            for part in sym.split('/') {
                if part.len() == 1 && "WUBRG".contains(part) {
                    colors.insert(part.to_string());
                }
            }
        } else if sym == "C" || sym == "S" {
            *pips.entry(sym).or_insert(0) += 1;
            mana_value += 1.0;
        } else if sym.chars().all(|c| "WUBRG".contains(c)) {
            for c in sym.chars() {
                let key = c.to_string();
                *pips.entry(key.clone()).or_insert(0) += 1;
                colors.insert(key);
            }
            mana_value += 1.0;
        } else {
            // Unknown symbol: count as one generic mana for value stability.
            mana_value += 1.0;
        }
    }
    let color_order = ["W", "U", "B", "R", "G"];
    let color_vec: Vec<String> = color_order
        .iter()
        .filter(|c| colors.contains(**c))
        .map(|c| c.to_string())
        .collect();
    let total_pips: u32 = pips.values().sum::<u32>()
        + hybrid.len() as u32
        + x_symbols
        + generic;
    json!({
        "mana_cost": cost,
        "generic": generic,
        "colored_pips": pips,
        "hybrid": hybrid,
        "x_symbols": x_symbols,
        "total_pips": total_pips,
        "mana_value": mana_value,
        "colors": color_vec
    })
}

const KEYWORDS: &[&str] = &[
    "Flying",
    "First strike",
    "Double strike",
    "Deathtouch",
    "Defender",
    "Enchant",
    "Equip",
    "Flash",
    "Haste",
    "Hexproof",
    "Indestructible",
    "Lifelink",
    "Menace",
    "Protection",
    "Reach",
    "Trample",
    "Vigilance",
    "Ward",
    "Embalm",
    "Eternalize",
    "Aftermath",
    "Cycling",
    "Kicker",
    "Flashback",
    "Scry",
    "Tutor",
];

pub fn detect_keywords(oracle_text: &str) -> Vec<String> {
    let lower = oracle_text.to_ascii_lowercase();
    let mut out = Vec::new();
    for kw in KEYWORDS {
        if kw.eq_ignore_ascii_case("Tutor") {
            if lower.contains("search your library") {
                out.push((*kw).to_string());
            }
            continue;
        }
        // Match keyword as a word/phrase.
        let needle = kw.to_ascii_lowercase();
        if lower.contains(&needle) {
            out.push((*kw).to_string());
        }
    }
    out
}

pub fn derive_themes(card: &CardRecord) -> Vec<String> {
    let text = card.oracle_text.to_ascii_lowercase();
    let type_line = card.type_line.to_ascii_lowercase();
    let mut tags: BTreeSet<String> = BTreeSet::new();
    for t in [
        "creature",
        "artifact",
        "enchantment",
        "instant",
        "sorcery",
        "planeswalker",
        "land",
    ] {
        if type_line.contains(t) {
            tags.insert(t.to_string());
        }
    }
    if text.contains("flying") {
        tags.insert("evasion".into());
    }
    if text.contains("lifelink") || (text.contains("gain") && text.contains("life")) {
        tags.insert("lifegain".into());
    }
    if text.contains("exile") {
        tags.insert("exile".into());
    }
    if text.contains("destroy") || text.contains("damage") {
        tags.insert("removal".into());
    }
    if text.contains("draw") && text.contains("card") {
        tags.insert("card-draw".into());
    }
    if text.contains("add {") || text.contains("{t}: add") {
        tags.insert("mana".into());
    }
    if text.contains("counter") {
        tags.insert("counters".into());
    }
    if text.contains("token") {
        tags.insert("tokens".into());
    }
    if text.contains("search your library") {
        tags.insert("tutor".into());
    }
    tags.into_iter().collect()
}

/// Card text/mana/color/curve/synergy analysis derived from fixture metadata.
pub fn analyze_card(card: &CardRecord) -> Value {
    let mana = parse_mana_cost(&card.mana_cost);
    let keywords = detect_keywords(&card.oracle_text);
    let themes = derive_themes(card);
    let words = card
        .oracle_text
        .split_whitespace()
        .filter(|w| !w.is_empty())
        .count();
    let lines = if card.oracle_text.is_empty() {
        0
    } else {
        card.oracle_text.lines().count()
    };
    let mut colors = card.colors.clone();
    colors.sort();
    let mut identity = card.color_identity.clone();
    identity.sort();
    let classification = if identity.is_empty() {
        "colorless"
    } else if identity.len() == 1 {
        "monocolor"
    } else {
        "multicolor"
    };
    let bucket = if card.mana_value >= 7.0 {
        "7+".to_string()
    } else {
        format!("{}", card.mana_value.floor() as i64)
    };
    json!({
        "name": card.name,
        "set_code": card.set_code,
        "set_name": card.set_name,
        "collector_number": card.collector_number,
        "rarity": card.rarity,
        "mana_cost": card.mana_cost,
        "mana_value": card.mana_value,
        "colors": colors,
        "color_identity": identity,
        "type_line": card.type_line,
        "oracle_text": card.oracle_text,
        "keywords": card.keywords,
        "text_analysis": {
            "word_count": words,
            "line_count": lines,
            "char_count": card.oracle_text.chars().count(),
            "keywords": keywords,
            "themes": themes
        },
        "mana_analysis": mana,
        "color_analysis": {
            "colors": colors,
            "color_identity": identity,
            "classification": classification,
            "pip_counts": mana.get("colored_pips").cloned().unwrap_or(json!({}))
        },
        "curve": {
            "mana_value": card.mana_value,
            "bucket": bucket
        },
        "synergy": {
            "themes": themes,
            "keywords": keywords,
            "color_identity": identity,
            "type_line": card.type_line
        }
    })
}

/// Batch curve/color/type aggregates plus pairwise synergy ranking.
pub fn batch_summary(cards: &[CardRecord]) -> Value {
    let mut buckets: BTreeMap<String, u64> = BTreeMap::new();
    for b in ["0", "1", "2", "3", "4", "5", "6", "7+"] {
        buckets.insert(b.to_string(), 0);
    }
    let mut color_counts: BTreeMap<String, u64> = BTreeMap::new();
    let mut type_counts: BTreeMap<String, u64> = BTreeMap::new();
    let mut mv_sum = 0.0f64;
    for card in cards {
        let key = if card.mana_value >= 7.0 {
            "7+".to_string()
        } else {
            format!("{}", card.mana_value.floor() as i64)
        };
        *buckets.entry(key).or_insert(0) += 1;
        mv_sum += card.mana_value;
        if card.color_identity.is_empty() {
            *color_counts.entry("colorless".into()).or_insert(0) += 1;
        } else {
            for c in &card.color_identity {
                *color_counts.entry(c.clone()).or_insert(0) += 1;
            }
        }
        let kind = card
            .type_line
            .split_whitespace()
            .next()
            .unwrap_or("unknown")
            .to_ascii_lowercase();
        *type_counts.entry(kind).or_insert(0) += 1;
    }
    let mut pairs: Vec<Value> = Vec::new();
    for i in 0..cards.len() {
        for j in (i + 1)..cards.len() {
            let a = &cards[i];
            let b = &cards[j];
            let ka: BTreeSet<String> = detect_keywords(&a.oracle_text).into_iter().collect();
            let kb: BTreeSet<String> = detect_keywords(&b.oracle_text).into_iter().collect();
            let ta: BTreeSet<String> = derive_themes(a).into_iter().collect();
            let tb: BTreeSet<String> = derive_themes(b).into_iter().collect();
            let ca: BTreeSet<String> = a.color_identity.iter().cloned().collect();
            let cb: BTreeSet<String> = b.color_identity.iter().cloned().collect();
            let shared_kw: Vec<String> = ka.intersection(&kb).cloned().collect();
            let shared_themes: Vec<String> = ta.intersection(&tb)
                .filter(|t| {
                    !["creature", "artifact", "enchantment", "instant", "sorcery", "planeswalker", "land"]
                        .contains(&t.as_str())
                })
                .cloned()
                .collect();
            let shared_colors: Vec<String> = ca.intersection(&cb).cloned().collect();
            let mut score = 0.0;
            if !ka.is_empty() {
                score += 0.4 * shared_kw.len() as f64 / ka.len().max(kb.len()) as f64;
            }
            if !ta.is_empty() {
                score += 0.3 * shared_themes.len() as f64 / ta.len().max(tb.len()) as f64;
            }
            if !ca.is_empty() && !cb.is_empty() {
                score += 0.2 * shared_colors.len() as f64 / ca.len().max(cb.len()) as f64;
            }
            if a.type_line.split_whitespace().next() == b.type_line.split_whitespace().next() {
                score += 0.1;
            }
            if score > 0.0 {
                pairs.push(json!({
                    "a": a.name,
                    "b": b.name,
                    "score": (score * 1000.0).round() / 1000.0,
                    "shared_keywords": shared_kw,
                    "shared_themes": shared_themes,
                    "shared_colors": shared_colors
                }));
            }
        }
    }
    pairs.sort_by(|a, b| {
        b.get("score")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0)
            .partial_cmp(&a.get("score").and_then(|v| v.as_f64()).unwrap_or(0.0))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                a.get("a")
                    .and_then(|v| v.as_str())
                    .cmp(&b.get("a").and_then(|v| v.as_str()))
            })
    });
    pairs.truncate(10);
    json!({
        "card_count": cards.len(),
        "mana_curve": {
            "buckets": buckets,
            "average_mana_value": if cards.is_empty() { 0.0 } else { (mv_sum / cards.len() as f64 * 100.0).round() / 100.0 }
        },
        "color_counts": color_counts,
        "type_counts": type_counts,
        "synergy_pairs": pairs
    })
}

// ---------------------------------------------------------------------------
// Full scan pipeline over catalog records
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PrintingView {
    pub name: String,
    pub set_code: String,
    pub set_name: String,
    pub collector_number: String,
    pub rarity: String,
    pub verified: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PipelineResult {
    pub info: ImageInfo,
    pub extracted: ExtractedCard,
    pub matches: Vec<NameMatch>,
    pub matched_name: Option<String>,
    pub verified_printing: bool,
    pub printing: Option<PrintingView>,
    pub printings: Vec<PrintingView>,
    pub decision: String,
    pub card: Option<CardRecord>,
    pub fingerprint: String,
}

fn collector_eq(a: &str, b: &str) -> bool {
    normalize_collector_number(a) == normalize_collector_number(b)
}

/// Run the clean-room pipeline on image bytes using the supplied names and
/// printings (normally loaded from the local SQLite store).
pub fn run_pipeline(
    bytes: &[u8],
    names: &[String],
    printings: &[CardRecord],
    font: &Font,
) -> Result<PipelineResult> {
    let info = validate_image_bytes(bytes)?;
    if info.format != "BMP" {
        bail!(
            "unsupported_decode: clean-room recognizer decodes BMP fixture images; {} passed validation only",
            info.format
        );
    }
    let gray = decode_bmp(bytes)?;
    let bands = extract_text_bands(&gray, font);
    let extracted = extract_card_fields(&bands);
    let index = build_name_index(names);
    let policy = MatchPolicy::default();
    let queries = vec![extracted.title_text.clone()];
    let matches = match_names(&queries, &index, &policy);

    let matched_name = matches.first().map(|m| m.name.clone());
    let mut printing_views = Vec::new();
    let mut chosen_printings: Vec<CardRecord> = Vec::new();
    if let Some(name) = &matched_name {
        let norm = normalize_for_match(name);
        for card in printings {
            if normalize_for_match(&card.name) == norm {
                let verified = !extracted.set_code.is_empty()
                    && !extracted.collector_number.is_empty()
                    && card.set_code.eq_ignore_ascii_case(&extracted.set_code)
                    && collector_eq(&card.collector_number, &extracted.collector_number);
                printing_views.push(PrintingView {
                    name: card.name.clone(),
                    set_code: card.set_code.clone(),
                    set_name: card.set_name.clone(),
                    collector_number: card.collector_number.clone(),
                    rarity: card.rarity.clone(),
                    verified,
                });
                if verified {
                    chosen_printings.push(card.clone());
                }
            }
        }
        printing_views.sort_by(|a, b| {
            b.verified
                .cmp(&a.verified)
                .then_with(|| a.set_code.cmp(&b.set_code))
                .then_with(|| collector_eq(&a.collector_number, &b.collector_number).cmp(&true).reverse())
        });
    }
    let top_confident = matches
        .first()
        .map(|m| m.percentage >= policy.high_confidence)
        .unwrap_or(false);
    let verified_printing = chosen_printings.len() == 1
        && matches.len() >= 1
        && top_confident
        && printing_views.iter().filter(|p| p.verified).count() == 1;
    let verified_view = printing_views.iter().find(|p| p.verified).cloned();
    let decision = if matches.is_empty() {
        "unknown"
    } else if matches.len() == 1 && verified_printing {
        "matched"
    } else {
        "needs_attention"
    }
    .to_string();
    let card = if verified_printing {
        chosen_printings.into_iter().next()
    } else if let Some(name) = &matched_name {
        let norm = normalize_for_match(name);
        printings
            .iter()
            .find(|c| normalize_for_match(&c.name) == norm)
            .cloned()
    } else {
        None
    };
    Ok(PipelineResult {
        info,
        extracted,
        matches,
        matched_name,
        verified_printing,
        printing: verified_view,
        printings: printing_views,
        decision,
        card,
        fingerprint: image_dhash(&gray),
    })
}

/// Build the `p42-report-v1` scan report document.
pub fn scan_report(
    file_path: &str,
    sha256: &str,
    result: &PipelineResult,
    duration_ms: u128,
    debug: bool,
) -> Value {
    let card_analysis = result.card.as_ref().map(analyze_card);
    let mut report = json!({
        "schema": REPORT_SCHEMA,
        "file": file_path,
        "sha256": sha256,
        "image": result.info,
        "fingerprint": {
            "algorithm": "p42-dhash-8x8-v1",
            "value": result.fingerprint
        },
        "extracted": result.extracted,
        "ocr": {
            "engine": "clean-room-bitmap-glyph-5x7",
            "confidence": result.extracted.ocr_confidence,
            "bands": result.extracted.bands
        },
        "matches": result.matches,
        "matched_name": result.matched_name,
        "printings": result.printings,
        "verified_printing": result.verified_printing,
        "printing": result.printing,
        "decision": result.decision,
        "card": card_analysis,
        "duration_ms": duration_ms as u64,
        "attribution": ATTRIBUTION
    });
    if debug {
        report["debug"] = json!({
            "title_text": result.extracted.title_text,
            "type_line": result.extracted.type_line,
            "set_code": result.extracted.set_code,
            "collector_number": result.extracted.collector_number,
            "rarity": result.extracted.rarity,
            "match_scores": result.matches.iter().map(|m| json!({
                "name": m.name, "percentage": m.percentage, "score": m.score,
                "first_token_similarity": m.first_token_similarity
            })).collect::<Vec<_>>()
        });
    }
    report
}

/// Pretty scan output compatible with upstream's block shape.
pub fn format_pretty_scan(report: &Value) -> String {
    let name = report
        .get("matched_name")
        .and_then(|v| v.as_str())
        .unwrap_or("Unknown card");
    let printings = report
        .get("printings")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut sets: Vec<String> = Vec::new();
    let mut printing_labels: Vec<String> = Vec::new();
    for p in &printings {
        let set_name = p
            .get("set_name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if !set_name.is_empty() && !sets.contains(&set_name) {
            sets.push(set_name);
        }
        let label = format!(
            "{} #{}",
            p.get("set_code").and_then(|v| v.as_str()).unwrap_or("?"),
            p.get("collector_number").and_then(|v| v.as_str()).unwrap_or("?")
        );
        let verified = p.get("verified").and_then(|v| v.as_bool()).unwrap_or(false);
        printing_labels.push(format!(
            "{label} ({})",
            if verified { "verified" } else { "unverified" }
        ));
    }
    let sets_text = if sets.is_empty() {
        "No set match".to_string()
    } else {
        sets.join(", ")
    };
    let printing_line = if printing_labels.is_empty() {
        String::new()
    } else {
        format!("\n   Printings: {}", printing_labels.join(", "))
    };
    let card = report.get("card");
    let analysis_line = match card {
        Some(c) => format!(
            "\n   Mana: {} (MV {}) | Colors: {} | Type: {}",
            c.get("mana_cost").and_then(|v| v.as_str()).unwrap_or(""),
            c.get("mana_value")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0),
            c.get("color_identity")
                .and_then(|v| v.as_array())
                .map(|a| a
                    .iter()
                    .filter_map(|x| x.as_str())
                    .collect::<Vec<_>>()
                    .join(""))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "C".into()),
            c.get("type_line").and_then(|v| v.as_str()).unwrap_or("")
        ),
        None => String::new(),
    };
    format!("Scan results\n\n1. {name}\n   Sets: {sets_text}{printing_line}{analysis_line}")
}

// ---------------------------------------------------------------------------
// Regression manifest
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FixtureCase {
    pub id: String,
    pub image: String,
    pub expected_name: String,
    pub expected_title_text: String,
    pub expected_type_line: String,
    pub expected_set_code: String,
    pub expected_collector_number: String,
    pub expected_rarity: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RegressionManifest {
    pub schema: String,
    pub fixtures: Vec<FixtureCase>,
}

pub fn parse_manifest(raw: &str) -> Result<Vec<FixtureCase>> {
    let doc: RegressionManifest = serde_json::from_str(raw).context("invalid manifest JSON")?;
    if doc.schema != "p42-regression-manifest-v1" {
        bail!("unsupported manifest schema: {}", doc.schema);
    }
    if doc.fixtures.is_empty() {
        bail!("manifest contains no fixtures");
    }
    Ok(doc.fixtures)
}

pub fn embedded_manifest() -> Result<Vec<FixtureCase>> {
    parse_manifest(FIXTURE_MANIFEST)
}

pub fn embedded_fixture_bytes(image: &str) -> Option<&'static [u8]> {
    let trimmed = image.trim_start_matches("fixtures/");
    for (name, bytes) in fixture_image_entries() {
        if name.trim_start_matches("fixtures/images/") == trimmed.trim_start_matches("images/")
            || name == trimmed
        {
            return Some(bytes);
        }
    }
    None
}

/// Decode standard base64 (with `=` padding, ignoring ASCII whitespace).
pub fn decode_base64(input: &str) -> Result<Vec<u8>> {
    fn val(c: u8) -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let clean: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if clean.len() % 4 != 0 {
        bail!("bad_request: invalid base64 length");
    }
    let mut out = Vec::with_capacity(clean.len() / 4 * 3);
    for chunk in clean.chunks(4) {
        let mut vals = [0u8; 4];
        let mut pad = 0usize;
        for (i, &c) in chunk.iter().enumerate() {
            if c == b'=' {
                if i < 2 {
                    bail!("bad_request: invalid base64 padding");
                }
                pad += 1;
                vals[i] = 0;
            } else {
                if pad > 0 {
                    bail!("bad_request: invalid base64 padding");
                }
                vals[i] = val(c).ok_or_else(|| anyhow!("bad_request: invalid base64 character"))?;
            }
        }
        out.push((vals[0] << 2) | (vals[1] >> 4));
        if pad < 2 {
            out.push((vals[1] << 4) | (vals[2] >> 2));
        }
        if pad == 0 {
            out.push((vals[2] << 6) | vals[3]);
        }
    }
    Ok(out)
}

pub fn fixture_file_hash(path: &Path) -> Result<String> {
    let bytes = fs::read(path).with_context(|| format!("read {}", path.display()))?;
    Ok(port_core::sha256_hex(&bytes))
}

#[cfg(test)]
mod tests;
