//! P40 — mtg_card_detector parity port (clean-room Rust implementation).
//!
//! Local card detection (classical-CV rectangles), perceptual-hash matching to
//! a SQLite index, dataset manifest import/export, deterministic transform-data
//! generation, YOLO config inspection (weights explicitly blocked), CLI/HTTP/UI
//! surfaces and provenance. No Python/OpenCV/TensorFlow runtime, no copied
//! models or upstream code/data.

pub mod annotate;
pub mod png;
pub mod vision;

use anyhow::{anyhow, bail, Context, Result};
use base64::Engine;
use png::{decode_png, encode_png, Image};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use vision::{
    compare, confidence_for, detect_cards, fingerprint, fingerprint_from_parts,
    fingerprint_to_json, round4, Fingerprint, AMBIGUOUS_MARGIN, MAX_COMBINED_DISTANCE,
};

pub const PORT_ID: &str = "p40-mtg-card-detector";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const YOLO_WEIGHTS_MISSING: &str = "weights/second_general/tiny_yolo_final.weights";
pub const LIMITATION_COUNT: usize = 5;

/// Embedded fixtures: synthetic clean-room cards, scenes, manifest and a
/// generic tiny-YOLO config fixture. Every hash is surfaced in status and
/// recorded in `<data-dir>/provenance.jsonl` on first seed.
pub static EMBEDDED_FIXTURES: &[(&str, &[u8])] = &[
    (
        "fixtures/index_manifest.json",
        include_bytes!("../fixtures/index_manifest.json"),
    ),
    (
        "fixtures/yolo_tiny.cfg",
        include_bytes!("../fixtures/yolo_tiny.cfg"),
    ),
    (
        "fixtures/cards/card_a.png",
        include_bytes!("../fixtures/cards/card_a.png"),
    ),
    (
        "fixtures/cards/card_b.png",
        include_bytes!("../fixtures/cards/card_b.png"),
    ),
    (
        "fixtures/cards/card_c.png",
        include_bytes!("../fixtures/cards/card_c.png"),
    ),
    (
        "fixtures/cards/card_degraded.png",
        include_bytes!("../fixtures/cards/card_degraded.png"),
    ),
    (
        "fixtures/cards/card_unknown.png",
        include_bytes!("../fixtures/cards/card_unknown.png"),
    ),
    (
        "fixtures/scenes/scene_one.png",
        include_bytes!("../fixtures/scenes/scene_one.png"),
    ),
    (
        "fixtures/scenes/scene_two.png",
        include_bytes!("../fixtures/scenes/scene_two.png"),
    ),
    (
        "fixtures/scenes/scene_degraded.png",
        include_bytes!("../fixtures/scenes/scene_degraded.png"),
    ),
    (
        "fixtures/scenes/scene_scaled.png",
        include_bytes!("../fixtures/scenes/scene_scaled.png"),
    ),
    (
        "fixtures/scenes/scene_unknown.png",
        include_bytes!("../fixtures/scenes/scene_unknown.png"),
    ),
    (
        "fixtures/scenes/non_card.png",
        include_bytes!("../fixtures/scenes/non_card.png"),
    ),
];

fn embedded_file(path: &str) -> Option<&'static [u8]> {
    EMBEDDED_FIXTURES
        .iter()
        .find(|(p, _)| *p == path)
        .map(|(_, b)| *b)
}

#[derive(Clone, Debug)]
pub struct CardRecord {
    pub id: i64,
    pub name: String,
    pub set_code: String,
    pub collector_number: String,
    pub image_sha256: String,
    pub width: usize,
    pub height: usize,
    pub fingerprint: Fingerprint,
    pub dhash: String,
    pub ahash: String,
    pub image_png: Vec<u8>,
    pub source: String,
}

impl CardRecord {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "set_code": self.set_code,
            "collector_number": self.collector_number,
            "image_sha256": self.image_sha256,
            "width": self.width,
            "height": self.height,
            "dhash": self.dhash,
            "ahash": self.ahash,
            "color": self.fingerprint.color.iter().map(|v| json!(v)).collect::<Vec<_>>(),
            "image_url": format!("/api/cards/{}/image", self.id)
        })
    }
}

pub struct App {
    pub data_dir: PathBuf,
    pub conn: Connection,
}

