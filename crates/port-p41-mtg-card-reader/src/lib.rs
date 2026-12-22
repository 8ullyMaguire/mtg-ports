//! P41 — clean-room single-binary parity port of TrifectaIII/MTG-Card-Reader (P41a)
//! and TrifectaIII/MTG-Card-Reader-Web (P41b): local card database, pure-Rust image
//! decode/hash/keypoint recognition (no OpenCV/Python/OCR model), card-region
//! detection, fixture OCR-token recognition, collection/decklist workflow, scan
//! history and provenance.
//!
//! Data comes only from committed synthetic clean-room fixtures and user-supplied
//! files/imports. No network client, no scraping, no invented upstream card data.

use anyhow::{anyhow, bail, Context, Result};
use crate::image::{
    base64_encode, compute_phash, decode_data_uri, decode_image_bytes, detect_card_region,
    halve_if_wide, index_image, match_descriptors, phash_distance, phash_from_hex,
    prepare_probe, DecodedImage, Region,
};
use port_core::{open_db, record_provenance, sha256_hex, VERSION};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub mod image;

pub const PORT_ID: &str = "p41-mtg-card-reader";
pub const DEFAULT_MIN_MATCHES: i64 = 8;
pub const DEFAULT_MIN_CONFIDENCE: f64 = 0.5;
const DEFAULT_LIMIT: i64 = 100;
const MAX_LIMIT: i64 = 1000;

const FIXTURE_SETS: &[u8] = include_bytes!("../fixtures/sets.json");
const FIXTURE_CARDS: &[u8] = include_bytes!("../fixtures/cards.json");
const FIXTURE_IMAGE_ALPHA: &[u8] = include_bytes!("../fixtures/images/fixture_alpha.png");
const FIXTURE_IMAGE_BETA: &[u8] = include_bytes!("../fixtures/images/fixture_beta.png");
const FIXTURE_IMAGE_GAMMA: &[u8] = include_bytes!("../fixtures/images/fixture_gamma.png");
const FIXTURE_IMAGE_DELTA: &[u8] = include_bytes!("../fixtures/images/fixture_delta.png");
const MIGRATION_INIT: &str = include_str!("../migrations/0001_init.sql");

pub const EMBEDDED_IMAGES: &[(&str, &[u8])] = &[
    ("images/fixture_alpha.png", FIXTURE_IMAGE_ALPHA),
    ("images/fixture_beta.png", FIXTURE_IMAGE_BETA),
    ("images/fixture_gamma.png", FIXTURE_IMAGE_GAMMA),
    ("images/fixture_delta.png", FIXTURE_IMAGE_DELTA),
];

pub fn embedded_image(name: &str) -> Option<&'static [u8]> {
    EMBEDDED_IMAGES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, bytes)| *bytes)
}

pub fn fixture_hashes() -> Vec<(String, String, usize)> {
    let mut out: Vec<(String, String, usize)> = vec![
        (
            "fixtures/sets.json".to_string(),
            sha256_hex(FIXTURE_SETS),
            FIXTURE_SETS.len(),
        ),
        (
            "fixtures/cards.json".to_string(),
            sha256_hex(FIXTURE_CARDS),
            FIXTURE_CARDS.len(),
        ),
    ];
    for (name, bytes) in EMBEDDED_IMAGES {
        out.push((
            format!("fixtures/{name}"),
            sha256_hex(bytes),
            bytes.len(),
        ));
    }
    out
}

// ---------------------------------------------------------------------------
// Records and helpers
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct CardRecord {
    pub id: i64,
    pub sfid: String,
    pub name: String,
    pub set_code: String,
    pub set_name: String,
    pub collector_number: String,
    pub phash: String,
    pub descriptors: Vec<u64>,
    pub keypoints: i64,
    pub ocr_tokens: Vec<String>,
    pub image_sha256: String,
    pub origin: String,
}

impl CardRecord {
    pub fn summary_json(&self) -> Value {
        json!({
            "id": self.id,
            "sfid": self.sfid,
            "name": self.name,
            "set_code": self.set_code,
            "set_name": self.set_name,
            "collector_number": self.collector_number,
            "ocr_tokens": self.ocr_tokens,
            "image_sha256": self.image_sha256,
            "origin": self.origin,
        })
    }

    pub fn detail_json(&self, image_mime: Option<String>, has_image: bool) -> Value {
        let mut v = self.summary_json();
        if let Some(obj) = v.as_object_mut() {
            obj.insert("phash".into(), json!(self.phash));
            obj.insert("keypoints".into(), json!(self.keypoints));
            obj.insert("descriptors_count".into(), json!(self.descriptors.len()));
            obj.insert("has_image".into(), json!(has_image));
            obj.insert("image_mime".into(), json!(image_mime));
            obj.insert("provenance".into(), json!("cards row + image hashed in provenance.jsonl"));
        }
        v
    }
}

#[derive(Debug, Clone, Default)]
pub struct ListQuery {
    pub q: Option<String>,
    pub set: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct RecognitionOptions {
    pub set_filter: Option<String>,
    pub min_matches: i64,
    pub min_confidence: f64,
}

impl Default for RecognitionOptions {
    fn default() -> Self {
        RecognitionOptions {
            set_filter: None,
            min_matches: DEFAULT_MIN_MATCHES,
            min_confidence: DEFAULT_MIN_CONFIDENCE,
        }
    }
}

#[derive(Debug, Clone)]
struct Candidate {
    card: CardRecord,
    match_count: i64,
    confidence: f64,
    phash_distance: i64,
}

#[derive(Debug, Clone)]
struct Recognition {
    status: String,
    mode: String,
    reason: Option<String>,
    confidence: f64,
    match_count: i64,
    keypoints: i64,
    phash: String,
    phash_distance: Option<i64>,
    card: Option<CardRecord>,
    candidates: Vec<Candidate>,
    region: Option<Region>,
    width: Option<usize>,
    height: Option<usize>,
    image_sha256: String,
    image_mime: Option<String>,
    ocr_text: Option<String>,
}

fn round4(v: f64) -> f64 {
    (v * 10000.0).round() / 10000.0
}

fn normalize_text(s: &str) -> String {
    let mut out = String::new();
    let mut last_space = true;
    for ch in s.to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            last_space = false;
        } else if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    out.trim().to_string()
}

fn validate_limit(limit: Option<i64>, default: i64) -> Result<(i64, i64)> {
    let lim = limit.unwrap_or(default);
    if lim <= 0 || lim > MAX_LIMIT {
        bail!("bad_query: limit must be between 1 and {MAX_LIMIT}");
    }
    Ok((lim, 0))
}

fn validate_paging(query: &ListQuery, default: i64) -> Result<(i64, i64)> {
    let lim = query.limit.unwrap_or(default);
    if lim <= 0 || lim > MAX_LIMIT {
        bail!("bad_query: limit must be between 1 and {MAX_LIMIT}");
    }
    let off = query.offset.unwrap_or(0);
    if off < 0 {
        bail!("bad_query: offset must be >= 0");
    }
    Ok((lim, off))
}

fn parse_descriptors(raw: &str) -> Vec<u64> {
    serde_json::from_str::<Vec<u64>>(raw).unwrap_or_default()
}

fn row_to_card(row: &rusqlite::Row<'_>) -> rusqlite::Result<CardRecord> {
    let desc_json: String = row.get(6)?;
    let ocr_json: String = row.get(8)?;
    Ok(CardRecord {
        id: row.get(0)?,
        sfid: row.get(1)?,
        name: row.get(2)?,
        set_code: row.get(3)?,
        set_name: row.get(4)?,
        collector_number: row.get(5)?,
        phash: row.get(7)?,
        descriptors: parse_descriptors(&desc_json),
        keypoints: row.get(9)?,
        ocr_tokens: serde_json::from_str(&ocr_json).unwrap_or_default(),
        image_sha256: row.get(10)?,
        origin: row.get(11)?,
    })
}

const CARD_SELECT: &str = "SELECT id, sfid, name, set_code, set_name, collector_number, descriptors_json, phash, ocr_tokens, keypoints, image_sha256, origin FROM cards";

// ---------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------

pub struct App {
    pub conn: Connection,
    pub data_dir: PathBuf,
}

impl App {
    pub fn open(data_dir: &Path) -> Result<App> {
        fs::create_dir_all(data_dir)?;
        let _ = fs::set_permissions(data_dir, fs::Permissions::from_mode(0o700));
        let conn = open_db(data_dir, &[("0001_init", MIGRATION_INIT)])?;
        let mut app = App {
            conn,
            data_dir: data_dir.to_path_buf(),
        };
        app.seed_if_empty()?;
        Ok(app)
    }

    fn meta_get(&self, key: &str) -> Option<String> {
        self.conn
            .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
            .optional()
            .ok()
            .flatten()
    }

