//! P43 — `port-p43-mtg-scanner` CLI, HTTP API and embedded UI.

use anyhow::{anyhow, bail, Context, Result};
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use port_core::{health_payload, open_db, record_provenance, resolve_data_dir, sha256_hex};
use port_p43_mtg_scanner as lib;
use port_p43_mtg_scanner::{
    embedded_font, embedded_manifest, embedded_sets, fixture_hashes, known_extensions, map_filter,
    ocr_bmp, parse_ocr, run_regression, validate_angle, validate_filter_rule,
    write_results_file, CardData, FilterRule, Font, MIGRATION_SQL, PORT_ID, RESULTS_SCHEMA,
    STATE_SCHEMA, WORKFLOW_STATES, WORKFLOW_STAGE_SECONDS,
};
use rusqlite::{params, Connection, OptionalExtension};
use rust_embed::RustEmbed;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path as FsPath, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const ROUTE_COUNT: usize = 24;
const DEFAULT_HTTP_ADDR: &str = "127.0.0.1:18143";
const ATTRIBUTION: &str = lib::ATTRIBUTION;

#[derive(RustEmbed)]
#[folder = "assets/"]
struct OwnAssets;

#[derive(ClapParser)]
#[command(
    name = "port-p43-mtg-scanner",
    version,
    about = "Clean-room local-first MTG card scanner port (OCR, filter bins, batch queue, serve)"
)]
struct Cli {
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    #[arg(long, global = true)]
    headless: bool,
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    #[arg(long, global = true)]
    import: Option<PathBuf>,
    #[arg(long, global = true)]
    export: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    Scan {
        #[arg(required = true)]
        paths: Vec<String>,
        #[arg(long, default_value = "json")]
        format: String,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    Parse {
        text: String,
        #[arg(long, default_value = "json")]
        format: String,
    },
    Filters {
        #[command(subcommand)]
        cmd: FiltersCmd,
    },
    Config {
        #[command(subcommand)]
        cmd: ConfigCmd,
    },
    Queue {
        #[command(subcommand)]
        cmd: QueueCmd,
    },
    Batch {
        dir: PathBuf,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long, default_value = "json")]
        format: String,
    },
    Scans {
        #[command(subcommand)]
        cmd: ScansCmd,
    },
    Sets {
        #[arg(long)]
        query: Option<String>,
    },
    Workflow,
    Regression {
        #[arg(long, default_value = "json")]
        format: String,
    },
    Provenance,
    Export {
        file: PathBuf,
    },
    Import {
        file: PathBuf,
    },
    Serve {
        #[arg(long, default_value = DEFAULT_HTTP_ADDR)]
        addr: String,
    },
}

#[derive(Subcommand)]
enum FiltersCmd {
    List,
    Set {
        #[arg(long)]
        index: u8,
        #[arg(long = "type")]
        card_type: Option<String>,
        #[arg(long)]
        ext: Option<String>,
    },
    Clear {
        #[arg(long)]
        index: u8,
    },
}

#[derive(Subcommand)]
enum ConfigCmd {
    List,
    Get { key: String },
    Set {
        key: String,
        #[arg(allow_hyphen_values = true)]
        value: String,
    },
}

#[derive(Subcommand)]
enum QueueCmd {
    Batch {
        dir: PathBuf,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long, default_value = "json")]
        format: String,
    },
    List,
}

#[derive(Subcommand)]
enum ScansCmd {
    List {
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    Get {
        id: i64,
    },
}

fn main() {
    if let Err(err) = run() {
        eprintln!("error: {err:#}");
        std::process::exit(1);
    }
}

fn print_json(value: &Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".into())
    );
}

fn preprocess_args() -> Vec<std::ffi::OsString> {
    let mut args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    let known = [
        "scan", "parse", "filters", "config", "queue", "batch", "scans", "sets", "workflow",
        "regression", "provenance", "export", "import", "serve", "help",
    ];
    let mut i = 1usize;
    while i < args.len() {
        let s = args[i].to_string_lossy().to_string();
        if matches!(s.as_str(), "--data-dir" | "--config" | "--import" | "--export") {
            i += 2;
            continue;
        }
        if s.starts_with('-') {
            i += 1;
            continue;
        }
        if !known.contains(&s.as_str()) {
            args.insert(i, "scan".into());
        }
        break;
    }
    args
}

fn now_ts() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Database helpers
// ---------------------------------------------------------------------------

fn seed_sets(conn: &Connection) -> Result<usize> {
    let sets = embedded_sets()?;
    let existing: i64 = conn.query_row("SELECT COUNT(*) FROM sets", [], |r| r.get(0))?;
    if existing > 0 {
        return Ok(0);
    }
    let tx = conn.unchecked_transaction()?;
    for s in &sets {
        tx.execute(
            "INSERT INTO sets(code, name, release_date, card_count) VALUES (?1, ?2, ?3, ?4)",
            params![s.code, s.name, s.release_date, s.card_count],
        )?;
    }
    tx.commit()?;
    Ok(sets.len())
}

fn get_setting(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
            r.get::<_, String>(0)
        })
        .optional()?)
}

fn set_setting(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO settings(key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

fn current_angle(conn: &Connection) -> Result<f64> {
    match get_setting(conn, "angle")? {
        Some(raw) => validate_angle(&json!(raw)),
        None => Ok(lib::DEFAULT_ANGLE),
    }
}

fn load_rules(conn: &Connection) -> Result<BTreeMap<u8, FilterRule>> {
    let mut stmt = conn.prepare("SELECT filter_index, type, ext FROM filters ORDER BY filter_index")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, u8>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<String>>(2)?,
        ))
    })?;
    let mut rules = BTreeMap::new();
    for row in rows {
        let (index, card_type, ext) = row?;
        rules.insert(index, FilterRule { card_type, ext });
    }
    Ok(rules)
}