fn fixture_json() -> Result<Vec<Value>> {
    EMBEDDED_FIXTURES
        .iter()
        .map(|(path, bytes)| {
            Ok(json!({
                "path": path,
                "sha256": port_core::sha256_hex(bytes),
                "bytes": bytes.len()
            }))
        })
        .collect()
}

impl App {
    pub fn open(data_dir: &Path) -> Result<Self> {
        fs::create_dir_all(data_dir)
            .with_context(|| format!("create data dir {}", data_dir.display()))?;
        let _ = fs::set_permissions(data_dir, fs::Permissions::from_mode(0o700));
        let conn = port_core::open_db(
            data_dir,
            &[("0001_init", include_str!("../migrations/0001_init.sql"))],
        )?;
        let mut app = App {
            data_dir: data_dir.to_path_buf(),
            conn,
        };
        app.seed_if_empty()?;
        Ok(app)
    }

    fn seed_if_empty(&mut self) -> Result<()> {
        let existing: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))?;
        if existing > 0 {
            return Ok(());
        }
        for (path, bytes) in EMBEDDED_FIXTURES {
            port_core::record_provenance(
                &self.data_dir,
                &format!("embedded:{path}"),
                &port_core::sha256_hex(bytes),
                bytes.len(),
            )?;
        }
        let manifest_bytes = embedded_file("fixtures/index_manifest.json")
            .ok_or_else(|| anyhow!("internal_error: embedded manifest missing"))?;
        let manifest: Value =
            serde_json::from_slice(manifest_bytes).context("parse embedded index manifest")?;
        let cards = manifest["cards"]
            .as_array()
            .ok_or_else(|| anyhow!("internal_error: manifest cards missing"))?;
        for entry in cards {
            let name = entry["name"]
                .as_str()
                .ok_or_else(|| anyhow!("internal_error: manifest card name missing"))?;
            let set_code = entry["set_code"].as_str().unwrap_or("");
            let collector = entry["collector_number"].as_str().unwrap_or("");
            let image_rel = entry["image"]
                .as_str()
                .ok_or_else(|| anyhow!("internal_error: manifest card image missing"))?;
            let key = format!("fixtures/{image_rel}");
            let bytes = embedded_file(&key)
                .ok_or_else(|| anyhow!("internal_error: embedded image missing: {key}"))?;
            let img = decode_png(bytes).map_err(|e| anyhow!("{e}"))?;
            let fp = fingerprint(&img);
            let sha = port_core::sha256_hex(bytes);
            self.upsert_card(
                name,
                set_code,
                collector,
                &img,
                &fp,
                &sha,
                bytes,
                "embedded:index_manifest",
            )?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn upsert_card(
        &self,
        name: &str,
        set_code: &str,
        collector: &str,
        img: &Image,
        fp: &Fingerprint,
        sha: &str,
        bytes: &[u8],
        source: &str,
    ) -> Result<(i64, bool)> {
        let dhash = format!("{:016x}", fp.dhash);
        let ahash = format!("{:016x}", fp.ahash);
        let color_json =
            serde_json::to_string(&fp.color.iter().map(|v| json!(v)).collect::<Vec<_>>())?;
        let existing: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM cards WHERE name = ?1 AND set_code = ?2 AND collector_number = ?3",
                params![name, set_code, collector],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = existing {
            self.conn.execute(
                "UPDATE cards SET image_sha256=?1, width=?2, height=?3, dhash=?4, ahash=?5,
                 color_json=?6, image_png=?7, source=?8 WHERE id=?9",
                params![
                    sha,
                    img.width as i64,
                    img.height as i64,
                    dhash,
                    ahash,
                    color_json,
                    bytes,
                    source,
                    id
                ],
            )?;
            Ok((id, false))
        } else {
            self.conn.execute(
                "INSERT INTO cards(name,set_code,collector_number,image_sha256,width,height,
                 dhash,ahash,color_json,image_png,source) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
                params![
                    name,
                    set_code,
                    collector,
                    sha,
                    img.width as i64,
                    img.height as i64,
                    dhash,
                    ahash,
                    color_json,
                    bytes,
                    source
                ],
            )?;
            Ok((self.conn.last_insert_rowid(), true))
        }
    }

    fn fetch_records(&self) -> Result<Vec<CardRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id,name,set_code,collector_number,image_sha256,width,height,dhash,ahash,
             color_json,image_png,source FROM cards ORDER BY id",
        )?;
        let rows = stmt.query_map([], |row| {
            let color_json: String = row.get(9)?;
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, i64>(6)?,
                row.get::<_, String>(7)?,
                row.get::<_, String>(8)?,
                color_json,
                row.get::<_, Vec<u8>>(10)?,
                row.get::<_, String>(11)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (
                id,
                name,
                set_code,
                collector_number,
                image_sha256,
                width,
                height,
                dhash,
                ahash,
                color_json,
                image_png,
                source,
            ) = row?;
            let color_vec: Vec<u8> = serde_json::from_str(&color_json).unwrap_or_default();
            if color_vec.len() != 48 {
                bail!("internal_error: corrupt color signature for card {id}");
            }
            let mut color = [0u8; 48];
            color.copy_from_slice(&color_vec);
            let fp = fingerprint_from_parts(&dhash, &ahash, &color)
                .ok_or_else(|| anyhow!("internal_error: corrupt fingerprint for card {id}"))?;
            out.push(CardRecord {
                id,
                name,
                set_code,
                collector_number,
                image_sha256,
                width: width as usize,
                height: height as usize,
                fingerprint: fp,
                dhash,
                ahash,
                image_png,
                source,
            });
        }
        Ok(out)
    }

    pub fn card_count(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))?)
    }

    pub fn health_extra(&self) -> Result<Value> {
        let cards = self.card_count()?;
        Ok(json!({
            "cards": cards,
            "index_entries": cards,
            "fixtures": EMBEDDED_FIXTURES.len(),
            "yolo_weights_available": false,
            "limitations": LIMITATION_COUNT,
            "api": "/api"
        }))
    }

    pub fn status_summary(&self) -> Result<Value> {
        let cards = self.card_count()?;
        let yolo = self.yolo_status(
            std::str::from_utf8(embedded_file("fixtures/yolo_tiny.cfg").unwrap_or(b""))
                .unwrap_or(""),
        )?;
        Ok(json!({
            "port": PORT_ID,
            "version": VERSION,
            "runtime": "rust-single-binary",
            "cards": cards,
            "index_entries": cards,
            "source_policy": {
                "runtime": "rust-single-binary",
                "python_runtime": false,
                "tensorflow_runtime": false,
                "opencv_runtime": false,
                "network": false,
                "scraping": false,
                "copied_models": false,
                "synthetic_fixtures": true
            },
            "dataset": self.dataset_summary()?,
            "fixtures": fixture_json()?,
            "yolo": yolo["weights"],
            "yolo_config": {
                "sha256": yolo["config_sha256"],
                "blocks": yolo["config"]["blocks"],
                "sections": yolo["config"]["sections"],
                "net": yolo["config"]["net"],
                "filters": yolo["config"]["filters"]
            },
            "limitations": self.limitations()?,
            "provenance": {
                "file": "provenance.jsonl",
                "fixture_records_recorded": true
            }
        }))
    }

    pub fn dataset_summary(&self) -> Result<Value> {
        Ok(json!({
            "cards": self.card_count()?,
            "embedded_fixture_cards": 3,
            "import_manifest": true,
            "export_manifest": true,
            "network": false,
            "scryfall_live_fetch": {
                "available": false,
                "mode": "user-supplied manifest/snapshot importer",
                "note": "No network fetch is performed by the single binary; import a user-supplied Scryfall-shaped manifest with `import` or POST /api/import."
            }
        }))
    }

    pub fn list_cards(&self, q: Option<&str>) -> Result<Value> {
        let records = self.fetch_records()?;
        let needle = q.unwrap_or("").trim().to_lowercase();
        let filtered: Vec<&CardRecord> = records
            .iter()
            .filter(|c| {
                needle.is_empty()
                    || c.name.to_lowercase().contains(&needle)
                    || c.set_code.to_lowercase().contains(&needle)
                    || c.collector_number.to_lowercase().contains(&needle)
            })
            .collect();
        Ok(json!({
            "total": filtered.len(),
            "count": filtered.len(),
            "cards": filtered.iter().map(|c| c.to_json()).collect::<Vec<_>>()
        }))
    }

    pub fn card_image(&self, id: i64) -> Result<(Vec<u8>, String)> {
        let row: Option<(Vec<u8>, String, String)> = self
            .conn
            .query_row(
                "SELECT image_png, image_sha256, name FROM cards WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        match row {
            Some((bytes, _sha, _name)) => Ok((bytes, "image/png".to_string())),
            None => Err(anyhow!("not_found: card {id} not found")),
        }
    }

    pub fn detect_bytes(&self, bytes: &[u8]) -> Result<Value> {
        let img = decode_png(bytes).map_err(|e| anyhow!(e))?;
        let detections = detect_cards(&img);
        Ok(json!({
            "status": "ok",
            "image": {"width": img.width, "height": img.height},
            "count": detections.len(),
            "detections": detections.iter().map(|d| d.to_json()).collect::<Vec<_>>()
        }))
    }

    pub fn identify_bytes(&self, bytes: &[u8]) -> Result<Value> {
        let img = decode_png(bytes).map_err(|e| anyhow!(e))?;
        let detections = detect_cards(&img);
        let index = self.fetch_records()?;
        if detections.is_empty() {
            let aspect = if img.height > 0 {
                round4(img.width as f64 / img.height as f64)
            } else {
                0.0
            };
            return Ok(json!({
                "status": "refused",
                "reason": "not_card",
                "detail": format!(
                    "no card-like rectangles detected in {}x{} image (image aspect {:.4}, expected card aspect ~{:.4})",
                    img.width, img.height, aspect, vision::CARD_ASPECT
                ),
                "image": {"width": img.width, "height": img.height, "aspect_ratio": aspect},
                "index_entries": index.len(),
                "matches": 0,
                "refusals": 0,
                "detections": []
            }));
        }
        let mut items = Vec::new();
        let mut matches = 0usize;
        let mut refusals = 0usize;
        for det in &detections {
            let crop = img.crop(det.x, det.y, det.width, det.height);
            let fp = fingerprint(&crop);
            let match_result = identify_fingerprint(&fp, &index);
            if match_result["status"] == "matched" {
                matches += 1;
            } else {
                refusals += 1;
            }
            let mut item = det.to_json();
            if let Some(obj) = item.as_object_mut() {
                obj.insert("fingerprint".to_string(), fingerprint_to_json(&fp));
                obj.insert("result".to_string(), match_result);
            }
            items.push(item);
        }
        let status = if matches > 0 && refusals == 0 {
            "matched"
        } else if matches > 0 {
            "partial"
        } else {
            "refused"
        };
        Ok(json!({
            "status": status,
            "image": {"width": img.width, "height": img.height},
            "index_entries": index.len(),
            "matches": matches,
            "refusals": refusals,
            "detections": items
        }))
    }

    /// Detect/identify an image and render the upstream-style annotated PNG
    /// (green boxes + green name bands with white text). Returns the PNG bytes
    /// plus the JSON result enriched with an `annotated` metadata object.
    pub fn annotate_bytes(&self, bytes: &[u8], mode: &str) -> Result<(Vec<u8>, Value)> {
        let img = decode_png(bytes).map_err(|e| anyhow!(e))?;
        let result = match mode {
            "identify" => self.identify_bytes(bytes)?,
            "detect" => self.detect_bytes(bytes)?,
            other => bail!("bad_query: mode must be identify or detect (got '{other}')"),
        };
        let mut annotations = Vec::new();
        if let Some(dets) = result["detections"].as_array() {
            for det in dets {
                let Some(b) = det["box"].as_object() else {
                    continue;
                };
                let x = b["x"].as_u64().unwrap_or(0) as usize;
                let y = b["y"].as_u64().unwrap_or(0) as usize;
                let width = b["width"].as_u64().unwrap_or(0) as usize;
                let height = b["height"].as_u64().unwrap_or(0) as usize;
                let label = if mode == "identify" {
                    let res = &det["result"];
                    if res["status"] == "matched" {
                        res["card"]["name"].as_str().unwrap_or("card").to_string()
                    } else {
                        res["reason"].as_str().unwrap_or("card").to_string()
                    }
                } else {
                    "card".to_string()
                };
                annotations.push(annotate::Annotation {
                    x,
                    y,
                    width,
                    height,
                    label,
                });
            }
        }
        let annotated = annotate::draw_annotations(&img, &annotations);
        let png_bytes = encode_png(&annotated);
        let mut meta = result;
        if let Some(obj) = meta.as_object_mut() {
            obj.insert(
                "annotated".to_string(),
                json!({
                    "mode": mode,
                    "width": annotated.width,
                    "height": annotated.height,
                    "boxes": annotations.len(),
                    "format": "png",
                    "bytes": png_bytes.len()
                }),
            );
        }
        Ok((png_bytes, meta))
    }

    pub fn import_manifest(
        &mut self,
        raw: &str,
        base_dir: Option<&Path>,
        source_label: &str,
    ) -> Result<Value> {
        let doc: Value = serde_json::from_str(raw)
            .map_err(|e| anyhow!("bad_request: invalid manifest JSON: {e}"))?;
        let cards = doc["cards"]
            .as_array()
            .ok_or_else(|| anyhow!("bad_request: manifest must contain a cards array"))?;
        if cards.is_empty() {
            bail!("bad_request: manifest cards array is empty");
        }
        let mut inserted = 0usize;
        let mut updated = 0usize;
        let mut images = 0usize;
        for (idx, entry) in cards.iter().enumerate() {
            let name = entry["name"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| anyhow!("bad_request: cards[{idx}].name is required"))?;
            let set_code = entry["set_code"].as_str().unwrap_or("");
            let collector = entry["collector_number"].as_str().unwrap_or("");
            let image_bytes: Vec<u8> = if let Some(b64) = entry["image_png_base64"].as_str() {
                base64::engine::general_purpose::STANDARD
                    .decode(b64.trim())
                    .map_err(|e| {
                        anyhow!("bad_request: cards[{idx}] invalid image_png_base64: {e}")
                    })?
            } else if let Some(rel) = entry["image"].as_str() {
                let p = PathBuf::from(rel);
                let full = if p.is_absolute() {
                    p
                } else if let Some(base) = base_dir {
                    base.join(p)
                } else {
                    p
                };
                fs::read(&full).map_err(|e| {
                    anyhow!(
                        "bad_request: cards[{idx}] cannot read {}: {e}",
                        full.display()
                    )
                })?
            } else {
                bail!("bad_request: cards[{idx}] needs image or image_png_base64");
            };
            let img = decode_png(&image_bytes)
                .map_err(|e| anyhow!("bad_request: cards[{idx}] invalid image: {e}"))?;
            let fp = fingerprint(&img);
            let sha = port_core::sha256_hex(&image_bytes);
            let (_, was_insert) = self.upsert_card(
                name,
                set_code,
                collector,
                &img,
                &fp,
                &sha,
                &image_bytes,
                source_label,
            )?;
            if was_insert {
                inserted += 1;
            } else {
                updated += 1;
            }
            images += 1;
            port_core::record_provenance(
                &self.data_dir,
                &format!("{source_label}:image:{name}"),
                &sha,
                image_bytes.len(),
            )?;
        }
        let manifest_sha = port_core::sha256_hex(raw.as_bytes());
        port_core::record_provenance(&self.data_dir, source_label, &manifest_sha, raw.len())?;
        Ok(json!({
            "ok": true,
            "cards": cards.len(),
            "inserted": inserted,
            "updated": updated,
            "images": images,
            "manifest_sha256": manifest_sha,
            "provenance_recorded": true,
            "source": source_label
        }))
    }

    pub fn export_manifest(&self) -> Result<Value> {
        let records = self.fetch_records()?;
        let mut cards = Vec::new();
        for rec in &records {
            let mut item = rec.to_json();
            if let Some(obj) = item.as_object_mut() {
                obj.insert(
                    "image_png_base64".to_string(),
                    json!(base64::engine::general_purpose::STANDARD.encode(&rec.image_png)),
                );
                obj.remove("id");
                obj.remove("image_url");
            }
            cards.push(item);
        }
        Ok(json!({
            "port": PORT_ID,
            "version": VERSION,
            "source": "local index export",
            "count": cards.len(),
            "cards": cards
        }))
    }

    pub fn export_dir(&self, out: &Path) -> Result<Value> {
        fs::create_dir_all(out.join("images"))?;
        let records = self.fetch_records()?;
        let mut files = Vec::new();
        for rec in &records {
            let rel = format!("images/card_{}.png", rec.id);
            let dest = out.join(&rel);
            fs::write(&dest, &rec.image_png)?;
            files.push(json!({
                "path": rel,
                "sha256": port_core::sha256_hex(&rec.image_png),
                "bytes": rec.image_png.len()
            }));
        }
        let manifest = self.export_manifest()?;
        let manifest_bytes = serde_json::to_vec_pretty(&manifest)?;
        fs::write(out.join("manifest.json"), &manifest_bytes)?;
        files.push(json!({
            "path": "manifest.json",
            "sha256": port_core::sha256_hex(&manifest_bytes),
            "bytes": manifest_bytes.len()
        }));
        Ok(json!({
            "exported": true,
            "format": "dir",
            "out_dir": out.display().to_string(),
            "cards": records.len(),
            "files": files
        }))
    }

    pub fn transform_execute(&self, seed: u64, out_dir: &Path) -> Result<Value> {
        let records = self.fetch_records()?;
        if records.is_empty() {
            bail!("bad_request: index is empty; import cards before building transform dataset");
        }
        let off = (seed % 17) as usize;
        let canvas_w = 416usize;
        let canvas_h = 416usize;
        let bg = [242u8, 242, 236];
        let mut train = Image::new(canvas_w, canvas_h, bg);
        let mut test = Image::new(canvas_w, canvas_h, bg);
        let mut train_labels = Vec::new();
        let mut test_labels = Vec::new();

        let place = |canvas: &mut Image,
                     labels: &mut Vec<Value>,
                     rec: &CardRecord,
                     ox: usize,
                     oy: usize|
         -> Result<()> {
            let card_img = decode_png(&rec.image_png).map_err(|e| anyhow!(e))?;
            canvas.paste(&card_img, ox, oy);
            labels.push(json!({
                "name": rec.name,
                "set_code": rec.set_code,
                "collector_number": rec.collector_number,
                "bbox": [ox, oy, card_img.width, card_img.height]
            }));
            Ok(())
        };

        place(&mut train, &mut train_labels, &records[0], 32 + off, 64)?;
        if let Some(second) = records.get(1) {
            place(&mut train, &mut train_labels, second, 224 + off, 96)?;
        }
        let test_card = records.get(2).unwrap_or(&records[0]);
        place(&mut test, &mut test_labels, test_card, 128 + off, 120)?;

        fs::create_dir_all(out_dir.join("images"))?;
        let files_to_write: Vec<(&str, Vec<u8>)> = vec![
            ("images/train_001.png", encode_png(&train)),
            ("images/test_001.png", encode_png(&test)),
        ];
        let labels_doc = json!({
            "seed": seed,
            "images": [
                {"file": "images/train_001.png", "split": "train", "width": canvas_w, "height": canvas_h, "cards": train_labels},
                {"file": "images/test_001.png", "split": "test", "width": canvas_w, "height": canvas_h, "cards": test_labels}
            ]
        });
        let labels_bytes = serde_json::to_vec_pretty(&labels_doc)?;
        let train_txt = "images/train_001.png\n";
        let test_txt = "images/test_001.png\n";
        let mut files = Vec::new();
        for (rel, bytes) in files_to_write {
            let dest = out_dir.join(rel);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&dest, &bytes)?;
            files.push(json!({
                "path": rel,
                "sha256": port_core::sha256_hex(&bytes),
                "bytes": bytes.len()
            }));
        }
        for (rel, bytes) in [
            ("labels.json", labels_bytes.as_slice()),
            ("train.txt", train_txt.as_bytes()),
            ("test.txt", test_txt.as_bytes()),
        ] {
            fs::write(out_dir.join(rel), bytes)?;
            files.push(json!({
                "path": rel,
                "sha256": port_core::sha256_hex(bytes),
                "bytes": bytes.len()
            }));
        }
        Ok(json!({
            "ok": true,
            "written": true,
            "seed": seed,
            "out_dir": out_dir.display().to_string(),
            "images": 2,
            "source_cards": records.len(),
            "labels": {
                "train_cards": train_labels.len(),
                "test_cards": test_labels.len(),
                "labels_sha256": port_core::sha256_hex(&labels_bytes)
            },
            "files": files,
            "labels_doc": labels_doc
        }))
    }

    pub fn yolo_status(&self, cfg_text: &str) -> Result<Value> {
        let config = parse_yolo_cfg(cfg_text)?;
        Ok(json!({
            "ok": true,
            "config": config,
            "config_sha256": port_core::sha256_hex(cfg_text.as_bytes()),
            "weights": {
                "available": false,
                "asset": null,
                "missing": YOLO_WEIGHTS_MISSING,
                "reason": "Upstream repository has no LICENSE file and ships multi-megabyte binary weights; clean-room port does not copy or fabricate model weights."
            }
        }))
    }

    pub fn yolo_infer(&self, _image: &[u8]) -> Result<Value> {
        Err(anyhow!(
            "blocked_missing_weights: {YOLO_WEIGHTS_MISSING} is absent; upstream has no LICENSE and weights are not redistributed; no inference is fabricated"
        ))
    }

    pub fn limitations(&self) -> Result<Value> {
        Ok(json!({
            "upstream": "hj3yoo/mtg_card_detector README/card_detector behavior notes (clean-room reference only)",
            "documented_in": "crates/port-p40-mtg-card-detector/NOTICE.md#limitations",
            "count": LIMITATION_COUNT,
            "limitations": [
                {
                    "id": "obscured_cards",
                    "behavior": "Partially obscured cards where only a fraction is visible are not detected.",
                    "port_behavior": "Detector requires a complete, full-frame rectangular foreground component."
                },
                {
                    "id": "lighting_glare",
                    "behavior": "Detection is fragile against glaring or strong lighting variations.",
                    "port_behavior": "Local fixtures cover mild brightness degradation only; no adaptive illumination model is claimed."
                },
                {
                    "id": "skewed_cards",
                    "behavior": "Skewed or rotated cards cannot be detected as cards.",
                    "port_behavior": "Axis-aligned bounding components with card-like aspect ratio only; no perspective/rotation recovery."
                },
                {
                    "id": "overlapping_cards",
                    "behavior": "Overlapping cards are not split into individual bounding boxes.",
                    "port_behavior": "Adjacent/overlapping foreground pixels form one connected component."
                },
                {
                    "id": "yolo_model",
                    "behavior": "Historical tiny-YOLO training/inference assets are not portable directly.",
                    "port_behavior": "Config parsing is provided; inference is blocked pending licensed model weights (see YOLO row)."
                }
            ]
        }))
    }
}