    fn seed_if_empty(&mut self) -> Result<()> {
        if self.meta_get("seeded").as_deref() == Some("1") {
            return Ok(());
        }
        let card_count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))?;
        if card_count == 0 {
            let sets_doc: Value = serde_json::from_slice(FIXTURE_SETS)
                .context("parse embedded fixtures/sets.json")?;
            let cards_doc: Value = serde_json::from_slice(FIXTURE_CARDS)
                .context("parse embedded fixtures/cards.json")?;
            let sets = sets_doc
                .get("sets")
                .and_then(|v| v.as_object())
                .ok_or_else(|| anyhow!("fixtures/sets.json missing sets object"))?;
            let cards = cards_doc
                .get("cards")
                .and_then(|v| v.as_array())
                .ok_or_else(|| anyhow!("fixtures/cards.json missing cards array"))?;
            let tx = self.conn.transaction()?;
            for (code, name) in sets {
                tx.execute(
                    "INSERT INTO sets(code, name, origin) VALUES (?1, ?2, 'embedded')
                     ON CONFLICT(code) DO UPDATE SET name = excluded.name",
                    params![code.to_lowercase(), name.as_str().unwrap_or("")],
                )?;
            }
            for card in cards {
                let image_rel = card
                    .get("image")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| anyhow!("fixture card missing image path"))?;
                let raw_image = embedded_image(image_rel)
                    .ok_or_else(|| anyhow!("fixture image {image_rel} not embedded"))?;
                let sha = sha256_hex(raw_image);
                let expected_sha = card
                    .get("image_sha256")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if !expected_sha.is_empty() && expected_sha != sha {
                    bail!("fixtures/cards.json image sha mismatch for {image_rel}");
                }
                let decoded = decode_image_bytes(raw_image)
                    .with_context(|| format!("decode embedded fixture {image_rel}"))?;
                let (phash, descriptors, kp, _region) =
                    index_image(&decoded.gray, decoded.width, decoded.height)
                        .with_context(|| format!("index embedded fixture {image_rel}"))?;
                let sfid = card
                    .get("sfid")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| anyhow!("fixture card missing sfid"))?;
                let name = card
                    .get("name")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| anyhow!("fixture card missing name"))?;
                let set_code = card
                    .get("set_code")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| anyhow!("fixture card missing set_code"))?
                    .to_lowercase();
                let set_name = card
                    .get("set_name")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&set_code);
                let collector_number = card
                    .get("collector_number")
                    .and_then(|v| v.as_str())
                    .unwrap_or("*");
                let ocr_tokens = card
                    .get("ocr_tokens")
                    .cloned()
                    .unwrap_or_else(|| json!([name.to_lowercase(), collector_number, set_code]));
                tx.execute(
                    "INSERT INTO cards(sfid, name, set_code, set_name, collector_number, phash,
                     descriptors_json, keypoints, ocr_tokens, image_sha256, image_mime,
                     image_bytes, origin)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 'embedded')",
                    params![
                        sfid,
                        name,
                        set_code,
                        set_name,
                        collector_number,
                        phash,
                        serde_json::to_string(&descriptors)?,
                        kp as i64,
                        ocr_tokens.to_string(),
                        sha,
                        decoded.mime,
                        raw_image,
                    ],
                )?;
            }
            tx.execute(
                "INSERT INTO meta(key, value) VALUES('seeded', '1')
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [],
            )?;
            tx.commit()?;
            for (name, sha, bytes) in fixture_hashes() {
                record_provenance(
                    &self.data_dir,
                    &format!("embedded:{name}"),
                    &sha,
                    bytes,
                )?;
            }
        } else {
            self.conn.execute(
                "INSERT INTO meta(key, value) VALUES('seeded', '1')
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [],
            )?;
        }
        Ok(())
    }

    pub fn provenance_entries(&self) -> Result<Vec<Value>> {
        let path = self.data_dir.join("provenance.jsonl");
        if !path.exists() {
            return Ok(Vec::new());
        }
        let raw = fs::read_to_string(&path)?;
        let mut out = Vec::new();
        for line in raw.lines().filter(|l| !l.trim().is_empty()) {
            if let Ok(v) = serde_json::from_str::<Value>(line) {
                out.push(v);
            }
        }
        Ok(out)
    }

    pub fn status_summary(&self) -> Result<Value> {
        let cards: i64 = self.conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))?;
        let sets: i64 = self.conn.query_row("SELECT COUNT(*) FROM sets", [], |r| r.get(0))?;
        let scans: i64 = self.conn.query_row("SELECT COUNT(*) FROM scans", [], |r| r.get(0))?;
        let recognized: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM scans WHERE status = 'recognized'",
            [],
            |r| r.get(0),
        )?;
        let refused: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM scans WHERE status = 'refused'",
            [],
            |r| r.get(0),
        )?;
        let imports: i64 = self.conn.query_row("SELECT COUNT(*) FROM imports", [], |r| r.get(0))?;
        let collection_entries: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM collection", [], |r| r.get(0))?;
        let collection_copies: i64 = self.conn.query_row(
            "SELECT COALESCE(SUM(quantity), 0) FROM collection",
            [],
            |r| r.get(0),
        )?;
        let fixtures: Vec<Value> = fixture_hashes()
            .into_iter()
            .map(|(name, sha, bytes)| json!({"name": name, "sha256": sha, "bytes": bytes}))
            .collect();
        Ok(json!({
            "port": PORT_ID,
            "version": VERSION,
            "data_dir": self.data_dir.display().to_string(),
            "cards": cards,
            "sets": sets,
            "scans": scans,
            "recognized_scans": recognized,
            "refused_scans": refused,
            "collection_entries": collection_entries,
            "collection_copies": collection_copies,
            "imports": imports,
            "fixtures": fixtures,
            "source_policy": {
                "python_runtime": false,
                "opencv_runtime": false,
                "node_runtime": false,
                "scraping": false,
                "network": false,
                "runtime": "rust-single-binary",
                "data_sources": ["committed synthetic clean-room fixtures", "user-supplied files/imports"],
                "model_assets": "blocked: no OpenCV ORB descriptors, OCR traineddata, MTGJSON AllPrintings.json or upstream card images committed",
                "recognition": "clean-room pure-Rust pHash + BRIEF-like ratio-test descriptors + fixture OCR tokens"
            },
            "provenance": "fixtures and imports sha256 hashed in provenance.jsonl"
        }))
    }

    pub fn health_extra(&self) -> Result<Value> {
        let cards: i64 = self.conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))?;
        let sets: i64 = self.conn.query_row("SELECT COUNT(*) FROM sets", [], |r| r.get(0))?;
        let scans: i64 = self.conn.query_row("SELECT COUNT(*) FROM scans", [], |r| r.get(0))?;
        let collection_copies: i64 = self.conn.query_row(
            "SELECT COALESCE(SUM(quantity), 0) FROM collection",
            [],
            |r| r.get(0),
        )?;
        Ok(json!({
            "cards": cards,
            "sets": sets,
            "scans": scans,
            "collection_copies": collection_copies,
            "api": "/api",
            "ocr_model": "absent-fixture-tokens-only"
        }))
    }

    // -----------------------------------------------------------------------
    // Sets / cards lookup
    // -----------------------------------------------------------------------

    pub fn sets_map(&self) -> Result<BTreeMap<String, String>> {
        let mut stmt = self.conn.prepare("SELECT code, name FROM sets ORDER BY code")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut map = BTreeMap::new();
        for row in rows {
            let (code, name) = row?;
            map.insert(code, name);
        }
        Ok(map)
    }

    pub fn sets_list(&self) -> Result<Value> {
        let mut stmt = self.conn.prepare("SELECT code, name, origin FROM sets ORDER BY code")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        let mut sets = Vec::new();
        for row in rows {
            let (code, name, origin) = row?;
            let cards: i64 = self.conn.query_row(
                "SELECT COUNT(*) FROM cards WHERE LOWER(set_code) = LOWER(?1)",
                [&code],
                |r| r.get(0),
            )?;
            sets.push(json!({
                "code": code,
                "name": name,
                "origin": origin,
                "cards": cards,
                "set_code": code.to_uppercase(),
            }));
        }
        Ok(json!({"count": sets.len(), "sets": sets}))
    }

    pub fn set_detail(&self, code: &str) -> Result<Value> {
        let lower = code.trim().to_lowercase();
        let row: Option<(String, String, String)> = self
            .conn
            .query_row(
                "SELECT code, name, origin FROM sets WHERE LOWER(code) = LOWER(?1)",
                [&lower],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let (code, name, origin) =
            row.ok_or_else(|| anyhow!("not_found: set {code} not found"))?;
        let cards = self.list_cards(&ListQuery {
            q: None,
            set: Some(code.clone()),
            limit: Some(MAX_LIMIT),
            offset: Some(0),
        })?;
        Ok(json!({
            "set": {"code": code, "name": name, "origin": origin},
            "cards": cards["cards"],
            "count": cards["count"],
            "total": cards["total"],
        }))
    }

    pub fn list_cards(&self, query: &ListQuery) -> Result<Value> {
        let (limit, offset) = validate_paging(query, DEFAULT_LIMIT)?;
        let q = query.q.as_deref().map(|s| s.trim().to_lowercase()).unwrap_or_default();
        let set = query
            .set
            .as_deref()
            .map(|s| s.trim().to_lowercase())
            .unwrap_or_default();
        let like = format!("%{q}%");
        let total: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM cards WHERE
             (?1 = '' OR LOWER(name) LIKE ?2 OR LOWER(sfid) LIKE ?2 OR LOWER(set_code) LIKE ?2
              OR LOWER(collector_number) LIKE ?2)
             AND (?3 = '' OR LOWER(set_code) = ?3)",
            params![q, like, set],
            |r| r.get(0),
        )?;
        let mut stmt = self.conn.prepare(
            "SELECT id, sfid, name, set_code, set_name, collector_number, descriptors_json,
             phash, ocr_tokens, keypoints, image_sha256, origin FROM cards
             WHERE (?1 = '' OR LOWER(name) LIKE ?2 OR LOWER(sfid) LIKE ?2 OR LOWER(set_code) LIKE ?2
                    OR LOWER(collector_number) LIKE ?2)
             AND (?3 = '' OR LOWER(set_code) = ?3)
             ORDER BY set_code, collector_number, name LIMIT ?4 OFFSET ?5",
        )?;
        let rows = stmt.query_map(params![q, like, set, limit, offset], row_to_card)?;
        let mut out = Vec::new();
        for row in rows {
            let card = row?;
            out.push(card.summary_json());
        }
        Ok(json!({
            "count": out.len(),
            "total": total,
            "limit": limit,
            "offset": offset,
            "query": query.q,
            "set": query.set,
            "cards": out
        }))
    }

    pub fn find_card(&self, selector: &str) -> Result<CardRecord> {
        let sel = selector.trim();
        if sel.is_empty() {
            bail!("bad_query: card selector is empty");
        }
        if let Ok(id) = sel.parse::<i64>() {
            if let Some(card) = self
                .conn
                .query_row(
                    &format!("{CARD_SELECT} WHERE id = ?1"),
                    [id],
                    row_to_card,
                )
                .optional()?
            {
                return Ok(card);
            }
        }
        if let Some(card) = self
            .conn
            .query_row(
                &format!("{CARD_SELECT} WHERE LOWER(sfid) = LOWER(?1)"),
                [sel],
                row_to_card,
            )
            .optional()?
        {
            return Ok(card);
        }
        if let Some((set_code, number)) = sel.split_once(':') {
            if let Some(card) = self
                .conn
                .query_row(
                    &format!(
                        "{CARD_SELECT} WHERE LOWER(set_code) = LOWER(?1) AND LOWER(collector_number) = LOWER(?2)"
                    ),
                    params![set_code.trim(), number.trim()],
                    row_to_card,
                )
                .optional()?
            {
                return Ok(card);
            }
        }
        if let Some(card) = self
            .conn
            .query_row(
                &format!("{CARD_SELECT} WHERE LOWER(name) = LOWER(?1) ORDER BY id LIMIT 1"),
                [sel],
                row_to_card,
            )
            .optional()?
        {
            return Ok(card);
        }
        bail!("not_found: card {selector} not found")
    }

    pub fn card_detail(&self, selector: &str) -> Result<Value> {
        let card = self.find_card(selector)?;
        let has_image: Option<Vec<u8>> = self
            .conn
            .query_row(
                "SELECT image_bytes FROM cards WHERE id = ?1",
                [card.id],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        let mime: Option<String> = self
            .conn
            .query_row(
                "SELECT image_mime FROM cards WHERE id = ?1",
                [card.id],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        let mut val = card.detail_json(mime, has_image.is_some());
        if let Some(obj) = val.as_object_mut() {
            obj.insert("image_url".into(), json!(format!("/api/cards/{}/image", card.id)));
        }
        Ok(val)
    }

    pub fn card_image(&self, selector: &str) -> Result<(String, Vec<u8>)> {
        let card = self.find_card(selector)?;
        let (mime, bytes): (Option<String>, Option<Vec<u8>>) = self
            .conn
            .query_row(
                "SELECT image_mime, image_bytes FROM cards WHERE id = ?1",
                [card.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
        let bytes = bytes.ok_or_else(|| anyhow!("not_found: no image stored for card {}", card.sfid))?;
        Ok((mime.unwrap_or_else(|| "application/octet-stream".to_string()), bytes))
    }

    // -----------------------------------------------------------------------
    // Recognition
    // -----------------------------------------------------------------------

    fn load_cards(&self, set_filter: Option<&str>) -> Result<Vec<CardRecord>> {
        let filter = set_filter.unwrap_or("").trim().to_lowercase();
        let mut stmt = self.conn.prepare(&format!(
            "{CARD_SELECT} WHERE (?1 = '' OR LOWER(set_code) = ?1) ORDER BY id"
        ))?;
        let rows = stmt.query_map([filter], row_to_card)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    fn candidate_json(c: &Candidate) -> Value {
        json!({
            "id": c.card.id,
            "sfid": c.card.sfid,
            "name": c.card.name,
            "set_code": c.card.set_code,
            "set_name": c.card.set_name,
            "collector_number": c.card.collector_number,
            "match_count": c.match_count,
            "confidence": round4(c.confidence),
            "phash_distance": c.phash_distance,
        })
    }

    fn recognize_decoded(&self, decoded: &DecodedImage, opts: &RecognitionOptions) -> Result<Recognition> {
        let cards = self.load_cards(opts.set_filter.as_deref())?;
        let (halved, w, h) = halve_if_wide(&decoded.gray, decoded.width, decoded.height);
        let region = detect_card_region(&halved, w, h);
        let (_region2, norm) = prepare_probe(&decoded.gray, decoded.width, decoded.height);
        let probe_hash = compute_phash(&norm, image::NORM_W, image::NORM_H);
        let (_kps, probe_desc) = image::extract_descriptors(&norm, image::NORM_W, image::NORM_H);
        let kp_count = probe_desc.len() as i64;
        let mut all: Vec<Candidate> = Vec::new();
        for card in cards {
            let good = match_descriptors(&probe_desc, &card.descriptors);
            let denom = probe_desc.len().max(1) as f64;
            let conf = good as f64 / denom;
            let phash_dist = phash_from_hex(&card.phash)
                .map(|h| phash_distance(&probe_hash, &h) as i64)
                .unwrap_or(256);
            all.push(Candidate {
                card,
                match_count: good,
                confidence: conf,
                phash_distance: phash_dist,
            });
        }
        all.sort_by(|a, b| {
            b.match_count
                .cmp(&a.match_count)
                .then(a.phash_distance.cmp(&b.phash_distance))
                .then(a.card.sfid.cmp(&b.card.sfid))
        });
        let (status, reason, card, confidence, match_count, phash_dist) = if probe_desc.is_empty() {
            (
                "refused".to_string(),
                Some("no_keypoints".to_string()),
                None,
                0.0,
                all.first().map(|c| c.match_count).unwrap_or(0),
                all.first().map(|c| c.phash_distance),
            )
        } else if let Some(best) = all.first() {
            if best.match_count >= opts.min_matches && best.confidence >= opts.min_confidence {
                (
                    "recognized".to_string(),
                    None,
                    Some(best.card.clone()),
                    round4(best.confidence),
                    best.match_count,
                    Some(best.phash_distance),
                )
            } else {
                let reason = if best.match_count == 0 {
                    "no_match"
                } else {
                    "low_confidence"
                };
                (
                    "refused".to_string(),
                    Some(reason.to_string()),
                    None,
                    round4(best.confidence),
                    best.match_count,
                    Some(best.phash_distance),
                )
            }
        } else {
            (
                "refused".to_string(),
                Some("no_match".to_string()),
                None,
                0.0,
                0,
                None,
            )
        };
        let candidates: Vec<Candidate> = all.into_iter().take(3).collect();
        Ok(Recognition {
            status,
            mode: "image".to_string(),
            reason,
            confidence,
            match_count,
            keypoints: kp_count,
            phash: image::phash_hex(&probe_hash),
            phash_distance: phash_dist,
            card,
            candidates,
            region: Some(region),
            width: Some(decoded.width),
            height: Some(decoded.height),
            image_sha256: String::new(),
            image_mime: Some(decoded.mime.clone()),
            ocr_text: None,
        })
    }

    fn recognize_ocr(&self, text: &str, opts: &RecognitionOptions) -> Result<Recognition> {
        let text_norm = normalize_text(text);
        if text_norm.is_empty() {
            bail!("bad_query: ocr text is empty");
        }
        let tokens: Vec<&str> = text_norm.split(' ').collect();
        let cards = self.load_cards(opts.set_filter.as_deref())?;
        let mut all: Vec<Candidate> = Vec::new();
        for card in cards {
            let name_norm = normalize_text(&card.name);
            let name_match = !name_norm.is_empty() && text_norm.contains(&name_norm);
            let set_match = tokens.contains(&card.set_code.to_lowercase().as_str());
            let number_lower = card.collector_number.to_lowercase();
            let num_match = tokens.contains(&number_lower.as_str())
                || tokens.iter().any(|t| {
                    t.parse::<i64>().ok().is_some()
                        && number_lower.parse::<i64>().ok() == t.parse::<i64>().ok()
                });
            let score = i64::from(name_match) * 3 + i64::from(set_match) + i64::from(num_match);
            let recognized_by = name_match || (set_match && num_match);
            let conf = if name_match {
                0.95
            } else if recognized_by {
                0.7
            } else {
                0.0
            };
            all.push(Candidate {
                card,
                match_count: score,
                confidence: conf,
                phash_distance: 0,
            });
        }
        all.sort_by(|a, b| {
            b.match_count
                .cmp(&a.match_count)
                .then(b.confidence.partial_cmp(&a.confidence).unwrap_or(std::cmp::Ordering::Equal))
                .then(a.card.sfid.cmp(&b.card.sfid))
        });
        let (status, reason, card, confidence, match_count) = if let Some(best) = all.first() {
            let recognized = best.confidence > 0.0 && best.match_count >= 3;
            if recognized {
                (
                    "recognized".to_string(),
                    None,
                    Some(best.card.clone()),
                    round4(best.confidence),
                    best.match_count,
                )
            } else {
                (
                    "refused".to_string(),
                    Some("no_match".to_string()),
                    None,
                    round4(best.confidence),
                    best.match_count,
                )
            }
        } else {
            (
                "refused".to_string(),
                Some("no_match".to_string()),
                None,
                0.0,
                0,
            )
        };
        let candidates: Vec<Candidate> = all.into_iter().take(3).collect();
        Ok(Recognition {
            status,
            mode: "ocr_fixture".to_string(),
            reason,
            confidence,
            match_count,
            keypoints: 0,
            phash: String::new(),
            phash_distance: None,
            card,
            candidates,
            region: None,
            width: None,
            height: None,
            image_sha256: String::new(),
            image_mime: None,
            ocr_text: Some(text.to_string()),
        })
    }

    /// Recognize already-decoded image bytes or fixture OCR text, persist a scan row
    /// and return the API-shaped result.
    #[allow(clippy::too_many_arguments)]
    pub fn identify_bytes(
        &mut self,
        image_bytes: Option<&[u8]>,
        ocr_text: Option<&str>,
        set_filter: Option<&str>,
        min_matches: Option<i64>,
        min_confidence: Option<f64>,
        source: &str,
        filename: Option<&str>,
    ) -> Result<Value> {
        let opts = RecognitionOptions {
            set_filter: set_filter
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            min_matches: min_matches.unwrap_or(DEFAULT_MIN_MATCHES),
            min_confidence: min_confidence.unwrap_or(DEFAULT_MIN_CONFIDENCE),
        };
        if opts.min_matches < 0 || !(0.0..=1.0).contains(&opts.min_confidence) {
            bail!("bad_query: invalid thresholds");
        }
        let has_bytes = image_bytes.map(|b| !b.is_empty()).unwrap_or(false);
        let has_ocr = ocr_text.map(|t| !t.trim().is_empty()).unwrap_or(false);
        if !has_bytes && !has_ocr {
            bail!("bad_request: image or ocr_text is required");
        }
        let (mut rec, stored_bytes, stored_sha) = if has_bytes {
            // Image is the primary recognition path; when both image and OCR text
            // are supplied, image recognition wins.
            let bytes = image_bytes.unwrap();
            let decoded = decode_image_bytes(bytes)?;
            let sha = sha256_hex(bytes);
            let rec = self.recognize_decoded(&decoded, &opts)?;
            (rec, Some(bytes.to_vec()), sha)
        } else {
            let text = ocr_text.unwrap_or("");
            let rec = self.recognize_ocr(text, &opts)?;
            (rec, None, String::new())
        };
        rec.image_sha256 = stored_sha.clone();
        let candidates_json =
            serde_json::to_string(&rec.candidates.iter().map(Self::candidate_json).collect::<Vec<_>>())?;
        let bbox_json = rec.region.map(|r| {
            json!({"x": r.x, "y": r.y, "width": r.width, "height": r.height}).to_string()
        });
        let card = rec.card.clone();
        self.conn.execute(
            "INSERT INTO scans(source, filename, status, mode, card_id, sfid, recognized_name,
             set_code, collector_number, confidence, match_count, keypoints, phash_distance,
             phash, bbox_json, width, height, image_sha256, image_mime, image_bytes, ocr_text,
             candidates_json, reason)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                     ?17, ?18, ?19, ?20, ?21, ?22, ?23)",
            params![
                source,
                filename,
                rec.status,
                rec.mode,
                card.as_ref().map(|c| c.id),
                card.as_ref().map(|c| c.sfid.clone()),
                card.as_ref().map(|c| c.name.clone()),
                card.as_ref().map(|c| c.set_code.clone()),
                card.as_ref().map(|c| c.collector_number.clone()),
                rec.confidence,
                rec.match_count,
                rec.keypoints,
                rec.phash_distance,
                rec.phash,
                bbox_json,
                rec.width.map(|v| v as i64),
                rec.height.map(|v| v as i64),
                rec.image_sha256,
                rec.image_mime,
                stored_bytes,
                rec.ocr_text,
                candidates_json,
                rec.reason,
            ],
        )?;
        let scan_id = self.conn.last_insert_rowid();
        Ok(Self::recognition_json(&rec, scan_id, &opts, source, filename))
    }

    fn recognition_json(
        rec: &Recognition,
        scan_id: i64,
        opts: &RecognitionOptions,
        source: &str,
        filename: Option<&str>,
    ) -> Value {
        let card = rec.card.as_ref().map(|c| {
            json!({
                "id": c.id,
                "sfid": c.sfid,
                "name": c.name,
                "set_code": c.set_code,
                "set_name": c.set_name,
                "collector_number": c.collector_number,
                "image_url": format!("/api/cards/{}/image", c.id),
            })
        });
        let bbox = rec.region.map(|r| {
            json!({"x": r.x, "y": r.y, "width": r.width, "height": r.height})
        });
        let candidates: Vec<Value> = rec.candidates.iter().map(Self::candidate_json).collect();
        json!({
            "status": rec.status,
            "recognized": rec.status == "recognized",
            "scan_id": scan_id,
            "mode": rec.mode,
            "reason": rec.reason,
            "confidence": rec.confidence,
            "match_count": rec.match_count,
            "keypoints": rec.keypoints,
            "phash": rec.phash,
            "phash_distance": rec.phash_distance,
            "threshold": {"min_matches": opts.min_matches, "min_confidence": opts.min_confidence},
            "set_filter": opts.set_filter,
            "card": card,
            "candidates": candidates,
            "bbox": bbox,
            "width": rec.width,
            "height": rec.height,
            "filename": filename,
            "source": source,
            "image_sha256": rec.image_sha256,
            "image_mime": rec.image_mime,
            "ocr_text": rec.ocr_text,
            "result_url": format!("/scan/{scan_id}"),
            "provenance": "scan details and uploaded image bytes stored in local SQLite under --data-dir"
        })
    }

    pub fn identify_data_uri(
        &mut self,
        uri: Option<&str>,
        ocr_text: Option<&str>,
        set_filter: Option<&str>,
        min_matches: Option<i64>,
        min_confidence: Option<f64>,
        source: &str,
        filename: Option<&str>,
    ) -> Result<Value> {
        let uri = uri.filter(|s| !s.trim().is_empty());
        let text = ocr_text.filter(|s| !s.trim().is_empty());
        if uri.is_none() && text.is_none() {
            bail!("bad_request: image or ocr_text is required");
        }
        if let Some(raw_uri) = uri {
            let (decoded, raw_bytes) = decode_data_uri(raw_uri)?;
            // Re-run recognition using decoded image without decoding twice.
            let opts = RecognitionOptions {
                set_filter: set_filter
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                min_matches: min_matches.unwrap_or(DEFAULT_MIN_MATCHES),
                min_confidence: min_confidence.unwrap_or(DEFAULT_MIN_CONFIDENCE),
            };
            if opts.min_matches < 0 || !(0.0..=1.0).contains(&opts.min_confidence) {
                bail!("bad_query: invalid thresholds");
            }
            let mut rec = self.recognize_decoded(&decoded, &opts)?;
            rec.image_sha256 = sha256_hex(&raw_bytes);
            let candidates_json = serde_json::to_string(
                &rec.candidates
                    .iter()
                    .map(Self::candidate_json)
                    .collect::<Vec<_>>(),
            )?;
            let bbox_json = rec
                .region
                .map(|r| json!({"x": r.x, "y": r.y, "width": r.width, "height": r.height}).to_string());
            let card = rec.card.clone();
            self.conn.execute(
                "INSERT INTO scans(source, filename, status, mode, card_id, sfid, recognized_name,
                 set_code, collector_number, confidence, match_count, keypoints, phash_distance,
                 phash, bbox_json, width, height, image_sha256, image_mime, image_bytes, ocr_text,
                 candidates_json, reason)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                         ?17, ?18, ?19, ?20, ?21, ?22, ?23)",
                params![
                    source,
                    filename,
                    rec.status,
                    rec.mode,
                    card.as_ref().map(|c| c.id),
                    card.as_ref().map(|c| c.sfid.clone()),
                    card.as_ref().map(|c| c.name.clone()),
                    card.as_ref().map(|c| c.set_code.clone()),
                    card.as_ref().map(|c| c.collector_number.clone()),
                    rec.confidence,
                    rec.match_count,
                    rec.keypoints,
                    rec.phash_distance,
                    rec.phash,
                    bbox_json,
                    rec.width.map(|v| v as i64),
                    rec.height.map(|v| v as i64),
                    rec.image_sha256,
                    rec.image_mime,
                    raw_bytes,
                    rec.ocr_text,
                    candidates_json,
                    rec.reason,
                ],
            )?;
            let scan_id = self.conn.last_insert_rowid();
            return Ok(Self::recognition_json(&rec, scan_id, &opts, source, filename));
        }
        self.identify_bytes(None, text, set_filter, min_matches, min_confidence, source, filename)
    }

    // -----------------------------------------------------------------------
    // Scan history
    // -----------------------------------------------------------------------

    fn scan_row_json(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
        let bbox_json: Option<String> = row.get(14)?;
        let candidates_json: String = row.get(22)?;
        let bbox: Value = bbox_json
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or(Value::Null);
        let candidates: Value =
            serde_json::from_str(&candidates_json).unwrap_or_else(|_| json!([]));
        let has_image: Option<Vec<u8>> = row.get(19)?;
        Ok(json!({
            "id": row.get::<_, i64>(0)?,
            "created_at": row.get::<_, String>(1)?,
            "source": row.get::<_, String>(2)?,
            "filename": row.get::<_, Option<String>>(3)?,
            "status": row.get::<_, String>(4)?,
            "mode": row.get::<_, String>(5)?,
            "card_id": row.get::<_, Option<i64>>(6)?,
            "sfid": row.get::<_, Option<String>>(7)?,
            "recognized_name": row.get::<_, Option<String>>(8)?,
            "set_code": row.get::<_, Option<String>>(9)?,
            "collector_number": row.get::<_, Option<String>>(10)?,
            "confidence": row.get::<_, f64>(11)?,
            "match_count": row.get::<_, i64>(12)?,
            "keypoints": row.get::<_, i64>(13)?,
            "phash_distance": row.get::<_, Option<i64>>(15)?,
            "phash": row.get::<_, String>(16)?,
            "bbox": bbox,
            "width": row.get::<_, Option<i64>>(17)?,
            "height": row.get::<_, Option<i64>>(18)?,
            "image_sha256": row.get::<_, String>(20)?,
            "image_mime": row.get::<_, Option<String>>(21)?,
            "has_image": has_image.is_some(),
            "ocr_text": row.get::<_, Option<String>>(23)?,
            "reason": row.get::<_, Option<String>>(24)?,
            "candidates": candidates,
            "image_url": format!("/api/scans/{}/image", row.get::<_, i64>(0)?),
            "result_url": format!("/scan/{}", row.get::<_, i64>(0)?),
        }))
    }

    const SCAN_SELECT: &'static str = "SELECT id, created_at, source, filename, status, mode, card_id, sfid,
        recognized_name, set_code, collector_number, confidence, match_count, keypoints, bbox_json,
        phash_distance, phash, width, height, image_bytes, image_sha256, image_mime, candidates_json,
        ocr_text, reason FROM scans";

    pub fn scans_list(&self, limit: Option<i64>, offset: Option<i64>, status: Option<&str>) -> Result<Value> {
        let (lim, off) = validate_limit(limit, 50).and_then(|(l, _)| {
            let o = offset.unwrap_or(0);
            if o < 0 {
                bail!("bad_query: offset must be >= 0");
            }
            Ok((l, o))
        })?;
        let st = status.unwrap_or("").trim().to_lowercase();
        if !st.is_empty() && st != "recognized" && st != "refused" {
            bail!("bad_query: status must be recognized or refused");
        }
        let total: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM scans WHERE (?1 = '' OR status = ?1)",
            [&st],
            |r| r.get(0),
        )?;
        let mut stmt = self.conn.prepare(&format!(
            "{} WHERE (?1 = '' OR status = ?1) ORDER BY id DESC LIMIT ?2 OFFSET ?3",
            Self::SCAN_SELECT
        ))?;
        let rows = stmt.query_map(params![st, lim, off], Self::scan_row_json)?;
        let mut scans = Vec::new();
        for row in rows {
            scans.push(row?);
        }
        Ok(json!({
            "count": scans.len(),
            "total": total,
            "limit": lim,
            "offset": off,
            "status": if st.is_empty() { Value::Null } else { json!(st) },
            "scans": scans
        }))
    }

    pub fn scan_detail(&self, id: i64) -> Result<Value> {
        let val = self
            .conn
            .query_row(
                &format!("{} WHERE id = ?1", Self::SCAN_SELECT),
                [id],
                Self::scan_row_json,
            )
            .optional()?
            .ok_or_else(|| anyhow!("not_found: scan {id} not found"))?;
        Ok(val)
    }

    pub fn scan_image(&self, id: i64) -> Result<(String, Vec<u8>)> {
        let row: Option<(Option<String>, Option<Vec<u8>>)> = self
            .conn
            .query_row(
                "SELECT image_mime, image_bytes FROM scans WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let (mime, bytes) = row.ok_or_else(|| anyhow!("not_found: scan {id} not found"))?;
        let bytes = bytes.ok_or_else(|| anyhow!("not_found: scan {id} has no stored image"))?;
        Ok((mime.unwrap_or_else(|| "application/octet-stream".to_string()), bytes))
    }

    // -----------------------------------------------------------------------
    // Collection / decklist workflow
    // -----------------------------------------------------------------------

    fn normalize_board(board: &str) -> Result<String> {
        let b = board.trim().to_lowercase();
        match b.as_str() {
            "" | "main" => Ok("main".to_string()),
            "sideboard" | "side" => Ok("sideboard".to_string()),
            other => bail!("bad_query: board must be main or sideboard (got '{other}')"),
        }
    }

    pub fn collection_entries(&self) -> Result<Vec<Value>> {
        let mut stmt = self.conn.prepare(
            "SELECT c.id, c.sfid, c.name, c.set_code, c.set_name, c.collector_number,
                    col.board, col.quantity
             FROM collection col JOIN cards c ON c.id = col.card_id
             ORDER BY CASE col.board WHEN 'main' THEN 0 ELSE 1 END, c.id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(json!({
                "card_id": r.get::<_, i64>(0)?,
                "sfid": r.get::<_, String>(1)?,
                "name": r.get::<_, String>(2)?,
                "set_code": r.get::<_, String>(3)?,
                "set_name": r.get::<_, String>(4)?,
                "collector_number": r.get::<_, String>(5)?,
                "board": r.get::<_, String>(6)?,
                "quantity": r.get::<_, i64>(7)?,
            }))
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn decklist_text(&self) -> Result<String> {
        let entries = self.collection_entries()?;
        let mut main_lines = Vec::new();
        let mut side_lines = Vec::new();
        for entry in &entries {
            let qty = entry["quantity"].as_i64().unwrap_or(0);
            let name = entry["name"].as_str().unwrap_or("");
            let line = format!("{qty} {name}");
            if entry["board"].as_str() == Some("sideboard") {
                side_lines.push(line);
            } else {
                main_lines.push(line);
            }
        }
        let mut lines = main_lines;
        if !side_lines.is_empty() {
            if !lines.is_empty() {
                lines.push(String::new());
            }
            lines.push("Sideboard:".to_string());
            lines.extend(side_lines);
        }
        Ok(lines.join("\n"))
    }

    pub fn collection_summary(&self) -> Result<Value> {
        let entries = self.collection_entries()?;
        let total_copies: i64 = entries
            .iter()
            .map(|e| e["quantity"].as_i64().unwrap_or(0))
            .sum();
        let main_copies: i64 = entries
            .iter()
            .filter(|e| e["board"] == "main")
            .map(|e| e["quantity"].as_i64().unwrap_or(0))
            .sum();
        let sideboard_copies: i64 = entries
            .iter()
            .filter(|e| e["board"] == "sideboard")
            .map(|e| e["quantity"].as_i64().unwrap_or(0))
            .sum();
        Ok(json!({
            "count": entries.len(),
            "total_copies": total_copies,
            "main_copies": main_copies,
            "sideboard_copies": sideboard_copies,
            "entries": entries,
            "decklist_text": self.decklist_text()?,
            "sideboard_divider": "Sideboard:",
        }))
    }

    pub fn collection_add(&mut self, selector: &str, quantity: i64, board: &str) -> Result<Value> {
        if quantity <= 0 {
            bail!("bad_query: quantity must be > 0");
        }
        let board = Self::normalize_board(board)?;
        let card = self.find_card(selector)?;
        let current: i64 = self
            .conn
            .query_row(
                "SELECT quantity FROM collection WHERE card_id = ?1 AND board = ?2",
                params![card.id, board],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0);
        let new_qty = current + quantity;
        self.conn.execute(
            "INSERT INTO collection(card_id, board, quantity, updated_at)
             VALUES (?1, ?2, ?3, datetime('now'))
             ON CONFLICT(card_id, board) DO UPDATE SET quantity = excluded.quantity,
             updated_at = datetime('now')",
            params![card.id, board, new_qty],
        )?;
        Ok(json!({
            "action": "add",
            "added": quantity,
            "card": card.summary_json(),
            "board": board,
            "quantity": new_qty,
            "decklist_text": self.decklist_text()?,
            "total_copies": self.collection_summary()?["total_copies"],
        }))
    }

    pub fn collection_remove(
        &mut self,
        selector: &str,
        quantity: Option<i64>,
        all: bool,
        board: &str,
    ) -> Result<Value> {
        let board = Self::normalize_board(board)?;
        let card = self.find_card(selector)?;
        let current: Option<i64> = self
            .conn
            .query_row(
                "SELECT quantity FROM collection WHERE card_id = ?1 AND board = ?2",
                params![card.id, board],
                |r| r.get(0),
            )
            .optional()?;
        let current = current.ok_or_else(|| {
            anyhow!("not_found: card {} is not in the {board} collection", card.sfid)
        })?;
        let qty = if all { current } else { quantity.unwrap_or(1) };
        if qty <= 0 {
            bail!("bad_query: quantity must be > 0");
        }
        let new_qty = current - qty;
        let removed = qty.min(current);
        if new_qty <= 0 {
            self.conn.execute(
                "DELETE FROM collection WHERE card_id = ?1 AND board = ?2",
                params![card.id, board],
            )?;
        } else {
            self.conn.execute(
                "UPDATE collection SET quantity = ?1, updated_at = datetime('now')
                 WHERE card_id = ?2 AND board = ?3",
                params![new_qty, card.id, board],
            )?;
        }
        Ok(json!({
            "action": "remove",
            "removed": removed,
            "removed_all": all || new_qty <= 0,
            "card": card.summary_json(),
            "board": board,
            "quantity": new_qty.max(0),
            "decklist_text": self.decklist_text()?,
            "total_copies": self.collection_summary()?["total_copies"],
        }))
    }

    pub fn collection_clear(&mut self) -> Result<Value> {
        let cleared: i64 = self
            .conn
            .query_row("SELECT COALESCE(SUM(quantity), 0) FROM collection", [], |r| r.get(0))?;
        self.conn.execute("DELETE FROM collection", [])?;
        Ok(json!({
            "action": "clear",
            "cleared_copies": cleared,
            "decklist_text": self.decklist_text()?,
            "total_copies": 0,
        }))
    }

    pub fn collection_export(&self, format: &str) -> Result<Value> {
        match format.trim().to_lowercase().as_str() {
            "txt" | "text" | "decklist" => Ok(json!({
                "format": "txt",
                "filename": "decklist.txt",
                "text": self.decklist_text()?,
                "collection": self.collection_summary()?,
            })),
            "json" => Ok(json!({
                "format": "json",
                "collection": self.collection_summary()?,
                "decklist_text": self.decklist_text()?,
            })),
            other => bail!("bad_query: format must be txt or json (got '{other}')"),
        }
    }

    // -----------------------------------------------------------------------
    // Import / export
    // -----------------------------------------------------------------------

    pub fn import_cards_json(&mut self, raw: &str, source: &str) -> Result<Value> {
        let doc: Value = serde_json::from_str(raw)
            .map_err(|e| anyhow!("bad_request: invalid JSON: {e}"))?;
        let (cards, set_map) = match &doc {
            Value::Array(items) => (items.clone(), serde_json::Map::new()),
            Value::Object(map) => {
                let cards = match map.get("cards") {
                    Some(Value::Array(items)) => items.clone(),
                    _ => bail!("bad_request: expected JSON array of cards or object with cards array"),
                };
                let sets = match map.get("sets") {
                    Some(Value::Object(s)) => s.clone(),
                    Some(_) => bail!("bad_request: sets must be an object mapping code to name"),
                    None => serde_json::Map::new(),
                };
                (cards, sets)
            }
            _ => bail!("bad_request: expected JSON array of cards or object with cards array"),
        };
        let total = cards.len();
        if total == 0 {
            bail!("bad_request: import contains no cards");
        }
        let mut imported = 0i64;
        let mut updated = 0i64;
        let skipped = 0i64;
        let mut set_changes: BTreeMap<String, String> = BTreeMap::new();
        for (code, name) in &set_map {
            let c = code.trim().to_lowercase();
            let n = name
                .as_str()
                .ok_or_else(|| anyhow!("bad_request: set name for {code} must be string"))?;
            if c.is_empty() || n.trim().is_empty() {
                bail!("bad_request: set code/name must be non-empty");
            }
            set_changes.insert(c, n.to_string());
        }
        let tx = self.conn.transaction()?;
        for (idx, item) in cards.iter().enumerate() {
            let obj = item
                .as_object()
                .ok_or_else(|| anyhow!("bad_request: cards[{idx}] must be an object"))?;
            let name = obj
                .get("name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| anyhow!("bad_request: cards[{idx}].name is required"))?;
            let set_code = obj
                .get("set_code")
                .or_else(|| obj.get("set"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| anyhow!("bad_request: cards[{idx}].set_code is required"))?
                .to_lowercase();
            let set_name = obj
                .get("set_name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&set_code)
                .to_string();
            let collector_number = match obj.get("collector_number").or_else(|| obj.get("number")) {
                Some(Value::String(s)) if !s.trim().is_empty() => s.trim().to_string(),
                Some(Value::Number(n)) => n.to_string(),
                Some(_) => bail!("bad_request: cards[{idx}].collector_number must be string or number"),
                None => "*".to_string(),
            };
            let sfid = obj
                .get("sfid")
                .or_else(|| obj.get("scryfall_id"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| {
                    format!(
                        "import:{}:{}:{}",
                        set_code,
                        collector_number,
                        name.to_lowercase().replace(' ', "-")
                    )
                });
            if sfid.eq_ignore_ascii_case("") {
                bail!("bad_request: cards[{idx}].sfid must be non-empty");
            }
            let ocr_tokens = match obj.get("ocr_tokens") {
                Some(Value::Array(arr)) => {
                    let mut toks = Vec::new();
                    for t in arr {
                        let s = t
                            .as_str()
                            .ok_or_else(|| anyhow!("bad_request: ocr_tokens must be strings"))?;
                        toks.push(s.to_string());
                    }
                    json!(toks)
                }
                Some(_) => bail!("bad_request: cards[{idx}].ocr_tokens must be an array"),
                None => json!([name.to_lowercase(), collector_number, set_code]),
            };
            let image_uri = obj
                .get("image_data_uri")
                .or_else(|| obj.get("image"))
                .and_then(|v| v.as_str())
                .filter(|s| s.starts_with("data:"));
            let image_b64 = obj.get("image_base64").and_then(|v| v.as_str());
            let image_payload = image_uri.map(str::to_string).or_else(|| {
                image_b64.map(|b| format!("data:image/png;base64,{}", b))
            });
            let (phash, desc_json, kp, sha, mime, image_bytes) = if let Some(payload) = image_payload {
                let (decoded, raw_bytes) = decode_data_uri(&payload)?;
                let (phash, desc, kp, _r) = index_image(&decoded.gray, decoded.width, decoded.height)?;
                (
                    phash,
                    serde_json::to_string(&desc)?,
                    kp as i64,
                    sha256_hex(&raw_bytes),
                    Some(decoded.mime),
                    Some(raw_bytes),
                )
            } else {
                (String::new(), "[]".to_string(), 0, String::new(), None, None)
            };
            set_changes
                .entry(set_code.clone())
                .or_insert_with(|| set_name.clone());
            let existing: Option<(i64, Option<String>, Option<String>)> = tx
                .query_row(
                    "SELECT id, phash, image_sha256 FROM cards
                     WHERE LOWER(sfid) = LOWER(?1)
                        OR (LOWER(set_code) = LOWER(?2) AND LOWER(collector_number) = LOWER(?3)
                            AND LOWER(name) = LOWER(?4))
                     LIMIT 1",
                    params![sfid, set_code, collector_number, name],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            if let Some((id, _, _)) = existing {
                tx.execute(
                    "UPDATE cards SET sfid = ?1, name = ?2, set_code = ?3, set_name = ?4,
                     collector_number = ?5, phash = ?6, descriptors_json = ?7, keypoints = ?8,
                     ocr_tokens = ?9,
                     image_sha256 = CASE WHEN ?10 = '' THEN image_sha256 ELSE ?10 END,
                     image_mime = CASE WHEN ?11 IS NULL THEN image_mime ELSE ?11 END,
                     image_bytes = CASE WHEN ?12 IS NULL THEN image_bytes ELSE ?12 END,
                     origin = 'imported', updated_at = datetime('now')
                     WHERE id = ?13",
                    params![
                        sfid,
                        name,
                        set_code,
                        set_name,
                        collector_number,
                        phash,
                        desc_json,
                        kp,
                        ocr_tokens.to_string(),
                        sha,
                        mime,
                        image_bytes,
                        id,
                    ],
                )?;
                updated += 1;
            } else {
                tx.execute(
                    "INSERT INTO cards(sfid, name, set_code, set_name, collector_number, phash,
                     descriptors_json, keypoints, ocr_tokens, image_sha256, image_mime, image_bytes,
                     origin)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 'imported')",
                    params![
                        sfid,
                        name,
                        set_code,
                        set_name,
                        collector_number,
                        phash,
                        desc_json,
                        kp,
                        ocr_tokens.to_string(),
                        sha,
                        mime,
                        image_bytes,
                    ],
                )?;
                imported += 1;
            }
        }
        for (code, name) in &set_changes {
            tx.execute(
                "INSERT INTO sets(code, name, origin) VALUES (?1, ?2, 'imported')
                 ON CONFLICT(code) DO UPDATE SET name = excluded.name",
                params![code, name],
            )?;
        }
        let sha = sha256_hex(raw.as_bytes());
        let bytes_len = raw.len();
        tx.execute(
            "INSERT INTO imports(source, sha256, bytes, imported, updated, skipped)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![source, sha, bytes_len as i64, imported, updated, skipped],
        )?;
        tx.commit()?;
        record_provenance(&self.data_dir, source, &sha, bytes_len)?;
        Ok(json!({
            "imported": imported,
            "updated": updated,
            "skipped": skipped,
            "total": total,
            "sha256": sha,
            "bytes": bytes_len,
            "source": source,
            "provenance": "appended to provenance.jsonl",
        }))
    }

    pub fn export_all_json(&self) -> Result<Value> {
        let sets = self.sets_list()?["sets"].clone();
        let mut stmt = self.conn.prepare(
            "SELECT id, sfid, name, set_code, set_name, collector_number, descriptors_json,
             phash, ocr_tokens, keypoints, image_sha256, origin, image_mime, image_bytes
             FROM cards ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| {
            let card: CardRecord = CardRecord {
                id: r.get(0)?,
                sfid: r.get(1)?,
                name: r.get(2)?,
                set_code: r.get(3)?,
                set_name: r.get(4)?,
                collector_number: r.get(5)?,
                phash: r.get(7)?,
                descriptors: parse_descriptors(&r.get::<_, String>(6)?),
                keypoints: r.get(9)?,
                ocr_tokens: serde_json::from_str(&r.get::<_, String>(8)?).unwrap_or_default(),
                image_sha256: r.get(10)?,
                origin: r.get(11)?,
            };
            let mime: Option<String> = r.get(12)?;
            let bytes: Option<Vec<u8>> = r.get(13)?;
            Ok((card, mime, bytes))
        })?;
        let mut cards = Vec::new();
        for row in rows {
            let (card, mime, bytes) = row?;
            let mut v = card.summary_json();
            if let Some(obj) = v.as_object_mut() {
                obj.insert("phash".into(), json!(card.phash));
                obj.insert("keypoints".into(), json!(card.keypoints));
                obj.insert("descriptors_count".into(), json!(card.descriptors.len()));
                if let (Some(mime), Some(bytes)) = (mime, bytes) {
                    obj.insert(
                        "image_data_uri".into(),
                        json!(format!("data:{};base64,{}", mime, base64_encode(&bytes))),
                    );
                } else {
                    obj.insert("image_data_uri".into(), Value::Null);
                }
            }
            cards.push(v);
        }
        let scans = self.scans_list(Some(MAX_LIMIT), Some(0), None)?;
        Ok(json!({
            "port": PORT_ID,
            "version": VERSION,
            "sets": sets,
            "cards": cards,
            "scans": scans["scans"],
            "collection": self.collection_summary()?,
            "fixture_hashes": fixture_hashes(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::decode_pgm;

    fn temp_app() -> (tempfile::TempDir, App) {
        let dir = tempfile::tempdir().unwrap();
        let app = App::open(dir.path()).unwrap();
        (dir, app)
    }

    fn fixture_png(name: &str) -> &'static [u8] {
        embedded_image(name).unwrap()
    }

    fn fixture_data_uri(name: &str) -> String {
        format!(
            "data:image/png;base64,{}",
            base64_encode(fixture_png(name))
        )
    }

    fn blank_pgm() -> Vec<u8> {
        let mut v = b"P5\n32 40\n255\n".to_vec();
        v.extend(std::iter::repeat(128u8).take(32 * 40));
        v
    }

    #[test]
    fn p41_seed_fixtures_schema_and_provenance() {
        let dir = tempfile::tempdir().unwrap();
        let app = App::open(dir.path()).unwrap();
        let status = app.status_summary().unwrap();
        assert_eq!(status["port"], PORT_ID);
        assert_eq!(status["cards"], 4);
        assert_eq!(status["sets"], 2);
        assert_eq!(status["scans"], 0);
        assert_eq!(status["source_policy"]["python_runtime"], false);
        assert_eq!(status["source_policy"]["opencv_runtime"], false);
        assert_eq!(status["source_policy"]["node_runtime"], false);
        assert_eq!(status["source_policy"]["scraping"], false);
        assert_eq!(status["source_policy"]["network"], false);
        assert_eq!(status["fixtures"].as_array().unwrap().len(), 6);
        let hashes = fixture_hashes();
        assert_eq!(hashes.len(), 6);
        assert_eq!(
            hashes[2].1,
            "4ccd4e96342f6bd02e310be6f61ad83eb891e94e19894061195eca926ea514f2"
        );
        let prov = app.provenance_entries().unwrap();
        assert_eq!(prov.len(), 6);
        assert!(prov.iter().any(|p| p["source"] == "embedded:fixtures/cards.json"));
        assert_eq!(prov[0]["sha256"], hashes[0].1);
        // File permissions and idempotent reopen.
        let db_meta = fs::metadata(dir.path().join("port.sqlite3")).unwrap();
        assert_eq!(db_meta.permissions().mode() & 0o777, 0o600);
        let dir_meta = fs::metadata(dir.path()).unwrap();
        assert_eq!(dir_meta.permissions().mode() & 0o777, 0o700);
        let health = app.health_extra().unwrap();
        assert_eq!(health["cards"], 4);
        assert_eq!(health["sets"], 2);
        assert_eq!(health["ocr_model"], "absent-fixture-tokens-only");
        drop(app);
        let mut reopened = App::open(dir.path()).unwrap();
        assert_eq!(reopened.provenance_entries().unwrap().len(), 6);
        // Import once adds a provenance record; reopen does not duplicate it.
        let payload = r#"{"cards":[{"name":"User Card","set_code":"usr","set_name":"User Set","collector_number":"42","sfid":"user-42"}]}"#;
        let imp = reopened.import_cards_json(payload, "test:import").unwrap();
        assert_eq!(imp["imported"], 1);
        let prov_count = reopened.provenance_entries().unwrap().len();
        assert_eq!(prov_count, 7);
        drop(reopened);
        let reopened2 = App::open(dir.path()).unwrap();
        assert_eq!(reopened2.provenance_entries().unwrap().len(), 7);
        assert_eq!(reopened2.status_summary().unwrap()["cards"], 5);
    }

    #[test]
    fn p41_card_database_lookup_and_queries() {
        let (_dir, app) = temp_app();
        let sets = app.sets_list().unwrap();
        assert_eq!(sets["count"], 2);
        assert_eq!(sets["sets"][0]["code"], "fix");
        assert_eq!(sets["sets"][0]["cards"], 3);
        assert_eq!(sets["sets"][1]["code"], "tst");
        let set = app.set_detail("FIX").unwrap();
        assert_eq!(set["set"]["name"], "Clean-Room Fixture Set");
        assert_eq!(set["total"], 3);
        let all = app.list_cards(&ListQuery::default()).unwrap();
        assert_eq!(all["total"], 4);
        let q = app
            .list_cards(&ListQuery {
                q: Some("alpha".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(q["total"], 1);
        assert_eq!(q["cards"][0]["name"], "Fixture Alpha");
        let by_set = app
            .list_cards(&ListQuery {
                set: Some("tst".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(by_set["total"], 1);
        assert_eq!(by_set["cards"][0]["name"], "Fixture Delta");
        let paged = app
            .list_cards(&ListQuery {
                limit: Some(2),
                offset: Some(1),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(paged["count"], 2);
        assert_eq!(paged["total"], 4);
        assert_eq!(paged["cards"][0]["name"], "Fixture Beta");
        assert_eq!(paged["cards"][1]["name"], "Fixture Gamma");
        let bad = app.list_cards(&ListQuery {
            limit: Some(0),
            ..Default::default()
        });
        assert!(bad.unwrap_err().to_string().contains("bad_query"));
        let badoff = app.list_cards(&ListQuery {
            offset: Some(-1),
            ..Default::default()
        });
        assert!(badoff.unwrap_err().to_string().contains("bad_query"));
        // Selectors: sfid, set:number, name, numeric id.
        let c1 = app.find_card("p41-fixture-alpha-0001").unwrap();
        assert_eq!(c1.name, "Fixture Alpha");
        assert_eq!(c1.set_code, "fix");
        assert_eq!(c1.collector_number, "001");
        let c2 = app.find_card("fix:002").unwrap();
        assert_eq!(c2.name, "Fixture Beta");
        let c3 = app.find_card("fixture gamma").unwrap();
        assert_eq!(c3.sfid, "p41-fixture-gamma-0003");
        let c4 = app.find_card("4").unwrap();
        assert_eq!(c4.name, "Fixture Delta");
        let detail = app.card_detail("fix:001").unwrap();
        assert_eq!(detail["name"], "Fixture Alpha");
        assert_eq!(detail["has_image"], true);
        assert!(detail["keypoints"].as_i64().unwrap() > 10);
        assert!(detail["phash"].as_str().unwrap().len() == 64);
        assert!(app.find_card("nope").unwrap_err().to_string().contains("not_found"));
    }

    #[test]
    fn p41_import_validation_provenance_and_export() {
        let (dir, mut app) = temp_app();
        let payload = r#"{
            "sets": {"usr": "User Set"},
            "cards": [
                {"name":"Imported One","set_code":"usr","set_name":"User Set","collector_number":"7","sfid":"usr-7"},
                {"name":"Imported Two","set": "USR", "number": 8, "ocr_tokens": ["imported two","usr","8"]}
            ]
        }"#;
        let res = app.import_cards_json(payload, "test:payload").unwrap();
        assert_eq!(res["imported"], 2);
        assert_eq!(res["updated"], 0);
        assert_eq!(res["total"], 2);
        assert_eq!(res["sha256"], sha256_hex(payload.as_bytes()));
        let prov = app.provenance_entries().unwrap();
        assert_eq!(prov.last().unwrap()["source"], "test:payload");
        assert_eq!(prov.last().unwrap()["sha256"], res["sha256"]);
        let cards = app.list_cards(&ListQuery::default()).unwrap();
        assert_eq!(cards["total"], 6);
        let set = app.set_detail("usr").unwrap();
        assert_eq!(set["set"]["origin"], "imported");
        // Re-import updates, does not duplicate.
        let res2 = app.import_cards_json(payload, "test:payload2").unwrap();
        assert_eq!(res2["imported"], 0);
        assert_eq!(res2["updated"], 2);
        assert_eq!(app.list_cards(&ListQuery::default()).unwrap()["total"], 6);
        // Import with image computes phash/descriptors.
        let uri = fixture_data_uri("images/fixture_alpha.png");
        let with_image = json!({"cards":[{
            "name":"Imported Image", "set_code":"img", "collector_number":"9", "sfid":"img-9",
            "image_data_uri": uri
        }]});
        let res3 = app.import_cards_json(&with_image.to_string(), "test:img").unwrap();
        assert_eq!(res3["imported"], 1);
        let img_card = app.find_card("img:9").unwrap();
        assert_eq!(img_card.phash.len(), 64);
        assert!(img_card.keypoints > 10);
        // Validation errors.
        for bad in [
            "{not json",
            r#"{"cards":[{"set_code":"x","name":""}]}"#,
            r#"{"cards":[{"name":"No Set"}]}"#,
            r#"{"cards":[]}"#,
            r#"{"cards":[{"name":"Bad Img","set_code":"x","image_data_uri":"data:image/png;base64,!!!"}]}"#,
        ] {
            let err = app.import_cards_json(bad, "test:bad").unwrap_err().to_string();
            assert!(err.contains("bad_request"), "{err}");
        }
        // Export shape includes cards, sets, scans, collection.
        let export = app.export_all_json().unwrap();
        assert_eq!(export["port"], PORT_ID);
        assert_eq!(export["cards"].as_array().unwrap().len(), 7);
        assert_eq!(export["fixture_hashes"].as_array().unwrap().len(), 6);
        assert!(export["cards"][0]["image_data_uri"]
            .as_str()
            .unwrap()
            .starts_with("data:image/png;base64,"));
        // Provenance file mode.
        let prov_meta = fs::metadata(dir.path().join("provenance.jsonl")).unwrap();
        assert_eq!(prov_meta.permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn p41_image_decode_hash_descriptor_pipeline() {
        let png = fixture_png("images/fixture_alpha.png");
        let decoded = decode_image_bytes(png).unwrap();
        assert_eq!(decoded.width, 96);
        assert_eq!(decoded.height, 128);
        assert_eq!(decoded.format, "png");
        assert_eq!(decoded.mime, "image/png");
        // data URI roundtrip + bad inputs.
        let uri = fixture_data_uri("images/fixture_alpha.png");
        let (dec2, raw2) = decode_data_uri(&uri).unwrap();
        assert_eq!(raw2, png);
        assert_eq!(dec2.gray, decoded.gray);
        assert!(decode_data_uri("not-a-uri").is_err());
        assert!(decode_data_uri("data:image/png;base64,AAAA").is_err());
        // Region detection crops the uniform border of the synthetic fixture.
        let region = detect_card_region(&decoded.gray, decoded.width, decoded.height);
        assert_eq!(region.x, 6);
        assert_eq!(region.y, 6);
        assert!(region.width < decoded.width && region.height < decoded.height);
        // Index pipeline deterministic and distinct between fixtures.
        let (ph1, desc1, kp1, _r1) = index_image(&decoded.gray, decoded.width, decoded.height).unwrap();
        let (ph1b, desc1b, kp1b, _r1b) =
            index_image(&decoded.gray, decoded.width, decoded.height).unwrap();
        assert_eq!(ph1, ph1b);
        assert_eq!(desc1, desc1b);
        assert_eq!(kp1, kp1b);
        assert!(kp1 >= 20, "expected many keypoints, got {kp1}");
        assert_eq!(desc1.len(), kp1);
        let decoded_beta = decode_image_bytes(fixture_png("images/fixture_beta.png")).unwrap();
        let (ph2, desc2, _kp2, _r2) =
            index_image(&decoded_beta.gray, decoded_beta.width, decoded_beta.height).unwrap();
        assert_ne!(ph1, ph2);
        let h1 = phash_from_hex(&ph1).unwrap();
        let h2 = phash_from_hex(&ph2).unwrap();
        assert_eq!(phash_distance(&h1, &h1), 0);
        assert!(phash_distance(&h1, &h2) > 20);
        // Exact self match passes ratio test strongly; cross-card match is lower.
        let self_matches = match_descriptors(&desc1, &desc1);
        assert!(self_matches >= 8, "self matches {self_matches}");
        let cross = match_descriptors(&desc1, &desc2);
        assert!(self_matches > cross, "{self_matches} vs {cross}");
        // Brightness-shifted copy still matches via ratio descriptors.
        let bright: Vec<u8> = decoded.gray.iter().map(|&v| v.saturating_add(10)).collect();
        let (ph3, desc3, _kp3, _r3) =
            index_image(&bright, decoded.width, decoded.height).unwrap();
        let bright_matches = match_descriptors(&desc3, &desc1);
        assert!(bright_matches >= 8, "brightness matches {bright_matches}");
        assert!(phash_distance(&phash_from_hex(&ph3).unwrap(), &h1) < 40);
        // Blank image has no usable keypoints / matches nothing.
        let blank = decode_pgm(&blank_pgm()).unwrap();
        let (_phb, desc_blank, kp_blank, _rb) =
            index_image(&blank.gray, blank.width, blank.height).unwrap();
        assert_eq!(kp_blank, 0);
        assert!(desc_blank.is_empty());
        assert_eq!(match_descriptors(&desc_blank, &desc1), 0);
        // PGM and BMP decoders.
        let pgm = decode_pgm(&blank_pgm()).unwrap();
        assert_eq!(pgm.width, 32);
        assert_eq!(pgm.height, 40);
        let mut bmp = vec![0u8; 54 + 3 * 2 * 4];
        bmp[0] = b'B';
        bmp[1] = b'M';
        bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
        bmp[18..22].copy_from_slice(&2i32.to_le_bytes());
        bmp[22..26].copy_from_slice(&1i32.to_le_bytes());
        bmp[28..30].copy_from_slice(&24u16.to_le_bytes());
        bmp[54 + 2] = 255; // blue of last pixel in row -> gray ~18
        let bmp_img = decode_image_bytes(&bmp).unwrap();
        assert_eq!(bmp_img.width, 2);
        assert_eq!(bmp_img.height, 1);
        assert_eq!(bmp_img.mime, "image/bmp");
        // Large width halving keeps card recognition shape.
        let mut wide = vec![0u8; 1200 * 20];
        wide[0] = 1;
        let (halved, hw, hh) = halve_if_wide(&wide, 1200, 20);
        assert_eq!(hw, 600);
        assert_eq!(hh, 10);
        assert_eq!(halved.len(), 6000);
    }

    #[test]
    fn p41_recognition_confidence_refusal_and_history() {
        let (_dir, mut app) = temp_app();
        let alpha = fixture_png("images/fixture_alpha.png");
        let res = app
            .identify_bytes(Some(alpha), None, None, None, None, "test:scan", Some("alpha.png"))
            .unwrap();
        assert_eq!(res["status"], "recognized");
        assert_eq!(res["recognized"], true);
        assert_eq!(res["mode"], "image");
        assert_eq!(res["card"]["name"], "Fixture Alpha");
        assert_eq!(res["card"]["set_code"], "fix");
        assert_eq!(res["card"]["collector_number"], "001");
        assert_eq!(res["card"]["sfid"], "p41-fixture-alpha-0001");
        assert!(res["confidence"].as_f64().unwrap() > 0.5);
        assert!(res["match_count"].as_i64().unwrap() >= 8);
        assert_eq!(res["image_sha256"], sha256_hex(alpha));
        assert_eq!(res["bbox"]["x"], 6);
        assert!(res["scan_id"].as_i64().unwrap() >= 1);
        assert!(!res["candidates"].as_array().unwrap().is_empty());
        let scan_id = res["scan_id"].as_i64().unwrap();
        let detail = app.scan_detail(scan_id).unwrap();
        assert_eq!(detail["status"], "recognized");
        assert_eq!(detail["recognized_name"], "Fixture Alpha");
        assert_eq!(detail["filename"], "alpha.png");
        assert_eq!(detail["has_image"], true);
        let (mime, bytes) = app.scan_image(scan_id).unwrap();
        assert_eq!(mime, "image/png");
        assert_eq!(bytes, alpha);
        let list = app.scans_list(None, None, Some("recognized")).unwrap();
        assert_eq!(list["total"], 1);
        assert_eq!(list["scans"][0]["id"], scan_id);
        // Set filter restriction: tst set recognizes Delta, fix filter refuses Delta.
        let delta = fixture_png("images/fixture_delta.png");
        let res_d = app
            .identify_bytes(Some(delta), None, Some("tst"), None, None, "test:scan", None)
            .unwrap();
        assert_eq!(res_d["status"], "recognized");
        assert_eq!(res_d["card"]["name"], "Fixture Delta");
        let res_wrong_set = app
            .identify_bytes(Some(delta), None, Some("fix"), None, None, "test:scan", None)
            .unwrap();
        assert_eq!(res_wrong_set["status"], "refused");
        assert!(res_wrong_set["card"].is_null());
        // High threshold forces low_confidence refusal with top candidate visible.
        let res_high = app
            .identify_bytes(Some(alpha), None, None, Some(999), Some(0.9), "test:scan", None)
            .unwrap();
        assert_eq!(res_high["status"], "refused");
        assert_eq!(res_high["reason"], "low_confidence");
        assert!(res_high["card"].is_null());
        assert_eq!(res_high["candidates"][0]["name"], "Fixture Alpha");
        // Blank image refusal.
        let blank = blank_pgm();
        let res_blank = app
            .identify_bytes(Some(&blank), None, None, None, None, "test:scan", None)
            .unwrap();
        assert_eq!(res_blank["status"], "refused");
        assert_eq!(res_blank["reason"], "no_keypoints");
        assert_eq!(res_blank["confidence"], 0.0);
        assert!(res_blank["card"].is_null());
        // Deterministic noise image refuses without inventing a match.
        let mut noise = b"P5\n40 40\n255\n".to_vec();
        let mut state = 123456789u64;
        for _ in 0..1600 {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            noise.push((state >> 33) as u8);
        }
        let res_noise = app
            .identify_bytes(Some(&noise), None, None, None, None, "test:scan", None)
            .unwrap();
        assert_eq!(res_noise["status"], "refused");
        // Fixture OCR-token recognition path.
        let res_ocr = app
            .identify_bytes(None, Some("Fixture Alpha 001 fix"), None, None, None, "test:ocr", None)
            .unwrap();
        assert_eq!(res_ocr["status"], "recognized");
        assert_eq!(res_ocr["mode"], "ocr_fixture");
        assert_eq!(res_ocr["card"]["name"], "Fixture Alpha");
        assert_name_only_ocr(&mut app);
        let res_ocr_bad = app
            .identify_bytes(None, Some("totally unrelated text"), None, None, None, "test:ocr", None)
            .unwrap();
        assert_eq!(res_ocr_bad["status"], "refused");
        assert_eq!(res_ocr_bad["reason"], "no_match");
        // Invalid inputs.
        assert!(app
            .identify_bytes(None, None, None, None, None, "test", None)
            .unwrap_err()
            .to_string()
            .contains("bad_request"));
        assert!(app
            .identify_bytes(Some(b"junk"), None, None, None, None, "test", None)
            .unwrap_err()
            .to_string()
            .contains("bad_request"));
        assert!(app
            .identify_bytes(Some(alpha), None, None, Some(-1), None, "test", None)
            .unwrap_err()
            .to_string()
            .contains("bad_query"));
        // Data URI API path.
        let uri = fixture_data_uri("images/fixture_beta.png");
        let res_uri = app
            .identify_data_uri(Some(&uri), None, Some("fix"), None, None, "test:http", Some("b.png"))
            .unwrap();
        assert_eq!(res_uri["status"], "recognized");
        assert_eq!(res_uri["card"]["name"], "Fixture Beta");
        let summary = app.status_summary().unwrap();
        assert!(summary["scans"].as_i64().unwrap() >= 7);
        assert!(summary["recognized_scans"].as_i64().unwrap() >= 3);
        assert!(summary["refused_scans"].as_i64().unwrap() >= 4);
        assert!(app.scan_detail(99999).unwrap_err().to_string().contains("not_found"));
        assert!(app.scans_list(None, None, Some("bogus")).unwrap_err().to_string().contains("bad_query"));
    }

    fn assert_name_only_ocr(app: &mut App) {
        let r = app
            .identify_bytes(None, Some("scan shows Fixture Gamma"), None, None, None, "test:ocr", None)
            .unwrap();
        assert_eq!(r["status"], "recognized");
        assert_eq!(r["card"]["name"], "Fixture Gamma");
    }

    #[test]
    fn p41_batch_collection_decklist_workflow() {
        let (_dir, mut app) = temp_app();
        let mut results = Vec::new();
        for name in [
            "images/fixture_alpha.png",
            "images/fixture_beta.png",
            "images/fixture_gamma.png",
            "images/fixture_delta.png",
        ] {
            results.push(
                app.identify_bytes(
                    Some(fixture_png(name)),
                    None,
                    None,
                    None,
                    None,
                    "test:batch",
                    Some(name),
                )
                .unwrap(),
            );
        }
        assert_eq!(results.len(), 4);
        assert!(results.iter().all(|r| r["status"] == "recognized"));
        let names: Vec<String> = results
            .iter()
            .map(|r| r["card"]["name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            names,
            vec!["Fixture Alpha", "Fixture Beta", "Fixture Gamma", "Fixture Delta"]
        );
        // Add/remove workflow mirrors upstream add 1/4/10, remove 1/4/10/remove all.
        let a1 = app.collection_add("fixture alpha", 4, "main").unwrap();
        assert_eq!(a1["quantity"], 4);
        let a2 = app.collection_add("fix:001", 1, "main").unwrap();
        assert_eq!(a2["quantity"], 5);
        let s1 = app.collection_add("p41-fixture-beta-0002", 2, "sideboard").unwrap();
        assert_eq!(s1["quantity"], 2);
        assert_eq!(s1["board"], "sideboard");
        let summary = app.collection_summary().unwrap();
        assert_eq!(summary["count"], 2);
        assert_eq!(summary["total_copies"], 7);
        assert_eq!(summary["main_copies"], 5);
        assert_eq!(summary["sideboard_copies"], 2);
        assert_eq!(app.decklist_text().unwrap(), "5 Fixture Alpha\n\nSideboard:\n2 Fixture Beta");
        let r1 = app.collection_remove("fix:001", Some(4), false, "main").unwrap();
        assert_eq!(r1["quantity"], 1);
        assert_eq!(r1["removed"], 4);
        assert_eq!(app.decklist_text().unwrap(), "1 Fixture Alpha\n\nSideboard:\n2 Fixture Beta");
        let r2 = app.collection_remove("fix:001", None, true, "main").unwrap();
        assert_eq!(r2["quantity"], 0);
        assert_eq!(r2["removed"], 1);
        assert_eq!(app.decklist_text().unwrap(), "Sideboard:\n2 Fixture Beta");
        let r3 = app.collection_remove("fix:002", Some(1), false, "sideboard").unwrap();
        assert_eq!(r3["quantity"], 1);
        let r4 = app.collection_remove("fix:002", Some(10), false, "sideboard").unwrap();
        assert_eq!(r4["quantity"], 0);
        assert_eq!(app.decklist_text().unwrap(), "");
        // Not in collection / invalid board / quantity errors.
        assert!(app
            .collection_remove("fix:001", Some(1), false, "main")
            .unwrap_err()
            .to_string()
            .contains("not_found"));
        assert!(app
            .collection_add("fix:001", 0, "main")
            .unwrap_err()
            .to_string()
            .contains("bad_query"));
        assert!(app
            .collection_add("fix:001", 1, "weird")
            .unwrap_err()
            .to_string()
            .contains("bad_query"));
        assert!(app
            .collection_add("missing", 1, "main")
            .unwrap_err()
            .to_string()
            .contains("not_found"));
        // Add again, export txt/json, clear.
        app.collection_add("p41-fixture-gamma-0003", 3, "main").unwrap();
        app.collection_add("fix:003", 1, "sideboard").unwrap();
        let txt = app.collection_export("txt").unwrap();
        assert_eq!(txt["format"], "txt");
        assert_eq!(txt["text"], "3 Fixture Gamma\n\nSideboard:\n1 Fixture Gamma");
        assert_eq!(txt["collection"]["total_copies"], 4);
        let js = app.collection_export("json").unwrap();
        assert_eq!(js["format"], "json");
        assert_eq!(js["collection"]["entries"][0]["name"], "Fixture Gamma");
        assert!(app.collection_export("xml").unwrap_err().to_string().contains("bad_query"));
        let cleared = app.collection_clear().unwrap();
        assert_eq!(cleared["cleared_copies"], 4);
        assert_eq!(cleared["total_copies"], 0);
        assert_eq!(app.collection_summary().unwrap()["count"], 0);
        assert_eq!(app.decklist_text().unwrap(), "");
    }
}