fn save_rule(conn: &Connection, index: u8, rule: &FilterRule) -> Result<()> {
    conn.execute(
        "INSERT INTO filters(filter_index, type, ext, updated_at)
         VALUES (?1, ?2, ?3, datetime('now'))
         ON CONFLICT(filter_index) DO UPDATE SET
           type = excluded.type, ext = excluded.ext, updated_at = datetime('now')",
        params![index, rule.card_type, rule.ext],
    )?;
    Ok(())
}

fn clear_rule(conn: &Connection, index: u8) -> Result<bool> {
    let changed = conn.execute("DELETE FROM filters WHERE filter_index = ?1", params![index])?;
    Ok(changed > 0)
}

fn validate_extension_catalog(conn: &Connection) -> Result<BTreeSet<String>> {
    let mut stmt = conn.prepare("SELECT code FROM sets")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    let mut set = BTreeSet::new();
    for row in rows {
        set.insert(row?.to_ascii_uppercase());
    }
    if set.is_empty() {
        return known_extensions();
    }
    Ok(set)
}

fn fixtures_dir(data_dir: &FsPath) -> Result<PathBuf> {
    let dir = data_dir.join("fixtures");
    if !dir.exists() {
        fs::create_dir_all(&dir)?;
    }
    let marker = dir.join(".seeded");
    if !marker.exists() {
        for (name, bytes) in lib::fixture_image_entries() {
            let target = dir.join(name.rsplit('/').next().unwrap_or(name));
            fs::write(&target, bytes)?;
        }
        fs::write(dir.join("manifest.json"), lib::FIXTURE_MANIFEST)?;
        fs::write(&marker, "1\n")?;
    }
    Ok(dir)
}

// ---------------------------------------------------------------------------
// Scan pipeline (shared by CLI and HTTP)
// ---------------------------------------------------------------------------

struct Pipeline {
    font: Font,
    known: BTreeSet<String>,
}

impl Pipeline {
    fn load(conn: &Connection) -> Result<Self> {
        Ok(Self {
            font: embedded_font()?,
            known: validate_extension_catalog(conn)?,
        })
    }
}

fn status_for_bin(bin: &str) -> &'static str {
    if bin == "2" {
        "unreadable"
    } else if bin.chars().all(|c| c.is_ascii_digit()) && !bin.is_empty() {
        "routed"
    } else {
        "unassigned"
    }
}

fn workflow_steps() -> Value {
    let mut steps = Vec::new();
    for (state, seconds) in WORKFLOW_STATES.iter().zip(WORKFLOW_STAGE_SECONDS.iter()) {
        steps.push(json!({"state": state, "seconds": seconds}));
    }
    json!(steps)
}

fn scan_report(
    conn: &Connection,
    _data_dir: &FsPath,
    pipeline: &Pipeline,
    source: &str,
    filename: Option<&str>,
    bytes: &[u8],
    batch_id: Option<&str>,
) -> Result<Value> {
    let sha = sha256_hex(bytes);
    let ocr = ocr_bmp(bytes, &pipeline.font, 150)?;
    let card = parse_ocr(&ocr.text, &pipeline.known);
    let rules = load_rules(conn)?;
    let (bin, label) = map_filter(&card, &rules);
    let status = status_for_bin(&bin);
    let bands: Vec<Value> = ocr
        .bands
        .iter()
        .map(|b| json!({"y": b.y, "height": b.height, "text": b.text, "confidence": (b.confidence * 1000.0).round() / 1000.0}))
        .collect();
    let duration_ms = (WORKFLOW_STAGE_SECONDS.iter().sum::<f64>() * 1000.0).round() as i64;
    let workflow = workflow_steps();
    conn.execute(
        "INSERT INTO scans(batch_id, source_path, filename, ocr_text, number, extention, lang, type, filter_bin, filter_label, status, confidence, workflow_json, image_sha256, duration_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            batch_id,
            source,
            filename,
            ocr.text,
            card.number,
            card.extention,
            card.lang,
            card.card_type,
            bin,
            label,
            status,
            ocr.confidence,
            workflow.to_string(),
            sha,
            duration_ms
        ],
    )?;
    let id = conn.last_insert_rowid();
    Ok(json!({
        "schema": "p43-scan-v1",
        "id": id,
        "batch_id": batch_id,
        "source": source,
        "filename": filename,
        "sha256": sha,
        "bytes": bytes.len(),
        "image": {
            "format": ocr.image.format,
            "width": ocr.image.width,
            "height": ocr.image.height,
            "bits_per_pixel": ocr.image.bits_per_pixel
        },
        "ocr": {
            "text": ocr.text,
            "bands": bands,
            "confidence": (ocr.confidence * 1000.0).round() / 1000.0
        },
        "card": card,
        "filter": {"bin": bin, "label": label},
        "status": status,
        "duration_ms": duration_ms,
        "workflow": workflow
    }))
}

fn resolve_scan_bytes(path: &str, data_dir: &FsPath) -> Result<(String, Option<String>, Vec<u8>)> {
    if let Some(name) = path.strip_prefix("fixture:") {
        let bytes = lib::embedded_fixture_bytes(name)
            .ok_or_else(|| anyhow!("not_found: embedded fixture {name} does not exist"))?;
        let filename = name.rsplit('/').next().unwrap_or(name).to_string();
        return Ok((format!("fixture:{name}"), Some(filename), bytes.to_vec()));
    }
    let p = FsPath::new(path);
    if p.exists() {
        let bytes = fs::read(p).with_context(|| format!("read {}", p.display()))?;
        let filename = p.file_name().map(|s| s.to_string_lossy().to_string());
        return Ok((format!("path:{path}"), filename, bytes));
    }
    if let Some(bytes) = lib::embedded_fixture_bytes(path) {
        let filename = path.rsplit('/').next().unwrap_or(path).to_string();
        return Ok((format!("fixture:{path}"), Some(filename), bytes.to_vec()));
    }
    let fname = p
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string());
    let local = fixtures_dir(data_dir)?.join(&fname);
    if local.exists() {
        let bytes = fs::read(&local)?;
        return Ok((format!("path:{}", local.display()), Some(fname), bytes));
    }
    bail!("not_found: scan image \"{path}\" does not exist")
}