fn identify_fingerprint(fp: &Fingerprint, index: &[CardRecord]) -> Value {
    if index.is_empty() {
        return json!({
            "status": "refused",
            "reason": "empty_index",
            "detail": "the scan index has no entries"
        });
    }
    let mut scored: Vec<(vision::Comparison, usize)> = index
        .iter()
        .enumerate()
        .map(|(i, rec)| (compare(fp, &rec.fingerprint), i))
        .collect();
    scored.sort_by_key(|(cmp, _)| cmp.combined);
    let (best, best_idx) = scored[0];
    let best_card = &index[best_idx];
    if best.combined > MAX_COMBINED_DISTANCE {
        return json!({
            "status": "refused",
            "reason": "unknown_card",
            "detail": format!(
                "nearest indexed card {} has combined distance {} > {}",
                best_card.name, best.combined, MAX_COMBINED_DISTANCE
            ),
            "combined_distance": best.combined,
            "threshold": MAX_COMBINED_DISTANCE,
            "dhash_distance": best.dhash_distance,
            "ahash_distance": best.ahash_distance,
            "color_delta": best.color_delta
        });
    }
    if scored.len() > 1 {
        let (second, second_idx) = scored[1];
        if second.combined <= best.combined + AMBIGUOUS_MARGIN {
            return json!({
                "status": "refused",
                "reason": "ambiguous_match",
                "detail": format!(
                    "top matches {} and {} are within margin {} (combined {} / {})",
                    best_card.name,
                    index[second_idx].name,
                    AMBIGUOUS_MARGIN,
                    best.combined,
                    second.combined
                ),
                "combined_distance": best.combined,
                "second_distance": second.combined,
                "ambiguous_margin": AMBIGUOUS_MARGIN
            });
        }
    }
    json!({
        "status": "matched",
        "card": {
            "id": best_card.id,
            "name": best_card.name,
            "set_code": best_card.set_code,
            "collector_number": best_card.collector_number,
            "image_sha256": best_card.image_sha256,
            "width": best_card.width,
            "height": best_card.height
        },
        "confidence": confidence_for(best.combined),
        "combined_distance": best.combined,
        "dhash_distance": best.dhash_distance,
        "ahash_distance": best.ahash_distance,
        "color_delta": best.color_delta,
        "threshold": MAX_COMBINED_DISTANCE
    })
}