fn scan_one(
    conn: &Connection,
    data_dir: &FsPath,
    pipeline: &Pipeline,
    source: &str,
    filename: Option<&str>,
    bytes: &[u8],
    batch_id: Option<&str>,
) -> Result<Value> {
    let report = scan_report(conn, data_dir, pipeline, source, filename, bytes, batch_id)?;
    record_provenance(data_dir, source, report["sha256"].as_str().unwrap_or(""), bytes.len())?;
    Ok(report)
}

fn scan_ocr_text(conn: &Connection, pipeline: &Pipeline, text: &str) -> Result<Value> {
    let card = parse_ocr(text, &pipeline.known);
    let rules = load_rules(conn)?;
    let (bin, label) = map_filter(&card, &rules);
    let status = status_for_bin(&bin);
    Ok(json!({
        "schema": "p43-parse-v1",
        "ocr": {"text": text},
        "card": card,
        "filter": {"bin": bin, "label": label},
        "status": status
    }))
}

fn list_bmp_dir(dir: &FsPath) -> Result<Vec<PathBuf>> {
    if !dir.is_dir() {
        bail!("bad_request: \"{}\" is not a directory", dir.display());
    }
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .with_context(|| format!("read dir {}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .map(|e| e.to_string_lossy().eq_ignore_ascii_case("bmp"))
                    .unwrap_or(false)
        })
        .collect();
    files.sort();
    Ok(files)
}

fn run_batch(
    conn: &Connection,
    data_dir: &FsPath,
    pipeline: &Pipeline,
    dir: &FsPath,
    out: Option<&FsPath>,
) -> Result<Value> {
    let files = list_bmp_dir(dir)?;
    let nonce = now_ts();
    let seq: i64 = conn.query_row("SELECT COUNT(*) FROM batches", [], |r| r.get(0))?;
    let batch_id = format!("batch-{nonce}-{seq}-{}", files.len());
    conn.execute(
        "INSERT INTO batches(id, kind, total, processed, ok, unreadable, errors, seconds_per_card)
         VALUES (?1, 'dir', ?2, 0, 0, 0, 0, ?3)",
        params![batch_id, files.len() as i64, lib::NOMINAL_SECONDS_PER_CARD],
    )?;
    for (pos, file) in files.iter().enumerate() {
        conn.execute(
            "INSERT INTO queue(batch_id, position, path, status) VALUES (?1, ?2, ?3, 'pending')",
            params![batch_id, pos as i64, file.display().to_string()],
        )?;
    }
    let mut results = Vec::new();
    let mut cards: Vec<CardData> = Vec::new();
    let mut ok = 0usize;
    let mut unreadable = 0usize;
    let mut errors = 0usize;
    let mut processed = 0usize;
    for file in &files {
        let path_str = file.display().to_string();
        let queue_id: i64 = conn.query_row(
            "SELECT id FROM queue WHERE batch_id = ?1 AND path = ?2",
            params![batch_id, path_str],
            |r| r.get(0),
        )?;
        conn.execute(
            "UPDATE queue SET status = 'processing', processed_at = datetime('now') WHERE id = ?1",
            params![queue_id],
        )?;
        match fs::read(file) {
            Ok(bytes) => {
                let filename = file.file_name().map(|s| s.to_string_lossy().to_string());
                match scan_report(
                    conn,
                    data_dir,
                    pipeline,
                    &format!("path:{path_str}"),
                    filename.as_deref(),
                    &bytes,
                    Some(&batch_id),
                ) {
                    Ok(report) => {
                        processed += 1;
                        let status = report["status"].as_str().unwrap_or("unassigned").to_string();
                        match status.as_str() {
                            "unreadable" => unreadable += 1,
                            "routed" => ok += 1,
                            _ => {}
                        }
                        let card: CardData =
                            serde_json::from_value(report["card"].clone()).unwrap_or_default();
                        cards.push(card);
                        let scan_id =
                            conn.query_row("SELECT MAX(id) FROM scans", [], |r| r.get::<_, i64>(0))?;
                        conn.execute(
                            "UPDATE queue SET status = 'done', scan_id = ?1 WHERE id = ?2",
                            params![scan_id, queue_id],
                        )?;
                        results.push(report);
                    }
                    Err(err) => {
                        processed += 1;
                        errors += 1;
                        conn.execute(
                            "UPDATE queue SET status = 'error', error = ?1 WHERE id = ?2",
                            params![format!("{err:#}"), queue_id],
                        )?;
                    }
                }
            }
            Err(err) => {
                processed += 1;
                errors += 1;
                conn.execute(
                    "UPDATE queue SET status = 'error', error = ?1 WHERE id = ?2",
                    params![format!("{err:#}"), queue_id],
                )?;
            }
        }
    }
    conn.execute(
        "UPDATE batches SET processed = ?1, ok = ?2, unreadable = ?3, errors = ?4, completed_at = datetime('now') WHERE id = ?5",
        params![processed as i64, ok as i64, unreadable as i64, errors as i64, batch_id],
    )?;
    let results_file = if let Some(out) = out {
        write_results_file(out, &cards)?;
        Some(out.display().to_string())
    } else {
        None
    };
    Ok(json!({
        "schema": "p43-batch-v1",
        "batch_id": batch_id,
        "kind": "dir",
        "dir": dir.display().to_string(),
        "total": files.len(),
        "processed": processed,
        "ok": ok,
        "unreadable": unreadable,
        "errors": errors,
        "seconds_per_card": lib::NOMINAL_SECONDS_PER_CARD,
        "estimated_seconds": lib::NOMINAL_SECONDS_PER_CARD * files.len() as f64,
        "workflow": workflow_steps(),
        "results_file": results_file,
        "results_schema": RESULTS_SCHEMA,
        "results": results
    }))
}

fn scan_row_to_value(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    Ok(json!({
        "id": row.get::<_, i64>(0)?,
        "batch_id": row.get::<_, Option<String>>(1)?,
        "source_path": row.get::<_, Option<String>>(2)?,
        "filename": row.get::<_, Option<String>>(3)?,
        "ocr_text": row.get::<_, String>(4)?,
        "number": row.get::<_, String>(5)?,
        "extention": row.get::<_, String>(6)?,
        "lang": row.get::<_, String>(7)?,
        "type": row.get::<_, String>(8)?,
        "filter_bin": row.get::<_, String>(9)?,
        "filter_label": row.get::<_, String>(10)?,
        "status": row.get::<_, String>(11)?,
        "confidence": row.get::<_, f64>(12)?,
        "workflow": serde_json::from_str::<Value>(&row.get::<_, String>(13)?).unwrap_or(json!([])),
        "image_sha256": row.get::<_, Option<String>>(14)?,
        "duration_ms": row.get::<_, i64>(15)?,
        "error": row.get::<_, Option<String>>(16)?,
        "created_at": row.get::<_, String>(17)?
    }))
}

const SCAN_COLS: &str = "id, batch_id, source_path, filename, ocr_text, number, extention, lang, type, filter_bin, filter_label, status, confidence, workflow_json, image_sha256, duration_ms, error, created_at";

fn load_scans(conn: &Connection, limit: usize, batch_id: Option<&str>) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {SCAN_COLS} FROM scans
         WHERE (?1 IS NULL OR batch_id = ?1)
         ORDER BY id DESC LIMIT ?2"
    ))?;
    let rows = stmt.query_map(params![batch_id, limit as i64], scan_row_to_value)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

fn load_batches(conn: &Connection, limit: usize) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare(
        "SELECT id, kind, total, processed, ok, unreadable, errors, seconds_per_card, created_at, completed_at
         FROM batches ORDER BY created_at DESC, id DESC LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![limit as i64], |r| {
        Ok(json!({
            "id": r.get::<_, String>(0)?,
            "kind": r.get::<_, String>(1)?,
            "total": r.get::<_, i64>(2)?,
            "processed": r.get::<_, i64>(3)?,
            "ok": r.get::<_, i64>(4)?,
            "unreadable": r.get::<_, i64>(5)?,
            "errors": r.get::<_, i64>(6)?,
            "seconds_per_card": r.get::<_, f64>(7)?,
            "created_at": r.get::<_, String>(8)?,
            "completed_at": r.get::<_, Option<String>>(9)?
        }))
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

fn export_state(conn: &Connection) -> Result<Value> {
    let angle = current_angle(conn)?;
    let rules = load_rules(conn)?;
    Ok(json!({
        "schema": STATE_SCHEMA,
        "settings": {"angle": angle},
        "filters": lib::filters_to_config(&rules),
        "scans": load_scans(conn, 10_000, None)?,
        "batches": load_batches(conn, 10_000)?,
        "attribution": ATTRIBUTION
    }))
}

fn import_state(conn: &Connection, data_dir: &FsPath, raw: &str) -> Result<Value> {
    let doc: Value = serde_json::from_str(raw)
        .map_err(|e| anyhow!("bad_request: state document is not valid JSON: {e}"))?;
    if doc.get("schema").and_then(Value::as_str) != Some(STATE_SCHEMA) {
        bail!("bad_request: unsupported state schema (expected {STATE_SCHEMA})");
    }
    let known = validate_extension_catalog(conn)?;
    let mut imported_filters = 0usize;
    if let Some(filters) = doc.get("filters") {
        let rules = lib::filters_from_config(filters, &known)?;
        conn.execute("DELETE FROM filters", [])?;
        for (index, rule) in &rules {
            save_rule(conn, *index, rule)?;
            imported_filters += 1;
        }
    }
    if let Some(angle) = doc.pointer("/settings/angle") {
        let angle = validate_angle(angle)?;
        set_setting(conn, "angle", &angle.to_string())?;
    }
    let mut imported_batches = 0usize;
    if let Some(batches) = doc.get("batches").and_then(Value::as_array) {
        for entry in batches {
            let id = entry.get("id").and_then(Value::as_str);
            let Some(id) = id else { continue };
            conn.execute(
                "INSERT OR REPLACE INTO batches(id, kind, total, processed, ok, unreadable, errors, seconds_per_card, created_at, completed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, COALESCE(?9, datetime('now')), ?10)",
                params![
                    id,
                    entry["kind"].as_str().unwrap_or("dir"),
                    entry["total"].as_i64().unwrap_or(0),
                    entry["processed"].as_i64().unwrap_or(0),
                    entry["ok"].as_i64().unwrap_or(0),
                    entry["unreadable"].as_i64().unwrap_or(0),
                    entry["errors"].as_i64().unwrap_or(0),
                    entry["seconds_per_card"].as_f64().unwrap_or(lib::NOMINAL_SECONDS_PER_CARD),
                    entry.get("created_at").and_then(Value::as_str),
                    entry.get("completed_at").and_then(Value::as_str)
                ],
            )?;
            imported_batches += 1;
        }
    }
    let mut imported_scans = 0usize;
    if let Some(scans) = doc.get("scans").and_then(Value::as_array) {
        for entry in scans {
            conn.execute(
                "INSERT INTO scans(batch_id, source_path, filename, ocr_text, number, extention, lang, type, filter_bin, filter_label, status, confidence, workflow_json, image_sha256, duration_ms, error)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
                params![
                    entry.get("batch_id").and_then(Value::as_str),
                    entry.get("source_path").and_then(Value::as_str),
                    entry.get("filename").and_then(Value::as_str),
                    entry["ocr_text"].as_str().unwrap_or(""),
                    entry["number"].as_str().unwrap_or(""),
                    entry["extention"].as_str().unwrap_or(""),
                    entry["lang"].as_str().unwrap_or(""),
                    entry["type"].as_str().unwrap_or(""),
                    entry["filter_bin"].as_str().unwrap_or("2"),
                    entry["filter_label"].as_str().unwrap_or(""),
                    entry["status"].as_str().unwrap_or("unreadable"),
                    entry["confidence"].as_f64().unwrap_or(0.0),
                    entry.get("workflow").map(|w| w.to_string()).unwrap_or_else(|| "[]".into()),
                    entry.get("image_sha256").and_then(Value::as_str),
                    entry["duration_ms"].as_i64().unwrap_or(0),
                    entry.get("error").and_then(Value::as_str)
                ],
            )?;
            imported_scans += 1;
        }
    }
    let sha = sha256_hex(raw.as_bytes());
    record_provenance(data_dir, "state:import", &sha, raw.len())?;
    Ok(json!({
        "imported": true,
        "schema": STATE_SCHEMA,
        "filters": imported_filters,
        "batches": imported_batches,
        "scans": imported_scans,
        "sha256": sha
    }))
}

fn scan_text_table(reports: &[Value]) -> String {
    let mut out = String::from("ID\tFILE\tOCR\tNUMBER\tSET\tLANG\tTYPE\tBIN\tSTATUS\n");
    for r in reports {
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            r["id"],
            r.get("filename").and_then(Value::as_str).unwrap_or(""),
            r["ocr"]["text"].as_str().unwrap_or("").replace('\n', " "),
            r["card"]["number"].as_str().unwrap_or(""),
            r["card"]["extention"].as_str().unwrap_or(""),
            r["card"]["lang"].as_str().unwrap_or(""),
            r["card"]["type"].as_str().unwrap_or(""),
            r["filter"]["bin"].as_str().unwrap_or(""),
            r["status"].as_str().unwrap_or("")
        ));
    }
    out
}