/// List embedded clean-room PNG fixtures that the UI can offer as demo
/// samples (scene cards and card images only; manifest/cfg are not images).
pub fn fixture_catalog() -> Value {
    let mut scenes = Vec::new();
    let mut cards = Vec::new();
    for (path, bytes) in EMBEDDED_FIXTURES {
        if !path.ends_with(".png") {
            continue;
        }
        let name = path.rsplit('/').next().unwrap_or(path).to_string();
        let rel = path.trim_start_matches("fixtures/").to_string();
        let item = json!({
            "name": name,
            "path": rel,
            "url": format!("/api/fixtures/{rel}"),
            "sha256": port_core::sha256_hex(bytes),
            "bytes": bytes.len()
        });
        if path.starts_with("fixtures/scenes/") {
            scenes.push(item);
        } else if path.starts_with("fixtures/cards/") {
            cards.push(item);
        }
    }
    json!({
        "scenes": scenes,
        "cards": cards,
        "scene_count": scenes.len(),
        "card_count": cards.len()
    })
}

/// Return an embedded clean-room PNG fixture by relative path (`scenes/...` or
/// `cards/...`), refusing traversal or non-PNG embedded files.
pub fn fixture_png(rel: &str) -> Option<&'static [u8]> {
    if !(rel.starts_with("scenes/") || rel.starts_with("cards/")) || !rel.ends_with(".png") {
        return None;
    }
    let key = format!("fixtures/{rel}");
    embedded_file(&key)
}