fn require_index(index: u64) -> Result<u8> {
    u8::try_from(index).map_err(|_| anyhow!("bad_request: filter index {index} is out of range"))
}

// ---------------------------------------------------------------------------
// CLI dispatch
// ---------------------------------------------------------------------------

fn run() -> Result<()> {
    let cli = Cli::parse_from(preprocess_args());
    let data_dir = resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let conn = open_db(&data_dir, &[("0001_init", MIGRATION_SQL)])?;
    seed_sets(&conn)?;
    if let Some(import) = &cli.import {
        let raw = fs::read_to_string(import)?;
        print_json(&import_state(&conn, &data_dir, &raw)?);
        return Ok(());
    }
    if let Some(export) = &cli.export {
        let state = export_state(&conn)?;
        fs::write(export, serde_json::to_string_pretty(&state)?)?;
        print_json(&json!({"exported": true, "path": export.display().to_string(), "scans": state["scans"].as_array().map(|a| a.len()).unwrap_or(0)}));
        return Ok(());
    }
    match cli.command.unwrap_or(Command::Serve { addr: DEFAULT_HTTP_ADDR.into() }) {
        Command::Scan { paths, format, out } => {
            let pipeline = Pipeline::load(&conn)?;
            let mut reports = Vec::new();
            for raw_path in &paths {
                let (source, filename, bytes) = resolve_scan_bytes(raw_path, &data_dir)?;
                reports.push(scan_one(
                    &conn,
                    &data_dir,
                    &pipeline,
                    &source,
                    filename.as_deref(),
                    &bytes,
                    None,
                )?);
            }
            if let Some(out_path) = &out {
                let cards: Vec<CardData> = reports
                    .iter()
                    .map(|r| serde_json::from_value(r["card"].clone()).unwrap_or_default())
                    .collect();
                write_results_file(out_path, &cards)?;
            }
            if format == "pretty" || format == "table" {
                print!("{}", scan_text_table(&reports));
            } else if reports.len() == 1 {
                print_json(&reports[0]);
            } else {
                print_json(&json!({"schema": "p43-batch-v1", "kind": "paths", "total": reports.len(), "processed": reports.len(), "results": reports}));
            }
        }
        Command::Parse { text, format } => {
            let pipeline = Pipeline::load(&conn)?;
            let result = scan_ocr_text(&conn, &pipeline, &text)?;
            if format == "text" {
                println!("{}", result["filter"]["bin"].as_str().unwrap_or(""));
            } else {
                print_json(&result);
            }
        }
        Command::Filters { cmd } => match cmd {
            FiltersCmd::List => {
                let rules = load_rules(&conn)?;
                print_json(&json!({
                    "angle": current_angle(&conn)?,
                    "count": rules.len(),
                    "filters": lib::filters_to_config(&rules)
                }));
            }
            FiltersCmd::Set { index, card_type, ext } => {
                let known = validate_extension_catalog(&conn)?;
                let rule = validate_filter_rule(
                    index,
                    &FilterRule { card_type, ext },
                    &known,
                )?;
                save_rule(&conn, index, &rule)?;
                print_json(&json!({"updated": true, "index": index, "rule": rule}));
            }
            FiltersCmd::Clear { index } => {
                let removed = clear_rule(&conn, index)?;
                if !removed {
                    bail!("not_found: filter {index} is not configured");
                }
                print_json(&json!({"cleared": true, "index": index}));
            }
        },
        Command::Config { cmd } => match cmd {
            ConfigCmd::List => {
                print_json(&json!({
                    "angle": {"value": current_angle(&conn)?, "source": if get_setting(&conn, "angle")?.is_some() {"db"} else {"default"}}
                }));
            }
            ConfigCmd::Get { key } => {
                if key != "angle" {
                    bail!("bad_request: unknown config key \"{key}\" (expected angle)");
                }
                println!("{}", current_angle(&conn)?);
            }
            ConfigCmd::Set { key, value } => {
                if key != "angle" {
                    bail!("bad_request: unknown config key \"{key}\" (expected angle)");
                }
                let angle = validate_angle(&json!(value))?;
                set_setting(&conn, "angle", &angle.to_string())?;
                print_json(&json!({"updated": true, "key": "angle", "value": angle}));
            }
        },
        Command::Queue { cmd } => match cmd {
            QueueCmd::Batch { dir, out, format } => {
                let pipeline = Pipeline::load(&conn)?;
                let result = run_batch(&conn, &data_dir, &pipeline, &dir, out.as_deref())?;
                if format == "text" {
                    println!(
                        "batch {}: {}/{} processed, ok={} unreadable={} errors={}",
                        result["batch_id"],
                        result["processed"],
                        result["total"],
                        result["ok"],
                        result["unreadable"],
                        result["errors"]
                    );
                } else {
                    print_json(&result);
                }
            }
            QueueCmd::List => {
                print_json(&json!({"count": load_batches(&conn, 50)?.len(), "batches": load_batches(&conn, 50)?}));
            }
        },
        Command::Batch { dir, out, format } => {
            let pipeline = Pipeline::load(&conn)?;
            let result = run_batch(&conn, &data_dir, &pipeline, &dir, out.as_deref())?;
            if format == "text" {
                println!(
                    "batch {}: {}/{} processed, ok={} unreadable={} errors={}",
                    result["batch_id"],
                    result["processed"],
                    result["total"],
                    result["ok"],
                    result["unreadable"],
                    result["errors"]
                );
            } else {
                print_json(&result);
            }
        }
        Command::Scans { cmd } => match cmd {
            ScansCmd::List { limit } => {
                let scans = load_scans(&conn, limit, None)?;
                print_json(&json!({"count": scans.len(), "scans": scans}));
            }
            ScansCmd::Get { id } => {
                let scan: Option<Value> = conn
                    .query_row(
                        &format!("SELECT {SCAN_COLS} FROM scans WHERE id = ?1"),
                        params![id],
                        scan_row_to_value,
                    )
                    .optional()?;
                match scan {
                    Some(v) => print_json(&v),
                    None => bail!("not_found: scan {id} does not exist"),
                }
            }
        },
        Command::Sets { query } => {
            let q = query.unwrap_or_default().to_ascii_lowercase();
            let sets = embedded_sets()?;
            let matched: Vec<Value> = sets
                .into_iter()
                .filter(|s| {
                    q.is_empty()
                        || s.code.to_ascii_lowercase().contains(&q)
                        || s.name.to_ascii_lowercase().contains(&q)
                })
                .map(|s| json!(s))
                .collect();
            print_json(&json!({"count": matched.len(), "sets": matched}));
        }
        Command::Workflow => {
            print_json(&json!({
                "workflow": lib::workflow_plan(),
                "steps": workflow_steps(),
                "states": WORKFLOW_STATES
            }));
        }
        Command::Regression { format } => {
            let pipeline = Pipeline::load(&conn)?;
            let rules = load_rules(&conn)?;
            let report = run_regression(&pipeline.font, &pipeline.known, &rules, 150)?;
            if format == "text" {
                println!(
                    "Regression: {}/{} passed",
                    report["passed"], report["total"]
                );
            } else {
                print_json(&report);
            }
        }
        Command::Provenance => {
            let path = data_dir.join("provenance.jsonl");
            let mut entries = Vec::new();
            if path.exists() {
                for line in fs::read_to_string(&path)?.lines() {
                    if let Ok(v) = serde_json::from_str::<Value>(line) {
                        entries.push(v);
                    }
                }
            }
            print_json(&json!({
                "count": entries.len(),
                "entries": entries,
                "attribution": ATTRIBUTION,
                "fixture_hashes": fixture_hashes().iter().map(|(n, s, b)| json!({"name": n, "sha256": s, "bytes": b})).collect::<Vec<_>>()
            }));
        }
        Command::Export { file } => {
            let state = export_state(&conn)?;
            fs::write(&file, serde_json::to_string_pretty(&state)?)?;
            print_json(&json!({"exported": true, "path": file.display().to_string()}));
        }
        Command::Import { file } => {
            let raw = fs::read_to_string(&file)?;
            print_json(&import_state(&conn, &data_dir, &raw)?);
        }
        Command::Serve { addr } => {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()?;
            rt.block_on(serve(addr, conn, data_dir))?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// HTTP
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct AppState {
    db: Arc<Mutex<Connection>>,
    data_dir: Arc<PathBuf>,
}

fn error_json(code: u16, error: &str, detail: &str) -> Value {
    json!({"error": error, "code": code, "detail": detail})
}

fn json_status(status: StatusCode, body: Value) -> Response {
    (status, Json(body)).into_response()
}

fn error_response(err: anyhow::Error) -> Response {
    let msg = format!("{err:#}");
    let trimmed = msg.trim();
    let (code, status) = if trimmed.starts_with("not_found") || trimmed.contains("does not exist") {
        let code = trimmed.split(':').next().unwrap_or("not_found").trim();
        let code = if code.is_empty() || code.contains(' ') { "not_found" } else { code };
        (code.to_string(), StatusCode::NOT_FOUND)
    } else if trimmed.starts_with("bad_")
        || trimmed.contains("is invalid")
        || trimmed.contains("invalid")
        || trimmed.contains("needs at least one")
        || trimmed.contains("must be")
        || trimmed.contains("is not a directory")
    {
        let prefix = trimmed.split(':').next().unwrap_or("").trim();
        let code = if prefix.starts_with("bad_") && !prefix.contains(' ') {
            prefix.to_string()
        } else {
            "bad_request".to_string()
        };
        (code, StatusCode::BAD_REQUEST)
    } else {
        ("error".to_string(), StatusCode::INTERNAL_SERVER_ERROR)
    };
    json_status(status, error_json(status.as_u16(), &code, &msg))
}

fn api_response(result: Result<Value>) -> Response {
    match result {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err(e) => error_response(e),
    }
}

fn mime_for(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "application/javascript; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn body_text(status: StatusCode, content_type: &str, body: String) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, content_type.to_string())],
        body,
    )
        .into_response()
}

fn count_table(conn: &Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap_or(0)
}

async fn http_healthz(State(state): State<AppState>) -> Json<Value> {
    let guard = state.db.lock().ok();
    let (scans, batches, filters, sets) = match guard {
        Some(conn) => (
            count_table(&conn, "scans"),
            count_table(&conn, "batches"),
            count_table(&conn, "filters"),
            count_table(&conn, "sets"),
        ),
        None => (0, 0, 0, 0),
    };
    Json(health_payload(
        PORT_ID,
        json!({
            "scans": scans,
            "batches": batches,
            "filters": filters,
            "sets": sets,
            "workflow": lib::workflow_plan(),
            "routes": ROUTE_COUNT,
            "ui_assets": OwnAssets::iter().count(),
            "shared_ui_assets": port_ui::asset_count(),
            "fixture_count": fixture_hashes().len(),
            "fixture_hashes": fixture_hashes().iter().map(|(n, s, b)| json!({"name": n, "sha256": s, "bytes": b})).collect::<Vec<_>>()
        }),
    ))
}

async fn http_ui_root() -> Response {
    match OwnAssets::get("index.html") {
        Some(asset) => body_text(
            StatusCode::OK,
            "text/html; charset=utf-8",
            String::from_utf8_lossy(&asset.data).to_string(),
        ),
        None => body_text(StatusCode::NOT_FOUND, "text/plain", "UI not embedded".into()),
    }
}

fn own_asset_response(path: &str) -> Response {
    match OwnAssets::get(path) {
        Some(asset) => body_text(
            StatusCode::OK,
            mime_for(path),
            String::from_utf8_lossy(&asset.data).to_string(),
        ),
        None => error_response(anyhow!("not_found: asset {path}")),
    }
}

async fn http_app_js() -> Response {
    own_asset_response("app.js")
}

async fn http_style_css() -> Response {
    own_asset_response("style.css")
}

async fn http_own_asset(AxPath(path): AxPath<String>) -> Response {
    let clean = path.trim_start_matches('/');
    if OwnAssets::get(clean).is_some() {
        own_asset_response(clean)
    } else if let Some((mime, bytes)) = port_ui::get(clean) {
        body_text(
            StatusCode::OK,
            &mime,
            String::from_utf8_lossy(&bytes).to_string(),
        )
    } else {
        error_response(anyhow!("not_found: asset {clean}"))
    }
}

async fn http_status(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let rules = load_rules(&conn)?;
        Ok(json!({
            "port": PORT_ID,
            "version": lib::APP_VERSION,
            "runtime": "rust-single-binary",
            "counts": {
                "scans": count_table(&conn, "scans"),
                "batches": count_table(&conn, "batches"),
                "filters": rule_count(&conn),
                "sets": count_table(&conn, "sets")
            },
            "angle": current_angle(&conn)?,
            "filters": lib::filters_to_config(&rules),
            "fixture_count": fixture_hashes().len(),
            "attribution": ATTRIBUTION
        }))
    })())
}

fn rule_count(conn: &Connection) -> i64 {
    count_table(conn, "filters")
}

async fn http_filters(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let rules = load_rules(&conn)?;
        Ok(json!({
            "angle": current_angle(&conn)?,
            "count": rules.len(),
            "filters": lib::filters_to_config(&rules)
        }))
    })())
}

async fn http_filters_set(State(state): State<AppState>, body: String) -> Response {
    api_response((|| {
        let doc: Value = serde_json::from_str(&body)
            .map_err(|e| anyhow!("bad_request: invalid JSON body: {e}"))?;
        let index = require_index(
            doc.get("index")
                .and_then(Value::as_u64)
                .ok_or_else(|| anyhow!("bad_request: requires index and type or ext"))?,
        )?;
        let card_type = doc
            .get("type")
            .and_then(Value::as_str)
            .map(str::to_string);
        let ext = doc.get("ext").and_then(Value::as_str).map(str::to_string);
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let known = validate_extension_catalog(&conn)?;
        let rule = validate_filter_rule(index, &FilterRule { card_type, ext }, &known)?;
        save_rule(&conn, index, &rule)?;
        Ok(json!({"updated": true, "index": index, "rule": rule}))
    })())
}

async fn http_filters_clear(State(state): State<AppState>, body: String) -> Response {
    api_response((|| {
        let doc: Value = serde_json::from_str(&body)
            .map_err(|e| anyhow!("bad_request: invalid JSON body: {e}"))?;
        let index = require_index(
            doc.get("index")
                .and_then(Value::as_u64)
                .ok_or_else(|| anyhow!("bad_request: requires index"))?,
        )?;
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        if !clear_rule(&conn, index)? {
            bail!("not_found: filter {index} is not configured");
        }
        Ok(json!({"cleared": true, "index": index}))
    })())
}