pub fn parse_yolo_cfg(text: &str) -> Result<Value> {
    let mut blocks: Vec<(String, Vec<(String, String)>)> = Vec::new();
    let mut current: Option<(String, Vec<(String, String)>)> = None;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            if let Some(block) = current.take() {
                blocks.push(block);
            }
            let section = line[1..line.len() - 1].trim().to_lowercase();
            if section.is_empty() {
                bail!("bad_request: empty yolo cfg section");
            }
            current = Some((section, Vec::new()));
        } else if let Some((_, params)) = current.as_mut() {
            let (k, v) = line
                .split_once('=')
                .ok_or_else(|| anyhow!("bad_request: malformed yolo cfg line: {line}"))?;
            params.push((k.trim().to_string(), v.trim().to_string()));
        } else {
            bail!("bad_request: yolo cfg line outside section: {line}");
        }
    }
    if let Some(block) = current.take() {
        blocks.push(block);
    }
    if blocks.is_empty() {
        bail!("bad_request: no yolo cfg sections found");
    }
    let sections: Vec<String> = blocks.iter().map(|(s, _)| s.clone()).collect();
    let param = |section: &str, key: &str| -> Option<String> {
        blocks
            .iter()
            .find(|(s, _)| s == section)
            .and_then(|(_, params)| params.iter().find(|(k, _)| k == key))
            .map(|(_, v)| v.clone())
    };
    let int_param = |section: &str, key: &str| -> Option<i64> {
        param(section, key).and_then(|v| v.parse::<i64>().ok())
    };
    let filters: Vec<i64> = blocks
        .iter()
        .filter(|(s, _)| s == "convolutional")
        .filter_map(|(_, params)| {
            params
                .iter()
                .find(|(k, _)| k == "filters")
                .and_then(|(_, v)| v.parse::<i64>().ok())
        })
        .collect();
    let region_anchors: Vec<f64> = param("region", "anchors")
        .map(|v| {
            v.split_whitespace()
                .flat_map(|pair| pair.split(','))
                .filter_map(|part| part.parse::<f64>().ok())
                .collect()
        })
        .unwrap_or_default();
    let mut block_details = Vec::new();
    for (section, params) in &blocks {
        let mut obj = serde_json::Map::new();
        obj.insert("section".to_string(), json!(section));
        for (k, v) in params {
            if let Ok(n) = v.parse::<i64>() {
                obj.insert(k.clone(), json!(n));
            } else if let Ok(f) = v.parse::<f64>() {
                obj.insert(k.clone(), json!(f));
            } else {
                obj.insert(k.clone(), json!(v));
            }
        }
        block_details.push(Value::Object(obj));
    }
    Ok(json!({
        "ok": true,
        "blocks": blocks.len(),
        "sections": sections,
        "net": {
            "width": int_param("net", "width"),
            "height": int_param("net", "height"),
            "channels": int_param("net", "channels"),
            "batch": int_param("net", "batch")
        },
        "filters": filters,
        "region": {
            "classes": int_param("region", "classes"),
            "num": int_param("region", "num"),
            "coords": int_param("region", "coords"),
            "anchors": region_anchors
        },
        "block_details": block_details
    }))
}