async fn http_parse(State(state): State<AppState>, body: String) -> Response {
    api_response((|| {
        let doc: Value = serde_json::from_str(&body)
            .map_err(|e| anyhow!("bad_request: invalid JSON body: {e}"))?;
        let text = doc
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("bad_request: parse requires \"text\""))?;
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let pipeline = Pipeline::load(&conn)?;
        scan_ocr_text(&conn, &pipeline, text)
    })())
}

async fn http_scan(State(state): State<AppState>, body: String) -> Response {
    api_response((|| {
        let doc: Value = serde_json::from_str(&body)
            .map_err(|e| anyhow!("bad_request: invalid JSON body: {e}"))?;
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let pipeline = Pipeline::load(&conn)?;
        if let Some(text) = doc.get("ocr_text").and_then(Value::as_str) {
            return scan_ocr_text(&conn, &pipeline, text);
        }
        if let Some(b64) = doc.get("image_base64").and_then(Value::as_str) {
            let filename = doc
                .get("filename")
                .and_then(Value::as_str)
                .unwrap_or("upload.bmp");
            let bytes = lib::decode_base64(b64)?;
            return scan_one(
                &conn,
                &state.data_dir,
                &pipeline,
                &format!("upload:{filename}"),
                Some(filename),
                &bytes,
                None,
            );
        }
        if let Some(path) = doc.get("path").and_then(Value::as_str) {
            let (source, filename, bytes) = resolve_scan_bytes(path, &state.data_dir)?;
            return scan_one(
                &conn,
                &state.data_dir,
                &pipeline,
                &source,
                filename.as_deref(),
                &bytes,
                None,
            );
        }
        bail!("bad_request: scan requires \"path\", \"image_base64\" or \"ocr_text\"")
    })())
}

async fn http_scans(State(state): State<AppState>, Query(query): Query<HashMap<String, String>>) -> Response {
    api_response((|| {
        let limit: usize = query
            .get("limit")
            .and_then(|v| v.parse().ok())
            .unwrap_or(50);
        let batch_id = query.get("batch_id").map(|s| s.as_str());
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let scans = load_scans(&conn, limit, batch_id)?;
        Ok(json!({"count": scans.len(), "scans": scans}))
    })())
}

async fn http_batch(State(state): State<AppState>, body: String) -> Response {
    api_response((|| {
        let doc: Value = serde_json::from_str(&body)
            .map_err(|e| anyhow!("bad_request: invalid JSON body: {e}"))?;
        let dir = doc
            .get("dir")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("bad_request: batch requires \"dir\""))?;
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let pipeline = Pipeline::load(&conn)?;
        run_batch(&conn, &state.data_dir, &pipeline, FsPath::new(dir), None)
    })())
}

async fn http_batches(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let batches = load_batches(&conn, 50)?;
        Ok(json!({"count": batches.len(), "batches": batches}))
    })())
}

async fn http_workflow() -> Json<Value> {
    Json(json!({"workflow": lib::workflow_plan(), "steps": workflow_steps()}))
}

async fn http_sets(Query(query): Query<HashMap<String, String>>) -> Response {
    api_response((|| {
        let q = query.get("q").map(|s| s.to_ascii_lowercase()).unwrap_or_default();
        let sets: Vec<Value> = embedded_sets()?
            .into_iter()
            .filter(|s| {
                q.is_empty()
                    || s.code.to_ascii_lowercase().contains(&q)
                    || s.name.to_ascii_lowercase().contains(&q)
            })
            .map(|s| json!(s))
            .collect();
        Ok(json!({"count": sets.len(), "sets": sets}))
    })())
}

async fn http_regression(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let pipeline = Pipeline::load(&conn)?;
        let rules = load_rules(&conn)?;
        run_regression(&pipeline.font, &pipeline.known, &rules, 150)
    })())
}

async fn http_provenance(State(state): State<AppState>) -> Response {
    api_response((|| {
        let path = state.data_dir.join("provenance.jsonl");
        let mut entries = Vec::new();
        if path.exists() {
            for line in fs::read_to_string(&path)?.lines() {
                if let Ok(v) = serde_json::from_str::<Value>(line) {
                    entries.push(v);
                }
            }
        }
        Ok(json!({
            "count": entries.len(),
            "entries": entries,
            "attribution": ATTRIBUTION,
            "manifest": embedded_manifest()?.len(),
            "fixture_hashes": fixture_hashes().iter().map(|(n, s, b)| json!({"name": n, "sha256": s, "bytes": b})).collect::<Vec<_>>()
        }))
    })())
}

async fn http_export(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        export_state(&conn)
    })())
}

async fn http_import(State(state): State<AppState>, body: String) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        import_state(&conn, &state.data_dir, &body)
    })())
}

async fn http_config(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let source = if get_setting(&conn, "angle")?.is_some() { "db" } else { "default" };
        Ok(json!({"config": {"angle": {"value": current_angle(&conn)?, "source": source}}}))
    })())
}

async fn http_config_set(State(state): State<AppState>, body: String) -> Response {
    api_response((|| {
        let doc: Value = serde_json::from_str(&body)
            .map_err(|e| anyhow!("bad_request: invalid JSON body: {e}"))?;
        let key = doc
            .get("key")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("bad_request: requires key and value"))?;
        if key != "angle" {
            bail!("bad_request: unknown config key \"{key}\" (expected angle)");
        }
        let raw = doc
            .get("value")
            .ok_or_else(|| anyhow!("bad_request: requires key and value"))?;
        let angle = validate_angle(raw)?;
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        set_setting(&conn, "angle", &angle.to_string())?;
        Ok(json!({"updated": true, "key": "angle", "value": angle}))
    })())
}

async fn http_fallback() -> Response {
    error_response(anyhow!("not_found: route not found"))
}

fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(http_healthz))
        .route("/", get(http_ui_root))
        .route("/app.js", get(http_app_js))
        .route("/style.css", get(http_style_css))
        .route("/assets/{*path}", get(http_own_asset))
        .route("/api/status", get(http_status))
        .route("/api/filters", get(http_filters))
        .route("/api/filters/set", post(http_filters_set))
        .route("/api/filters/clear", post(http_filters_clear))
        .route("/api/parse", post(http_parse))
        .route("/api/scan", post(http_scan))
        .route("/api/scans", get(http_scans))
        .route("/api/queue/batch", post(http_batch))
        .route("/api/batches", get(http_batches))
        .route("/api/workflow", get(http_workflow))
        .route("/api/sets", get(http_sets))
        .route("/api/regression", get(http_regression))
        .route("/api/provenance", get(http_provenance))
        .route("/api/export", get(http_export))
        .route("/api/import", post(http_import))
        .route("/api/config", get(http_config))
        .route("/api/config/set", post(http_config_set))
        .fallback(http_fallback)
        .with_state(state)
}

async fn serve(addr: String, conn: Connection, data_dir: PathBuf) -> Result<()> {
    let state = AppState {
        db: Arc::new(Mutex::new(conn)),
        data_dir: Arc::new(data_dir),
    };
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .with_context(|| format!("bind {addr}"))?;
    eprintln!("{PORT_ID} listening on http://{addr}");
    axum::serve(listener, build_router(state)).await?;
    Ok(())
}
