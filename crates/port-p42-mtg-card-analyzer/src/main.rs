//! P42 — `port-p42-mtg-card-analyzer` CLI, HTTP API and embedded UI.

use anyhow::{anyhow, bail, Context, Result};
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use port_core::{health_payload, open_db, record_provenance, resolve_data_dir, sha256_hex};
use port_p42_mtg_card_analyzer::{
    analyze_card, batch_summary, config_key_value, config_list_value, decode_base64, fixture_hashes,
    format_pretty_scan, normalize_for_match, parse_catalog, resolve_config, run_pipeline,
    scan_report, validate_config_layer, write_config_value, CardRecord, Config, MIGRATION_SQL,
    PORT_ID, ATTRIBUTION, REPORT_SCHEMA,
};
use rusqlite::{params, Connection, OptionalExtension};
use rust_embed::RustEmbed;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path as FsPath, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

const ROUTE_COUNT: usize = 25;
const DEFAULT_HTTP_ADDR: &str = "127.0.0.1:18142";

#[derive(RustEmbed)]
#[folder = "assets/"]
struct OwnAssets;

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

#[derive(ClapParser)]
#[command(
    name = "port-p42-mtg-card-analyzer",
    version,
    about = "Clean-room local-first MTG card analyzer (scan, analyze, batch, serve)"
)]
struct Cli {
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    #[arg(long, global = true)]
    headless: bool,
    #[arg(long, global = true)]
    import: Option<PathBuf>,
    #[arg(long, global = true)]
    export: Option<PathBuf>,
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    Scan {
        #[arg(required = true)]
        paths: Vec<PathBuf>,
        #[arg(short = 'q', long)]
        query: bool,
        #[arg(long)]
        no_query: bool,
        #[arg(long)]
        enable_collection: bool,
        #[arg(short = 'p', long)]
        pretty: bool,
        #[arg(long)]
        no_pretty: bool,
        #[arg(long)]
        storage_adapter: Option<String>,
        #[arg(long)]
        card_names_db: Option<PathBuf>,
        #[arg(long)]
        card_hash_db: Option<PathBuf>,
        #[arg(long)]
        no_local_cache: bool,
        #[arg(long)]
        debug: bool,
        #[arg(long, default_value = "pretty")]
        format: String,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    Names {
        #[command(subcommand)]
        cmd: NamesCmd,
    },
    Log {
        #[command(subcommand)]
        cmd: LogCmd,
    },
    Collection {
        #[command(subcommand)]
        cmd: CollectionCmd,
    },
    Batch {
        dir: PathBuf,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long, default_value = "json")]
        format: String,
    },
    Analyze {
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        image: Option<PathBuf>,
        #[arg(long, default_value = "json")]
        format: String,
    },
    Report {
        image: PathBuf,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long, default_value = "json")]
        format: String,
    },
    Serve {
        #[arg(long, default_value = DEFAULT_HTTP_ADDR)]
        addr: String,
    },
    Regression {
        #[arg(long)]
        manifest: Option<PathBuf>,
        #[arg(long, default_value = "json")]
        format: String,
    },
    Migrate {
        #[arg(long)]
        to: String,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        force: bool,
        #[arg(long)]
        card_names_db: Option<PathBuf>,
    },
    Diagnostics {
        #[arg(long, default_value_t = 20)]
        limit: usize,
        #[arg(long)]
        with_mysql: bool,
    },
    Config {
        #[command(subcommand)]
        cmd: ConfigCmd,
    },
    Provenance,
    Export {
        file: PathBuf,
    },
    Import {
        file: PathBuf,
    },
}

#[derive(Subcommand)]
enum NamesCmd {
    Seed {
        #[arg(long)]
        file: Option<PathBuf>,
    },
    List,
    Stats,
}

#[derive(Subcommand)]
enum LogCmd {
    Dump {
        #[arg(long, default_value_t = 50)]
        limit: usize,
        #[arg(long)]
        since: Option<String>,
        #[arg(long, default_value = "table")]
        format: String,
    },
    Stats,
}

#[derive(Subcommand)]
enum CollectionCmd {
    List,
    Update {
        card_name: String,
        card_set: String,
        #[arg(long)]
        quantity: i64,
        #[arg(long)]
        storage_adapter: Option<String>,
    },
    Remove {
        card_name: String,
        card_set: String,
        #[arg(long)]
        storage_adapter: Option<String>,
    },
}

#[derive(Subcommand)]
enum ConfigCmd {
    List,
    Get { key: String },
    Set { key: String, value: String },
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
        "scan",
        "names",
        "log",
        "collection",
        "batch",
        "analyze",
        "report",
        "serve",
        "regression",
        "migrate",
        "diagnostics",
        "config",
        "provenance",
        "export",
        "import",
        "help",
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
        // First non-option token: a path (or anything unknown) implies `scan`.
        if !known.contains(&s.as_str()) {
            args.insert(i, "scan".into());
        }
        break;
    }
    args
}

fn read_text(path: &FsPath) -> Result<String> {
    if path.as_os_str() == "-" {
        use std::io::Read;
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s)?;
        Ok(s)
    } else {
        fs::read_to_string(path).with_context(|| format!("read {}", path.display()))
    }
}

fn write_text(path: &FsPath, text: &str) -> Result<()> {
    if path.as_os_str() == "-" {
        print!("{text}");
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(path, text).with_context(|| format!("write {}", path.display()))
}

// ---------------------------------------------------------------------------
// Database helpers
// ---------------------------------------------------------------------------

fn json_strings(raw: &str) -> Vec<String> {
    serde_json::from_str(raw).unwrap_or_default()
}

fn load_names(conn: &Connection) -> Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT name FROM names ORDER BY name")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

fn row_to_card(row: &rusqlite::Row<'_>) -> rusqlite::Result<CardRecord> {
    let colors: String = row.get(7)?;
    let identity: String = row.get(8)?;
    let keywords: String = row.get(11)?;
    Ok(CardRecord {
        name: row.get(0)?,
        set_code: row.get(1)?,
        set_name: row.get(2)?,
        collector_number: row.get(3)?,
        rarity: row.get(4)?,
        mana_cost: row.get(5)?,
        mana_value: row.get(6)?,
        colors: json_strings(&colors),
        color_identity: json_strings(&identity),
        type_line: row.get(9)?,
        oracle_text: row.get(10)?,
        keywords: json_strings(&keywords),
        price_usd: row.get(12)?,
    })
}

const PRINTING_COLS: &str = "name, set_code, set_name, collector_number, rarity, mana_cost, mana_value, colors_json, color_identity_json, type_line, oracle_text, keywords_json, price_usd";

fn load_printings(conn: &Connection) -> Result<Vec<CardRecord>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {PRINTING_COLS} FROM printings ORDER BY name, set_code, collector_number"
    ))?;
    let rows = stmt.query_map([], row_to_card)?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

fn upsert_printing(conn: &Connection, card: &CardRecord, source: &str) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO printings
         (name, normalized, set_code, set_name, collector_number, rarity, mana_cost, mana_value,
          colors_json, color_identity_json, type_line, oracle_text, keywords_json, price_usd, source)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            card.name,
            normalize_for_match(&card.name),
            card.set_code.to_ascii_uppercase(),
            card.set_name,
            card.collector_number,
            card.rarity,
            card.mana_cost,
            card.mana_value,
            serde_json::to_string(&card.colors)?,
            serde_json::to_string(&card.color_identity)?,
            card.type_line,
            card.oracle_text,
            serde_json::to_string(&card.keywords)?,
            card.price_usd,
            source
        ],
    )?;
    Ok(())
}

fn seed_catalog(conn: &Connection, data_dir: &FsPath, raw: &str, source: &str) -> Result<Value> {
    let cards = parse_catalog(raw)?;
    let sha = sha256_hex(raw.as_bytes());
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM names", [])?;
    tx.execute("DELETE FROM printings", [])?;
    let mut unique: BTreeMap<String, String> = BTreeMap::new();
    let mut names = Vec::new();
    let mut seen_norm: BTreeMap<String, usize> = BTreeMap::new();
    let mut invalid_rows = 0usize;
    for card in &cards {
        let norm = normalize_for_match(&card.name);
        if norm.is_empty() {
            invalid_rows += 1;
            continue;
        }
        *seen_norm.entry(norm.clone()).or_insert(0) += 1;
        if unique.insert(norm.clone(), card.name.clone()).is_none() {
            names.push(card.name.clone());
        }
        upsert_printing(&tx, card, source)?;
    }
    for (norm, name) in &unique {
        tx.execute(
            "INSERT OR REPLACE INTO names (name, normalized, source, sha256) VALUES (?1, ?2, ?3, ?4)",
            params![name, norm, source, sha],
        )?;
    }
    tx.commit()?;
    let duplicate_rows: usize = seen_norm.values().map(|c| c.saturating_sub(1)).sum();
    record_provenance(data_dir, source, &sha, raw.len())?;
    Ok(json!({
        "ok": true,
        "seeded": true,
        "source": source,
        "sha256": sha,
        "totalRows": cards.len(),
        "validRows": cards.len() - invalid_rows,
        "uniqueNames": unique.len(),
        "invalidRows": invalid_rows,
        "duplicateRows": duplicate_rows,
        "printings": cards.len()
    }))
}

fn seed_if_empty(conn: &Connection, data_dir: &FsPath) -> Result<()> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM names", [], |r| r.get(0))?;
    if count == 0 {
        seed_catalog(
            conn,
            data_dir,
            port_p42_mtg_card_analyzer::FIXTURE_CARDS,
            "embedded:fixtures/cards.json",
        )?;
    }
    Ok(())
}

fn name_stats(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare("SELECT normalized FROM names")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    let mut total = 0usize;
    let mut invalid = 0usize;
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for r in rows {
        let norm = r?;
        total += 1;
        if norm.trim().is_empty() {
            invalid += 1;
        } else {
            *seen.entry(norm).or_insert(0) += 1;
        }
    }
    let duplicates: usize = seen.values().map(|c| c.saturating_sub(1)).sum();
    Ok(json!({
        "totalRows": total,
        "validRows": total - invalid,
        "uniqueNames": seen.len(),
        "invalidRows": invalid,
        "duplicateRows": duplicates
    }))
}

// ---------------------------------------------------------------------------
// Scan + log + persistence
// ---------------------------------------------------------------------------

struct ScanOutcome {
    report: Value,
    card: Option<CardRecord>,
}

fn log_scan_record(
    conn: &Connection,
    file_path: &str,
    sha: Option<&str>,
    info: Option<&port_p42_mtg_card_analyzer::ImageInfo>,
    extracted: Option<&port_p42_mtg_card_analyzer::ExtractedCard>,
    matched_name: Option<&str>,
    percentage: Option<f64>,
    verified: bool,
    decision: &str,
    error: Option<&str>,
    duration_ms: u128,
    debug_json: Option<&str>,
) -> Result<()> {
    let seq: i64 = conn.query_row("SELECT COALESCE(MAX(seq), 0) + 1 FROM scans", [], |r| r.get(0))?;
    conn.execute(
        "INSERT INTO scans
         (seq, file_path, file_sha256, format, width, height, extracted_title, extracted_type_line,
          set_code, collector_number, rarity, matched_name, percentage, verified_printing, decision,
          error, duration_ms, debug_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
        params![
            seq,
            file_path,
            sha,
            info.map(|i| i.format.as_str()),
            info.map(|i| i.width as i64),
            info.map(|i| i.height as i64),
            extracted.map(|e| e.title_text.as_str()),
            extracted.map(|e| e.type_line.as_str()),
            extracted.map(|e| e.set_code.as_str()),
            extracted.map(|e| e.collector_number.as_str()),
            extracted.map(|e| e.rarity.as_str()),
            matched_name,
            percentage,
            if verified { 1 } else { 0 },
            decision,
            error,
            duration_ms as i64,
            debug_json
        ],
    )?;
    Ok(())
}

fn upsert_collection_for_card(
    conn: &Connection,
    card: &CardRecord,
    quantity_delta: i64,
) -> Result<Value> {
    let existing: Option<(i64, i64, f64)> = conn
        .query_row(
            "SELECT id, quantity, unit_value FROM collection WHERE card_name = ?1 AND card_set = ?2",
            params![card.name, card.set_code],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let unit = card.price_usd;
    let (qty, _unit_value) = match existing {
        Some((_, q, u)) => (q + quantity_delta, u),
        None => (quantity_delta.max(0), unit),
    };
    let estimated = ((qty as f64) * unit * 100.0).round() / 100.0;
    conn.execute(
        "INSERT INTO collection (card_name, card_set, quantity, unit_value, estimated_value, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, datetime('now'))
         ON CONFLICT(card_name, card_set) DO UPDATE SET
           quantity = excluded.quantity,
           estimated_value = excluded.estimated_value,
           updated_at = datetime('now')",
        params![card.name, card.set_code, qty, unit, estimated],
    )?;
    Ok(json!({
        "card_name": card.name,
        "card_set": card.set_code,
        "quantity": qty,
        "unit_value": unit,
        "estimated_value": estimated
    }))
}

fn insert_needs_attention(
    conn: &Connection,
    file_path: &str,
    sha: &str,
    matched_name: Option<&str>,
    set_code: &str,
    collector_number: &str,
    reason: &str,
) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO needs_attention
         (file_path, image_sha256, matched_name, set_code, collector_number, reason)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![file_path, sha, matched_name, set_code, collector_number, reason],
    )?;
    Ok(())
}

fn scan_bytes(
    conn: &Connection,
    data_dir: &FsPath,
    config: &Config,
    font: &port_p42_mtg_card_analyzer::Font,
    file_path: &str,
    bytes: &[u8],
    query_allowed: bool,
    enable_collection: bool,
    debug: bool,
    log_enabled: bool,
) -> Result<ScanOutcome> {
    let started = Instant::now();
    let sha = sha256_hex(bytes);
    let names = load_names(conn)?;
    let printings = load_printings(conn)?;
    let result = match run_pipeline(bytes, &names, &printings, font) {
        Ok(r) => r,
        Err(err) => {
            if log_enabled {
                let duration = started.elapsed().as_millis();
                let _ = log_scan_record(
                    conn,
                    file_path,
                    Some(&sha),
                    None,
                    None,
                    None,
                    None,
                    false,
                    "error",
                    Some(&format!("{err:#}")),
                    duration,
                    None,
                );
            }
            return Err(err);
        }
    };
    let duration = started.elapsed().as_millis();
    let mut report = scan_report(file_path, &sha, &result, duration, debug);
    let mut persisted = json!({
        "local_cache_enabled": log_enabled,
        "collection_requested": query_allowed && enable_collection,
        "collection_written": false,
        "needs_attention_written": false
    });
    if log_enabled {
        let debug_json = if debug {
            Some(
                serde_json::to_string(&json!({
                    "matches": result.matches,
                    "bands": result.extracted.bands
                }))
                .unwrap_or_default(),
            )
        } else {
            None
        };
        log_scan_record(
            conn,
            file_path,
            Some(&sha),
            Some(&result.info),
            Some(&result.extracted),
            result.matched_name.as_deref(),
            result.matches.first().map(|m| m.percentage),
            result.verified_printing,
            &result.decision,
            None,
            duration,
            debug_json.as_deref(),
        )?;
        conn.execute(
            "INSERT OR REPLACE INTO image_hashes (image_sha256, algorithm, hash_value, file_path)
             VALUES (?1, ?2, ?3, ?4)",
            params![sha, "p42-dhash-8x8-v1", result.fingerprint, file_path],
        )?;
    }
    if query_allowed && enable_collection {
        if result.decision == "matched" && result.verified_printing {
            if let Some(card) = &result.card {
                let entry = upsert_collection_for_card(conn, card, 1)?;
                persisted["collection_written"] = json!(true);
                persisted["collection_entry"] = entry;
            }
        } else {
            insert_needs_attention(
                conn,
                file_path,
                &sha,
                result.matched_name.as_deref(),
                &result.extracted.set_code,
                &result.extracted.collector_number,
                &result.decision,
            )?;
            persisted["needs_attention_written"] = json!(true);
        }
    }
    report["persistence"] = persisted;
    report["storage"] = json!({
        "data_dir": data_dir.display().to_string(),
        "backend": "sqlite",
        "storage_adapter": config.storage_adapter
    });
    Ok(ScanOutcome {
        report,
        card: result.card,
    })
}

fn scan_path(
    conn: &Connection,
    data_dir: &FsPath,
    config: &Config,
    font: &port_p42_mtg_card_analyzer::Font,
    path: &FsPath,
    query_allowed: bool,
    enable_collection: bool,
    debug: bool,
) -> Result<ScanOutcome> {
    scan_path_with_cache(
        conn,
        data_dir,
        config,
        font,
        path,
        query_allowed,
        enable_collection,
        debug,
        config.local_cache_enabled,
    )
}

#[allow(clippy::too_many_arguments)]
fn scan_path_with_cache(
    conn: &Connection,
    data_dir: &FsPath,
    config: &Config,
    font: &port_p42_mtg_card_analyzer::Font,
    path: &FsPath,
    query_allowed: bool,
    enable_collection: bool,
    debug: bool,
    log_enabled: bool,
) -> Result<ScanOutcome> {
    let bytes = fs::read(path).with_context(|| format!("read {}", path.display()))?;
    scan_bytes(
        conn,
        data_dir,
        config,
        font,
        &path.display().to_string(),
        &bytes,
        query_allowed,
        enable_collection,
        debug,
        log_enabled,
    )
}

fn list_images_in_dir(dir: &FsPath) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).with_context(|| format!("read dir {}", dir.display()))? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if matches!(ext.as_str(), "bmp" | "png" | "jpg" | "jpeg" | "gif") {
            out.push(path);
        }
    }
    out.sort();
    Ok(out)
}

fn batch_document(
    conn: &Connection,
    data_dir: &FsPath,
    config: &Config,
    font: &port_p42_mtg_card_analyzer::Font,
    dir: &FsPath,
    query_allowed: bool,
    enable_collection: bool,
    debug: bool,
) -> Result<Value> {
    let files = list_images_in_dir(dir)?;
    let mut reports = Vec::new();
    let mut cards: Vec<CardRecord> = Vec::new();
    let mut matched = 0usize;
    for path in &files {
        let bytes = fs::read(path)?;
        match scan_bytes(
            conn,
            data_dir,
            config,
            font,
            &path.display().to_string(),
            &bytes,
            query_allowed,
            enable_collection,
            debug,
            config.local_cache_enabled,
        ) {
            Ok(outcome) => {
                if outcome.report.get("decision").and_then(|v| v.as_str()) == Some("matched") {
                    matched += 1;
                }
                if let Some(card) = outcome.card.clone() {
                    if !cards
                        .iter()
                        .any(|c| c.name == card.name && c.set_code == card.set_code && c.collector_number == card.collector_number)
                    {
                        cards.push(card);
                    }
                }
                reports.push(outcome.report);
            }
            Err(err) => {
                reports.push(json!({
                    "schema": REPORT_SCHEMA,
                    "file": path.display().to_string(),
                    "decision": "error",
                    "error": format!("{err:#}")
                }));
            }
        }
    }
    Ok(json!({
        "schema": "p42-batch-report-v1",
        "directory": dir.display().to_string(),
        "count": reports.len(),
        "matched": matched,
        "errors": reports.iter().filter(|r| r.get("decision").and_then(|v| v.as_str()) == Some("error")).count(),
        "reports": reports,
        "summary": batch_summary(&cards),
        "attribution": ATTRIBUTION
    }))
}

// ---------------------------------------------------------------------------
// CLI dispatch
// ---------------------------------------------------------------------------

fn config_for(
    explicit: Option<&FsPath>,
    overrides: BTreeMap<String, Value>,
) -> Result<(Config, BTreeMap<String, String>)> {
    resolve_config(explicit, &overrides)
}

fn scan_config_overrides(
    query: bool,
    no_query: bool,
    enable_collection: bool,
    pretty: bool,
    no_pretty: bool,
    storage_adapter: &Option<String>,
    card_names_db: &Option<PathBuf>,
    card_hash_db: &Option<PathBuf>,
    no_local_cache: bool,
    debug: bool,
) -> Result<BTreeMap<String, Value>> {
    let mut map = BTreeMap::new();
    if query {
        map.insert("queryingEnabled".into(), json!(true));
    }
    if no_query {
        map.insert("queryingEnabled".into(), json!(false));
    }
    if enable_collection {
        map.insert("collectionEnabled".into(), json!(true));
    }
    if pretty {
        map.insert("prettyLogging".into(), json!(true));
    }
    if no_pretty {
        map.insert("prettyLogging".into(), json!(false));
    }
    if let Some(adapter) = storage_adapter {
        map.insert("storageAdapter".into(), json!(adapter));
    }
    if let Some(p) = card_names_db {
        map.insert("cardNamesDbPath".into(), json!(p.display().to_string()));
    }
    if let Some(p) = card_hash_db {
        map.insert("cardHashDbPath".into(), json!(p.display().to_string()));
    }
    if no_local_cache {
        map.insert("localCacheEnabled".into(), json!(false));
    }
    if debug {
        map.insert("debugLogging".into(), json!(true));
    }
    validate_config_layer(&Value::Object(map.clone().into_iter().collect()), "configuration overrides")?;
    Ok(map)
}

fn table_log(entries: &[Value]) -> String {
    if entries.is_empty() {
        return "No operations logged yet.".to_string();
    }
    let mut out = String::from(
        "SEQ  LOGGED_AT                 DECISION         NAME                         FILE                                               ERROR\n",
    );
    for e in entries {
        out.push_str(&format!(
            "{:<4} {:<26} {:<16} {:<28} {:<50} {}\n",
            e.get("seq").and_then(|v| v.as_i64()).unwrap_or(0),
            e.get("loggedAt").and_then(|v| v.as_str()).unwrap_or(""),
            e.get("decision").and_then(|v| v.as_str()).unwrap_or(""),
            e.get("matchedName").and_then(|v| v.as_str()).unwrap_or("-"),
            e.get("filePath").and_then(|v| v.as_str()).unwrap_or(""),
            e.get("error").and_then(|v| v.as_str()).unwrap_or("")
        ));
    }
    out
}

fn scan_bool_override(doc: &Value, key: &str, default: bool) -> Result<bool> {
    match doc.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => bail!("bad_request: scan option \"{key}\" must be a boolean"),
    }
}

fn log_entries(conn: &Connection, limit: usize, since: Option<&str>) -> Result<Vec<Value>> {
    let mut sql = String::from(
        "SELECT seq, file_path, file_sha256, format, width, height, extracted_title,
                extracted_type_line, set_code, collector_number, rarity, matched_name, percentage,
                verified_printing, decision, error, duration_ms, debug_json, logged_at
         FROM scans",
    );
    let mut params_vec: Vec<String> = Vec::new();
    if let Some(s) = since {
        if !s.trim().is_empty() {
            sql.push_str(" WHERE logged_at >= ?1");
            params_vec.push(s.trim().to_string());
        }
    }
    sql.push_str(" ORDER BY seq DESC LIMIT ");
    sql.push_str(&limit.max(1).to_string());
    let mut stmt = conn.prepare(&sql)?;
    let map_row = |row: &rusqlite::Row<'_>| -> rusqlite::Result<Value> {
        let debug_json: Option<String> = row.get(17)?;
        Ok(json!({
            "seq": row.get::<_, i64>(0)?,
            "filePath": row.get::<_, String>(1)?,
            "fileSha256": row.get::<_, Option<String>>(2)?,
            "format": row.get::<_, Option<String>>(3)?,
            "width": row.get::<_, Option<i64>>(4)?,
            "height": row.get::<_, Option<i64>>(5)?,
            "extractedTitle": row.get::<_, Option<String>>(6)?,
            "extractedTypeLine": row.get::<_, Option<String>>(7)?,
            "setCode": row.get::<_, Option<String>>(8)?,
            "collectorNumber": row.get::<_, Option<String>>(9)?,
            "rarity": row.get::<_, Option<String>>(10)?,
            "matchedName": row.get::<_, Option<String>>(11)?,
            "percentage": row.get::<_, Option<f64>>(12)?,
            "verifiedPrinting": row.get::<_, Option<i64>>(13)?.map(|v| v != 0),
            "decision": row.get::<_, String>(14)?,
            "error": row.get::<_, Option<String>>(15)?,
            "durationMs": row.get::<_, i64>(16)?,
            "debug": debug_json.and_then(|s| serde_json::from_str::<Value>(&s).ok()),
            "loggedAt": row.get::<_, String>(18)?
        }))
    };
    let mut out = Vec::new();
    if let Some(first) = params_vec.first() {
        let rows = stmt.query_map([first], map_row)?;
        for r in rows {
            out.push(r?);
        }
    } else {
        let rows = stmt.query_map([], map_row)?;
        for r in rows {
            out.push(r?);
        }
    }
    Ok(out)
}

fn log_stats_value(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare("SELECT decision, error, percentage FROM scans")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<f64>>(2)?,
        ))
    })?;
    let mut total = 0i64;
    let mut by_decision: BTreeMap<String, i64> = BTreeMap::new();
    let mut error_count = 0i64;
    let mut conf_sum = 0.0f64;
    let mut conf_count = 0i64;
    for r in rows {
        let (decision, error, percentage) = r?;
        total += 1;
        *by_decision
            .entry(if decision.is_empty() { "unknown".into() } else { decision })
            .or_insert(0) += 1;
        if error.is_some() {
            error_count += 1;
        }
        if let Some(p) = percentage {
            conf_sum += p;
            conf_count += 1;
        }
    }
    Ok(json!({
        "total": total,
        "byDecision": by_decision,
        "errorCount": error_count,
        "avgTopConfidence": if conf_count > 0 { Some(((conf_sum / conf_count as f64) * 1_000_000.0).round() / 1_000_000.0) } else { None }
    }))
}

fn collection_rows(conn: &Connection) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare(
        "SELECT card_name, card_set, quantity, unit_value, estimated_value, updated_at
         FROM collection ORDER BY card_name, card_set",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(json!({
            "card_name": r.get::<_, String>(0)?,
            "card_set": r.get::<_, String>(1)?,
            "quantity": r.get::<_, i64>(2)?,
            "unit_value": r.get::<_, f64>(3)?,
            "estimated_value": r.get::<_, f64>(4)?,
            "updated_at": r.get::<_, String>(5)?
        }))
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

fn needs_attention_rows(conn: &Connection) -> Result<Vec<Value>> {
    let mut stmt = conn.prepare(
        "SELECT file_path, image_sha256, matched_name, set_code, collector_number, reason, logged_at
         FROM needs_attention ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(json!({
            "file_path": r.get::<_, String>(0)?,
            "image_sha256": r.get::<_, String>(1)?,
            "matched_name": r.get::<_, Option<String>>(2)?,
            "set_code": r.get::<_, Option<String>>(3)?,
            "collector_number": r.get::<_, Option<String>>(4)?,
            "reason": r.get::<_, String>(5)?,
            "logged_at": r.get::<_, String>(6)?
        }))
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

fn export_state(conn: &Connection) -> Result<Value> {
    Ok(json!({
        "schema": "p42-state-v1",
        "port": PORT_ID,
        "version": port_p42_mtg_card_analyzer::APP_VERSION,
        "names": load_names(conn)?,
        "printings": load_printings(conn)?,
        "collection": collection_rows(conn)?,
        "needs_attention": needs_attention_rows(conn)?,
        "scans": log_entries(conn, 10_000, None)?
    }))
}

fn import_document(conn: &Connection, data_dir: &FsPath, raw: &str, source: &str) -> Result<Value> {
    let doc: Value = serde_json::from_str(raw).context("import is not valid JSON")?;
    let cards_value = if let Some(arr) = doc.get("printings").or_else(|| doc.get("cards")) {
        Value::Array(arr.as_array().cloned().unwrap_or_default())
    } else if doc.is_array() {
        doc.clone()
    } else {
        bail!("bad_request: expected catalog array or p42-state-v1 document");
    };
    let cards: Vec<CardRecord> =
        serde_json::from_value(cards_value).context("bad_request: invalid card records")?;
    if cards.is_empty() {
        bail!("bad_request: no card records in import");
    }
    let sha = sha256_hex(raw.as_bytes());
    let tx = conn.unchecked_transaction()?;
    let mut names = 0usize;
    for card in &cards {
        let norm = normalize_for_match(&card.name);
        if norm.is_empty() {
            bail!("bad_request: invalid card name");
        }
        tx.execute(
            "INSERT OR REPLACE INTO names (name, normalized, source, sha256) VALUES (?1, ?2, ?3, ?4)",
            params![card.name, norm, source, sha],
        )?;
        upsert_printing(&tx, card, source)?;
        names += 1;
    }
    let mut collection_imported = 0usize;
    if let Some(entries) = doc.get("collection").and_then(|v| v.as_array()) {
        for entry in entries {
            let card_name = entry
                .get("card_name")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("bad_request: collection entry missing card_name"))?;
            let card_set = entry
                .get("card_set")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("bad_request: collection entry missing card_set"))?;
            let quantity = entry.get("quantity").and_then(|v| v.as_i64()).unwrap_or(0);
            let unit_value = entry.get("unit_value").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let estimated = entry
                .get("estimated_value")
                .and_then(|v| v.as_f64())
                .unwrap_or(((quantity as f64) * unit_value * 100.0).round() / 100.0);
            tx.execute(
                "INSERT OR REPLACE INTO collection
                 (card_name, card_set, quantity, unit_value, estimated_value, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, datetime('now'))",
                params![card_name, card_set, quantity, unit_value, estimated],
            )?;
            collection_imported += 1;
        }
    }
    let mut needs_attention_imported = 0usize;
    if let Some(entries) = doc.get("needs_attention").and_then(|v| v.as_array()) {
        for entry in entries {
            let file_path = entry.get("file_path").and_then(|v| v.as_str()).unwrap_or("");
            let sha_val = entry.get("image_sha256").and_then(|v| v.as_str()).unwrap_or("");
            let reason = entry.get("reason").and_then(|v| v.as_str()).unwrap_or("imported");
            let changed = tx.execute(
                "INSERT OR IGNORE INTO needs_attention
                 (file_path, image_sha256, matched_name, set_code, collector_number, reason)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    file_path,
                    sha_val,
                    entry.get("matched_name").and_then(|v| v.as_str()),
                    entry.get("set_code").and_then(|v| v.as_str()),
                    entry.get("collector_number").and_then(|v| v.as_str()),
                    reason
                ],
            )?;
            if changed > 0 {
                needs_attention_imported += 1;
            }
        }
    }
    tx.commit()?;
    record_provenance(data_dir, source, &sha, raw.len())?;
    Ok(json!({
        "ok": true,
        "imported": cards.len(),
        "names": names,
        "collection_imported": collection_imported,
        "needs_attention_imported": needs_attention_imported,
        "sha256": sha,
        "source": source
    }))
}

fn markdown_report(report: &Value) -> String {
    let mut out = String::new();
    out.push_str("# P42 MTG Card Analyzer Report\n\n");
    out.push_str(&format!(
        "- File: `{}`\n- SHA-256: `{}`\n- Decision: **{}**\n",
        report.get("file").and_then(|v| v.as_str()).unwrap_or(""),
        report.get("sha256").and_then(|v| v.as_str()).unwrap_or(""),
        report.get("decision").and_then(|v| v.as_str()).unwrap_or("unknown")
    ));
    if let Some(ext) = report.get("extracted") {
        out.push_str(&format!(
            "\n## Extracted\n\n- Title OCR: `{}`\n- Type line: `{}`\n- Set: `{}`\n- Collector number: `{}`\n- Rarity: `{}`\n",
            ext.get("title_text").and_then(|v| v.as_str()).unwrap_or(""),
            ext.get("type_line").and_then(|v| v.as_str()).unwrap_or(""),
            ext.get("set_code").and_then(|v| v.as_str()).unwrap_or(""),
            ext.get("collector_number").and_then(|v| v.as_str()).unwrap_or(""),
            ext.get("rarity").and_then(|v| v.as_str()).unwrap_or("")
        ));
    }
    if let Some(card) = report.get("card") {
        out.push_str(&format!(
            "\n## Card Analysis\n\n- Name: **{}**\n- Mana cost: {}\n- Mana value: {}\n- Colors: {}\n- Type: {}\n- Keywords: {}\n",
            card.get("name").and_then(|v| v.as_str()).unwrap_or(""),
            card.get("mana_cost").and_then(|v| v.as_str()).unwrap_or(""),
            card.get("mana_value").and_then(|v| v.as_f64()).unwrap_or(0.0),
            card.get("color_identity").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default(),
            card.get("type_line").and_then(|v| v.as_str()).unwrap_or(""),
            card.get("keywords").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default()
        ));
    }
    out
}

fn regression_value(
    conn: &Connection,
    font: &port_p42_mtg_card_analyzer::Font,
    manifest: Option<&FsPath>,
) -> Result<Value> {
    let cases = match manifest {
        Some(path) => {
            let raw = fs::read_to_string(path)
                .with_context(|| format!("read {}", path.display()))?;
            port_p42_mtg_card_analyzer::parse_manifest(&raw)?
        }
        None => port_p42_mtg_card_analyzer::embedded_manifest()?,
    };
    let names = load_names(conn)?;
    let printings = load_printings(conn)?;
    let base_dir = manifest
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_default();
    let mut results = Vec::new();
    let mut passed = 0usize;
    for case in &cases {
        let bytes: Vec<u8> = if let Some(b) = port_p42_mtg_card_analyzer::embedded_fixture_bytes(&case.image) {
            b.to_vec()
        } else {
            let path = base_dir.join(&case.image);
            match fs::read(&path) {
                Ok(b) => b,
                Err(err) => {
                    results.push(json!({
                        "id": case.id,
                        "passed": false,
                        "errors": [format!("could not read {}: {err}", path.display())]
                    }));
                    continue;
                }
            }
        };
        match run_pipeline(&bytes, &names, &printings, font) {
            Ok(result) => {
                let mut errors = Vec::new();
                if result.extracted.title_text != case.expected_title_text {
                    errors.push(format!(
                        "title_text: expected {:?}, got {:?}",
                        case.expected_title_text, result.extracted.title_text
                    ));
                }
                if result.extracted.type_line != case.expected_type_line {
                    errors.push(format!(
                        "type_line: expected {:?}, got {:?}",
                        case.expected_type_line, result.extracted.type_line
                    ));
                }
                if !result.extracted.set_code.eq_ignore_ascii_case(&case.expected_set_code) {
                    errors.push(format!(
                        "set_code: expected {:?}, got {:?}",
                        case.expected_set_code, result.extracted.set_code
                    ));
                }
                if normalize_for_match(&port_p42_mtg_card_analyzer::normalize_collector_number(&result.extracted.collector_number))
                    != normalize_for_match(&port_p42_mtg_card_analyzer::normalize_collector_number(&case.expected_collector_number))
                {
                    errors.push(format!(
                        "collector_number: expected {:?}, got {:?}",
                        case.expected_collector_number, result.extracted.collector_number
                    ));
                }
                if result.extracted.rarity != case.expected_rarity {
                    errors.push(format!(
                        "rarity: expected {:?}, got {:?}",
                        case.expected_rarity, result.extracted.rarity
                    ));
                }
                if result.matched_name.as_deref() != Some(case.expected_name.as_str()) {
                    errors.push(format!(
                        "matched_name: expected {:?}, got {:?}",
                        case.expected_name, result.matched_name
                    ));
                }
                if !result.verified_printing {
                    errors.push("verified_printing: expected true".to_string());
                }
                if result.decision != "matched" {
                    errors.push(format!("decision: expected \"matched\", got {:?}", result.decision));
                }
                let ok = errors.is_empty();
                if ok {
                    passed += 1;
                }
                results.push(json!({
                    "id": case.id,
                    "passed": ok,
                    "decision": result.decision,
                    "expected_name": case.expected_name,
                    "actual_name": result.matched_name,
                    "expected_title_text": case.expected_title_text,
                    "actual_title_text": result.extracted.title_text,
                    "set_code": result.extracted.set_code,
                    "collector_number": result.extracted.collector_number,
                    "rarity": result.extracted.rarity,
                    "errors": errors
                }));
            }
            Err(err) => results.push(json!({
                "id": case.id,
                "passed": false,
                "errors": [format!("{err:#}")]
            })),
        }
    }
    let total = cases.len();
    let failed = total - passed;
    Ok(json!({
        "schema": "p42-regression-report-v1",
        "total": total,
        "passed": passed,
        "failed": failed,
        "passRate": if total > 0 { ((passed as f64 / total as f64) * 100.0).round() } else { 0.0 },
        "cases": results,
        "attribution": ATTRIBUTION
    }))
}

fn run() -> Result<()> {
    let cli = Cli::parse_from(preprocess_args());
    let data_dir = resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let conn = open_db(&data_dir, &[("0001_init", MIGRATION_SQL)])?;
    seed_if_empty(&conn, &data_dir)?;
    let font = port_p42_mtg_card_analyzer::parse_font(port_p42_mtg_card_analyzer::FIXTURE_FONT)?;

    if let Some(path) = &cli.import {
        let raw = read_text(path)?;
        let summary = import_document(&conn, &data_dir, &raw, &format!("file:{}", path.display()))?;
        eprintln!("imported {}", path.display());
        if cli.command.is_none() {
            print_json(&summary);
            return Ok(());
        }
    }
    if let Some(path) = &cli.export {
        let doc = export_state(&conn)?;
        let text = serde_json::to_string_pretty(&doc)?;
        write_text(path, &text)?;
        let summary = json!({
            "exported": true,
            "file": path.display().to_string(),
            "bytes": text.len(),
            "sha256": sha256_hex(text.as_bytes())
        });
        eprintln!("exported state to {}", path.display());
        if cli.command.is_none() {
            print_json(&summary);
            return Ok(());
        }
    }

    let Some(command) = cli.command else {
        print_json(&json!({
            "port": PORT_ID,
            "version": port_p42_mtg_card_analyzer::APP_VERSION,
            "runtime": "rust-single-binary",
            "data_dir": data_dir.display().to_string(),
            "commands": ["scan","names","log","collection","batch","analyze","report","serve","regression","migrate","diagnostics","config","provenance","export","import"],
            "attribution": ATTRIBUTION
        }));
        return Ok(());
    };

    match command {
        Command::Scan {
            paths,
            query,
            no_query,
            enable_collection,
            pretty,
            no_pretty,
            storage_adapter,
            card_names_db,
            card_hash_db,
            no_local_cache,
            debug,
            format,
            out,
        } => {
            let overrides = scan_config_overrides(
                query,
                no_query,
                enable_collection,
                pretty,
                no_pretty,
                &storage_adapter,
                &card_names_db,
                &card_hash_db,
                no_local_cache,
                debug,
            )?;
            let (config, _sources) = config_for(cli.config.as_deref(), overrides)?;
            let query_allowed = config.querying_enabled;
            let collection_on = config.collection_enabled;
            let debug_on = config.debug_logging;
            if paths.len() == 1 {
                let outcome = scan_path(
                    &conn,
                    &data_dir,
                    &config,
                    &font,
                    &paths[0],
                    query_allowed,
                    collection_on,
                    debug_on,
                )?;
                if let Some(out_path) = &out {
                    write_text(out_path, &serde_json::to_string_pretty(&outcome.report)?)?;
                }
                if format == "json" {
                    print_json(&outcome.report);
                } else {
                    println!("{}", format_pretty_scan(&outcome.report));
                }
            } else {
                let mut reports = Vec::new();
                let mut cards = Vec::new();
                for path in &paths {
                    let outcome = scan_path(
                        &conn,
                        &data_dir,
                        &config,
                        &font,
                        path,
                        query_allowed,
                        collection_on,
                        debug_on,
                    )?;
                    if let Some(card) = outcome.card {
                        if !cards.iter().any(|c: &CardRecord| c.name == card.name && c.set_code == card.set_code && c.collector_number == card.collector_number) {
                            cards.push(card);
                        }
                    }
                    reports.push(outcome.report);
                }
                let doc = json!({
                    "schema": "p42-batch-report-v1",
                    "count": reports.len(),
                    "reports": reports,
                    "summary": batch_summary(&cards),
                    "attribution": ATTRIBUTION
                });
                if let Some(out_path) = &out {
                    write_text(out_path, &serde_json::to_string_pretty(&doc)?)?;
                }
                if format == "pretty" {
                    let chunks: Vec<String> = doc["reports"]
                        .as_array()
                        .map(|a| a.iter().map(format_pretty_scan).collect())
                        .unwrap_or_default();
                    println!("{}", chunks.join("\n\n"));
                } else {
                    print_json(&doc);
                }
            }
            Ok(())
        }
        Command::Names { cmd } => {
            match cmd {
                NamesCmd::Seed { file } => {
                    let (raw, source, owned): (String, String, Option<String>) = match &file {
                        Some(path) => {
                            let text = read_text(path)?;
                            (text.clone(), format!("file:{}", path.display()), Some(text))
                        }
                        None => (
                            port_p42_mtg_card_analyzer::FIXTURE_CARDS.to_string(),
                            "embedded:fixtures/cards.json".to_string(),
                            None,
                        ),
                    };
                    let _ = owned;
                    print_json(&seed_catalog(&conn, &data_dir, &raw, &source)?);
                }
                NamesCmd::List => {
                    let names = load_names(&conn)?;
                    print_json(&json!({"count": names.len(), "names": names}));
                }
                NamesCmd::Stats => {
                    print_json(&name_stats(&conn)?);
                }
            }
            Ok(())
        }
        Command::Log { cmd } => {
            match cmd {
                LogCmd::Dump {
                    limit,
                    since,
                    format,
                } => {
                    let entries = log_entries(&conn, limit, since.as_deref())?;
                    if format == "json" {
                        print_json(&json!({"count": entries.len(), "entries": entries}));
                    } else {
                        print!("{}", table_log(&entries));
                    }
                }
                LogCmd::Stats => {
                    print_json(&log_stats_value(&conn)?);
                }
            }
            Ok(())
        }
        Command::Collection { cmd } => {
            match cmd {
                CollectionCmd::List => {
                    let rows = collection_rows(&conn)?;
                    print_json(&json!({"count": rows.len(), "entries": rows}));
                }
                CollectionCmd::Update {
                    card_name,
                    card_set,
                    quantity,
                    storage_adapter,
                } => {
                    if quantity < 0 {
                        bail!("bad_request: --quantity must be non-negative");
                    }
                    if let Some(a) = storage_adapter {
                        if a != "nedb" && a != "rds" {
                            bail!("Invalid storageAdapter \"{a}\". Expected one of: nedb, rds");
                        }
                    }
                    let existing: Option<(f64, f64)> = conn
                        .query_row(
                            "SELECT unit_value, estimated_value FROM collection WHERE card_name = ?1 AND card_set = ?2",
                            params![card_name, card_set],
                            |r| Ok((r.get(0)?, r.get(1)?)),
                        )
                        .optional()?;
                    let Some((unit_value, _)) = existing else {
                        bail!(
                            "not_found: collection entry \"{card_name}\" ({card_set}) does not exist"
                        );
                    };
                    let estimated = ((quantity as f64) * unit_value * 100.0).round() / 100.0;
                    conn.execute(
                        "UPDATE collection SET quantity = ?1, estimated_value = ?2, updated_at = datetime('now')
                         WHERE card_name = ?3 AND card_set = ?4",
                        params![quantity, estimated, card_name, card_set],
                    )?;
                    print_json(&json!({
                        "updated": true,
                        "card_name": card_name,
                        "card_set": card_set,
                        "quantity": quantity,
                        "unit_value": unit_value,
                        "estimated_value": estimated
                    }));
                }
                CollectionCmd::Remove {
                    card_name,
                    card_set,
                    storage_adapter,
                } => {
                    if let Some(a) = storage_adapter {
                        if a != "nedb" && a != "rds" {
                            bail!("Invalid storageAdapter \"{a}\". Expected one of: nedb, rds");
                        }
                    }
                    let changed = conn.execute(
                        "DELETE FROM collection WHERE card_name = ?1 AND card_set = ?2",
                        params![card_name, card_set],
                    )?;
                    if changed == 0 {
                        bail!(
                            "not_found: collection entry \"{card_name}\" ({card_set}) does not exist"
                        );
                    }
                    print_json(&json!({
                        "removed": true,
                        "card_name": card_name,
                        "card_set": card_set
                    }));
                }
            }
            Ok(())
        }
        Command::Batch { dir, out, format } => {
            let (config, _) = config_for(cli.config.as_deref(), BTreeMap::new())?;
            let doc = batch_document(
                &conn,
                &data_dir,
                &config,
                &font,
                &dir,
                config.querying_enabled,
                config.collection_enabled,
                config.debug_logging,
            )?;
            if let Some(out_path) = out {
                if format == "md" {
                    let mut md = format!("# P42 Batch Report\n\n- Directory: `{}`\n- Count: {}\n- Matched: {}\n\n", dir.display(), doc["count"], doc["matched"]);
                    if let Some(reports) = doc["reports"].as_array() {
                        for r in reports {
                            md.push_str(&markdown_report(r));
                            md.push_str("\n---\n\n");
                        }
                    }
                    write_text(&out_path, &md)?;
                } else {
                    write_text(&out_path, &serde_json::to_string_pretty(&doc)?)?;
                }
                print_json(&json!({
                    "written": true,
                    "file": out_path.display().to_string(),
                    "count": doc["count"],
                    "matched": doc["matched"],
                    "summary": doc["summary"]
                }));
            } else {
                print_json(&doc);
            }
            Ok(())
        }
        Command::Analyze {
            name,
            image,
            format,
        } => {
            if let Some(image) = image {
                let (config, _) = config_for(cli.config.as_deref(), BTreeMap::new())?;
                let outcome = scan_path(
                    &conn,
                    &data_dir,
                    &config,
                    &font,
                    &image,
                    false,
                    false,
                    true,
                )?;
                if format == "text" {
                    println!("{}", format_pretty_scan(&outcome.report));
                } else {
                    print_json(&outcome.report);
                }
                return Ok(());
            }
            let Some(name) = name else {
                bail!("bad_request: analyze requires --name or --image");
            };
            let printings = load_printings(&conn)?;
            let norm = normalize_for_match(&name);
            let matches: Vec<CardRecord> = printings
                .into_iter()
                .filter(|c| normalize_for_match(&c.name) == norm)
                .collect();
            let Some(card) = matches.first() else {
                bail!("not_found: no card named \"{name}\"");
            };
            let mut out = analyze_card(card);
            out["available_printings"] = json!(matches
                .iter()
                .map(|c| json!({
                    "set_code": c.set_code,
                    "set_name": c.set_name,
                    "collector_number": c.collector_number,
                    "rarity": c.rarity
                }))
                .collect::<Vec<_>>());
            out["attribution"] = json!(ATTRIBUTION);
            if format == "text" {
                println!("{}", serde_json::to_string_pretty(&out)?);
            } else {
                print_json(&out);
            }
            Ok(())
        }
        Command::Report {
            image,
            out,
            format,
        } => {
            let (config, _) = config_for(cli.config.as_deref(), BTreeMap::new())?;
            let outcome = scan_path(
                &conn,
                &data_dir,
                &config,
                &font,
                &image,
                false,
                false,
                true,
            )?;
            if let Some(out_path) = out {
                if format == "md" {
                    write_text(&out_path, &markdown_report(&outcome.report))?;
                } else {
                    write_text(&out_path, &serde_json::to_string_pretty(&outcome.report)?)?;
                }
                print_json(&json!({
                    "written": true,
                    "file": out_path.display().to_string(),
                    "decision": outcome.report["decision"]
                }));
            } else if format == "md" {
                println!("{}", markdown_report(&outcome.report));
            } else {
                print_json(&outcome.report);
            }
            Ok(())
        }
        Command::Serve { addr } => {
            let (config, _) = config_for(cli.config.as_deref(), BTreeMap::new())?;
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(serve(addr, conn, data_dir, config))?;
            Ok(())
        }
        Command::Regression { manifest, format } => {
            let report = regression_value(&conn, &font, manifest.as_deref())?;
            if format == "text" {
                println!(
                    "Regression: {}/{} passed ({}%)",
                    report["passed"], report["total"], report["passRate"]
                );
                if let Some(cases) = report["cases"].as_array() {
                    for case in cases {
                        println!(
                            "{} {}",
                            if case["passed"].as_bool().unwrap_or(false) { "PASS" } else { "FAIL" },
                            case["id"].as_str().unwrap_or("?")
                        );
                    }
                }
            } else {
                print_json(&report);
            }
            if report["failed"].as_u64().unwrap_or(0) > 0 {
                bail!("regression_failed: {} fixture(s) failed", report["failed"]);
            }
            Ok(())
        }
        Command::Migrate {
            to,
            dry_run,
            force,
            card_names_db,
        } => {
            let _ = (dry_run, force, card_names_db);
            if to != "rds" {
                bail!("bad_request: unsupported migration target \"{to}\" (only rds is named upstream)");
            }
            bail!("unsupported_adapter: legacy MySQL/RDS backend is out of scope for the local-first single binary; collection and needs-attention data already live in SQLite");
        }
        Command::Diagnostics {
            limit,
            with_mysql,
        } => {
            let stats = name_stats(&conn)?;
            let names = stats["uniqueNames"].as_u64().unwrap_or(0);
            let (config, sources) = config_for(cli.config.as_deref(), BTreeMap::new())?;
            let operations = log_entries(&conn, limit, None)?;
            let checks = json!([
                {"name": "name_index", "ok": names > 0, "detail": if names > 0 { "usable local name index" } else { "required local card-name index is empty" }},
                {"name": "sqlite", "ok": true, "detail": port_core::db_path(&data_dir).display().to_string()},
                {"name": "runtime", "ok": true, "detail": "rust-single-binary (no Node/Python/Tesseract runtime)"},
                {"name": "network", "ok": true, "detail": "disabled; fixture seed and imports only"}
            ]);
            let mut bundle = json!({
                "application": {"name": PORT_ID, "version": port_p42_mtg_card_analyzer::APP_VERSION},
                "runtime": "rust-single-binary",
                "platform": {
                    "os": std::env::consts::OS,
                    "arch": std::env::consts::ARCH
                },
                "attribution": ATTRIBUTION,
                "environment_checks": checks,
                "config": config_list_value(&config, &sources),
                "databases": {
                    "card_names_db": port_core::db_path(&data_dir).display().to_string(),
                    "operations_db": port_core::db_path(&data_dir).display().to_string(),
                    "data_dir": data_dir.display().to_string()
                },
                "name_index": stats,
                "operations": operations,
                "fixture_hashes": fixture_hashes().iter().map(|(n, s, b)| json!({"name": n, "sha256": s, "bytes": b})).collect::<Vec<_>>()
            });
            if with_mysql {
                bundle["mysql"] = json!({
                    "checked": false,
                    "ok": false,
                    "warning": "legacy MySQL/RDS adapter is not available in the single local-first binary"
                });
            }
            if names == 0 {
                print_json(&bundle);
                bail!("required name index is empty; run `names seed`");
            }
            print_json(&bundle);
            Ok(())
        }
        Command::Config { cmd } => {
            match cmd {
                ConfigCmd::List => {
                    let (config, sources) = config_for(cli.config.as_deref(), BTreeMap::new())?;
                    print_json(&config_list_value(&config, &sources));
                }
                ConfigCmd::Get { key } => {
                    let (config, _) = config_for(cli.config.as_deref(), BTreeMap::new())?;
                    let value = config_key_value(&config, &key)?;
                    match value {
                        Value::String(s) => println!("{s}"),
                        other => println!("{other}"),
                    }
                }
                ConfigCmd::Set { key, value } => {
                    let (file_path, stored) =
                        write_config_value(cli.config.as_deref(), &key, &value)?;
                    print_json(&json!({
                        "updated": true,
                        "key": key,
                        "value": stored,
                        "filePath": file_path
                    }));
                }
            }
            Ok(())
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
                "fixture_hashes": fixture_hashes().iter().map(|(n, s, b)| json!({"name": n, "sha256": s, "bytes": b})).collect::<Vec<_>>()
            }));
            Ok(())
        }
        Command::Export { file } => {
            let doc = export_state(&conn)?;
            let text = serde_json::to_string_pretty(&doc)?;
            write_text(&file, &text)?;
            print_json(&json!({
                "exported": true,
                "file": file.display().to_string(),
                "bytes": text.len(),
                "sha256": sha256_hex(text.as_bytes())
            }));
            Ok(())
        }
        Command::Import { file } => {
            let raw = read_text(&file)?;
            print_json(&import_document(
                &conn,
                &data_dir,
                &raw,
                &format!("file:{}", file.display()),
            )?);
            Ok(())
        }
    }
}

// ---------------------------------------------------------------------------
// HTTP
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct AppState {
    db: Arc<Mutex<Connection>>,
    data_dir: Arc<PathBuf>,
    config: Arc<Config>,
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
    let (code, status) = if trimmed.starts_with("unsupported_adapter") {
        ("unsupported_adapter".to_string(), StatusCode::UNPROCESSABLE_ENTITY)
    } else if trimmed.starts_with("not_found")
        || trimmed.ends_with("_not_found")
        || trimmed.contains("does not exist")
        || trimmed.contains("no card named")
        || trimmed.contains(": not_found")
    {
        let code = trimmed
            .split(':')
            .next()
            .unwrap_or("not_found")
            .trim()
            .to_string();
        let code = if code.is_empty() { "not_found".into() } else { code };
        (code, StatusCode::NOT_FOUND)
    } else if trimmed.starts_with("bad_")
        || trimmed.contains("must be one of")
        || trimmed.contains("expects true or false")
        || trimmed.contains("Unknown config key")
        || trimmed.contains("Invalid storageAdapter")
        || trimmed.contains("is not valid JSON")
        || trimmed.contains("Config file at")
        || trimmed.contains("configuration must be")
        || trimmed.contains("not allowed")
        || trimmed.contains("requires ")
    {
        let prefix = trimmed.split(':').next().unwrap_or("").trim();
        let code = if prefix.starts_with("bad_") {
            prefix.to_string()
        } else {
            "bad_request".to_string()
        };
        (code, StatusCode::BAD_REQUEST)
    } else {
        let code = trimmed.split(':').next().unwrap_or("error").trim().to_string();
        (code, StatusCode::INTERNAL_SERVER_ERROR)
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
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "txt" => "text/plain; charset=utf-8",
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
    let (names, printings, scans, collection, needs_attention) = match guard {
        Some(conn) => (
            count_table(&conn, "names"),
            count_table(&conn, "printings"),
            count_table(&conn, "scans"),
            count_table(&conn, "collection"),
            count_table(&conn, "needs_attention"),
        ),
        None => (0, 0, 0, 0, 0),
    };
    Json(health_payload(
        PORT_ID,
        json!({
            "names": names,
            "printings": printings,
            "scans": scans,
            "collection": collection,
            "needs_attention": needs_attention,
            "routes": ROUTE_COUNT,
            "ui_assets": OwnAssets::iter().count(),
            "shared_ui_assets": port_ui::asset_count(),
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

async fn http_app_js(State(_state): State<AppState>) -> Response {
    own_asset_response("app.js")
}

async fn http_style_css(State(_state): State<AppState>) -> Response {
    own_asset_response("style.css")
}

async fn http_own_asset(State(_state): State<AppState>, AxPath(path): AxPath<String>) -> Response {
    own_asset_response(&path)
}

async fn http_shared_asset(State(_state): State<AppState>, AxPath(path): AxPath<String>) -> Response {
    match port_ui::get(&path) {
        Some((mime, bytes)) => body_text(
            StatusCode::OK,
            &mime,
            String::from_utf8_lossy(&bytes).to_string(),
        ),
        None => error_response(anyhow!("not_found: asset {path}")),
    }
}

async fn http_status(State(state): State<AppState>) -> Json<Value> {
    let counts = match state.db.lock() {
        Ok(conn) => json!({
            "names": count_table(&conn, "names"),
            "printings": count_table(&conn, "printings"),
            "scans": count_table(&conn, "scans"),
            "collection": count_table(&conn, "collection"),
            "needs_attention": count_table(&conn, "needs_attention")
        }),
        Err(_) => json!({}),
    };
    Json(json!({
        "port": PORT_ID,
        "version": port_p42_mtg_card_analyzer::APP_VERSION,
        "runtime": "rust-single-binary",
        "counts": counts,
        "config": {
            "storageAdapter": state.config.storage_adapter,
            "localCacheEnabled": state.config.local_cache_enabled,
            "collectionEnabled": state.config.collection_enabled,
            "queryingEnabled": state.config.querying_enabled
        },
        "fixture_count": fixture_hashes().len(),
        "attribution": ATTRIBUTION
    }))
}

async fn http_names(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let names = load_names(&conn)?;
        Ok(json!({"count": names.len(), "names": names}))
    })())
}

async fn http_names_seed(State(state): State<AppState>, body: String) -> Response {
    api_response((|| {
        let doc: Value = if body.trim().is_empty() {
            json!({})
        } else {
            serde_json::from_str(&body)
                .map_err(|e| anyhow!("bad_request: invalid JSON body: {e}"))?
        };
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        if let Some(file) = doc.get("file").and_then(|v| v.as_str()) {
            let raw = fs::read_to_string(file)
                .with_context(|| format!("read {}", file))?;
            seed_catalog(&conn, &state.data_dir, &raw, &format!("file:{file}"))
        } else {
            seed_catalog(
                &conn,
                &state.data_dir,
                port_p42_mtg_card_analyzer::FIXTURE_CARDS,
                "embedded:fixtures/cards.json",
            )
        }
    })())
}

async fn http_cards(State(state): State<AppState>, Query(query): Query<HashMap<String, String>>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let q = query.get("q").map(|s| s.to_ascii_lowercase()).unwrap_or_default();
        let printings = load_printings(&conn)?;
        let cards: Vec<Value> = printings
            .into_iter()
            .filter(|c| {
                q.is_empty()
                    || c.name.to_ascii_lowercase().contains(&q)
                    || c.type_line.to_ascii_lowercase().contains(&q)
                    || c.oracle_text.to_ascii_lowercase().contains(&q)
                    || c.set_code.eq_ignore_ascii_case(&q)
            })
            .map(|c| analyze_card(&c))
            .collect();
        Ok(json!({"count": cards.len(), "cards": cards}))
    })())
}

async fn http_analyze(State(state): State<AppState>, Query(query): Query<HashMap<String, String>>) -> Response {
    if let Some(name) = query.get("name") {
        return api_response((|| {
            let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
            let printings = load_printings(&conn)?;
            let norm = normalize_for_match(name);
            let matches: Vec<CardRecord> = printings
                .into_iter()
                .filter(|c| normalize_for_match(&c.name) == norm)
                .collect();
            let Some(card) = matches.first() else {
                bail!("not_found: no card named \"{name}\"");
            };
            let mut out = analyze_card(card);
            out["available_printings"] = json!(matches
                .iter()
                .map(|c| json!({
                    "set_code": c.set_code, "set_name": c.set_name,
                    "collector_number": c.collector_number, "rarity": c.rarity
                }))
                .collect::<Vec<_>>());
            out["attribution"] = json!(ATTRIBUTION);
            Ok(out)
        })());
    }
    if let Some(image) = query.get("image") {
        return api_response((|| {
            let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
            let font = port_p42_mtg_card_analyzer::parse_font(port_p42_mtg_card_analyzer::FIXTURE_FONT)?;
            let outcome = scan_path(
                &conn,
                &state.data_dir,
                &state.config,
                &font,
                FsPath::new(image),
                false,
                false,
                true,
            )?;
            Ok(outcome.report)
        })());
    }
    api_response(Err(anyhow!("bad_request: analyze requires ?name= or ?image=")))
}

async fn http_scan(State(state): State<AppState>, body: String) -> Response {
    api_response((|| {
        let doc: Value = serde_json::from_str(&body)
            .map_err(|e| anyhow!("bad_request: invalid JSON body: {e}"))?;
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let font = port_p42_mtg_card_analyzer::parse_font(port_p42_mtg_card_analyzer::FIXTURE_FONT)?;
        let query_allowed = scan_bool_override(&doc, "query", state.config.querying_enabled)?;
        let enable_collection =
            scan_bool_override(&doc, "enable_collection", state.config.collection_enabled)?;
        let debug = scan_bool_override(&doc, "debug", state.config.debug_logging)?;
        let no_local_cache = scan_bool_override(&doc, "no_local_cache", false)?;
        let log_enabled = state.config.local_cache_enabled && !no_local_cache;
        if let Some(path) = doc.get("path").and_then(|v| v.as_str()) {
            let outcome = scan_path_with_cache(
                &conn,
                &state.data_dir,
                &state.config,
                &font,
                FsPath::new(path),
                query_allowed,
                enable_collection,
                debug,
                log_enabled,
            )?;
            return Ok(outcome.report);
        }
        if let Some(b64) = doc.get("data_base64").and_then(|v| v.as_str()) {
            let filename = doc
                .get("filename")
                .and_then(|v| v.as_str())
                .unwrap_or("upload.bmp");
            let bytes = decode_base64(b64)?;
            let outcome = scan_bytes(
                &conn,
                &state.data_dir,
                &state.config,
                &font,
                &format!("upload:{filename}"),
                &bytes,
                query_allowed,
                enable_collection,
                debug,
                log_enabled,
            )?;
            return Ok(outcome.report);
        }
        bail!("bad_request: scan body requires \"path\" or \"filename\"+\"data_base64\"")
    })())
}

async fn http_batch(State(state): State<AppState>, body: String) -> Response {
    api_response((|| {
        let doc: Value = serde_json::from_str(&body)
            .map_err(|e| anyhow!("bad_request: invalid JSON body: {e}"))?;
        let dir = doc
            .get("dir")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("bad_request: batch requires \"dir\""))?;
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let font = port_p42_mtg_card_analyzer::parse_font(port_p42_mtg_card_analyzer::FIXTURE_FONT)?;
        batch_document(
            &conn,
            &state.data_dir,
            &state.config,
            &font,
            FsPath::new(dir),
            state.config.querying_enabled,
            state.config.collection_enabled,
            state.config.debug_logging,
        )
    })())
}

async fn http_log(State(state): State<AppState>, Query(query): Query<HashMap<String, String>>) -> Response {
    api_response((|| {
        let limit: usize = query
            .get("limit")
            .and_then(|v| v.parse().ok())
            .unwrap_or(50);
        let since = query.get("since").map(|s| s.as_str());
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let entries = log_entries(&conn, limit, since)?;
        Ok(json!({"count": entries.len(), "entries": entries}))
    })())
}

async fn http_log_stats(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        log_stats_value(&conn)
    })())
}

async fn http_collection(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let rows = collection_rows(&conn)?;
        Ok(json!({"count": rows.len(), "entries": rows}))
    })())
}

async fn http_collection_update(State(state): State<AppState>, body: String) -> Response {
    api_response((|| {
        let doc: Value = serde_json::from_str(&body)
            .map_err(|e| anyhow!("bad_request: invalid JSON body: {e}"))?;
        let card_name = doc
            .get("card_name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("bad_request: requires card_name, set, quantity"))?;
        let card_set = doc
            .get("set")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("bad_request: requires card_name, set, quantity"))?;
        let quantity = doc
            .get("quantity")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| anyhow!("bad_request: quantity must be an integer"))?;
        if quantity < 0 {
            bail!("bad_request: quantity must be non-negative");
        }
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let existing: Option<(f64,)> = conn
            .query_row(
                "SELECT unit_value FROM collection WHERE card_name = ?1 AND card_set = ?2",
                params![card_name, card_set],
                |r| Ok((r.get(0)?,)),
            )
            .optional()?;
        let Some((unit_value,)) = existing else {
            bail!("not_found: collection entry \"{card_name}\" ({card_set}) does not exist");
        };
        let estimated = ((quantity as f64) * unit_value * 100.0).round() / 100.0;
        conn.execute(
            "UPDATE collection SET quantity = ?1, estimated_value = ?2, updated_at = datetime('now')
             WHERE card_name = ?3 AND card_set = ?4",
            params![quantity, estimated, card_name, card_set],
        )?;
        Ok(json!({
            "updated": true,
            "card_name": card_name,
            "card_set": card_set,
            "quantity": quantity,
            "unit_value": unit_value,
            "estimated_value": estimated
        }))
    })())
}

async fn http_collection_remove(State(state): State<AppState>, Query(query): Query<HashMap<String, String>>) -> Response {
    api_response((|| {
        let card_name = query
            .get("card_name")
            .ok_or_else(|| anyhow!("bad_request: requires card_name and set query"))?;
        let card_set = query
            .get("set")
            .ok_or_else(|| anyhow!("bad_request: requires card_name and set query"))?;
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let changed = conn.execute(
            "DELETE FROM collection WHERE card_name = ?1 AND card_set = ?2",
            params![card_name, card_set],
        )?;
        if changed == 0 {
            bail!("not_found: collection entry \"{card_name}\" ({card_set}) does not exist");
        }
        Ok(json!({"removed": true, "card_name": card_name, "card_set": card_set}))
    })())
}

async fn http_config(State(state): State<AppState>) -> Response {
    api_response((|| {
        let (config, sources) = resolve_config(
            if state.config.config_path.is_empty() { None } else { Some(FsPath::new(&state.config.config_path)) },
            &BTreeMap::new(),
        )?;
        Ok(config_list_value(&config, &sources))
    })())
}

async fn http_config_set(State(state): State<AppState>, body: String) -> Response {
    api_response((|| {
        let doc: Value = serde_json::from_str(&body)
            .map_err(|e| anyhow!("bad_request: invalid JSON body: {e}"))?;
        let key = doc
            .get("key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("bad_request: requires key and value"))?;
        let value = match doc.get("value") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Bool(b)) => b.to_string(),
            Some(other) => other.to_string(),
            None => bail!("bad_request: requires key and value"),
        };
        let explicit = if state.config.config_path.is_empty() {
            None
        } else {
            Some(FsPath::new(&state.config.config_path))
        };
        let (file_path, stored) = write_config_value(explicit, key, &value)?;
        Ok(json!({"updated": true, "key": key, "value": stored, "filePath": file_path}))
    })())
}

fn diagnostics_value(conn: &Connection, data_dir: &FsPath, config: &Config, limit: usize, with_mysql: bool) -> Result<Value> {
    let stats = name_stats(conn)?;
    let names = stats["uniqueNames"].as_u64().unwrap_or(0);
    let operations = log_entries(conn, limit, None)?;
    let mut bundle = json!({
        "application": {"name": PORT_ID, "version": port_p42_mtg_card_analyzer::APP_VERSION},
        "runtime": "rust-single-binary",
        "platform": {"os": std::env::consts::OS, "arch": std::env::consts::ARCH},
        "attribution": ATTRIBUTION,
        "environment_checks": [
            {"name": "name_index", "ok": names > 0, "detail": if names > 0 { "usable local name index" } else { "required local card-name index is empty" }},
            {"name": "sqlite", "ok": true, "detail": port_core::db_path(data_dir).display().to_string()},
            {"name": "runtime", "ok": true, "detail": "rust-single-binary (no Node/Python/Tesseract runtime)"},
            {"name": "network", "ok": true, "detail": "disabled; fixture seed and imports only"}
        ],
        "config": {
            "storageAdapter": config.storage_adapter,
            "localCacheEnabled": config.local_cache_enabled,
            "collectionEnabled": config.collection_enabled,
            "queryingEnabled": config.querying_enabled,
            "prettyLogging": config.pretty_logging,
            "debugLogging": config.debug_logging
        },
        "databases": {
            "card_names_db": port_core::db_path(data_dir).display().to_string(),
            "operations_db": port_core::db_path(data_dir).display().to_string(),
            "data_dir": data_dir.display().to_string()
        },
        "name_index": stats,
        "operations": operations,
        "fixture_hashes": fixture_hashes().iter().map(|(n, s, b)| json!({"name": n, "sha256": s, "bytes": b})).collect::<Vec<_>>()
    });
    if with_mysql {
        bundle["mysql"] = json!({
            "checked": false,
            "ok": false,
            "warning": "legacy MySQL/RDS adapter is not available in the single local-first binary"
        });
    }
    Ok(bundle)
}

async fn http_diagnostics(State(state): State<AppState>, Query(query): Query<HashMap<String, String>>) -> Response {
    let limit: usize = query
        .get("limit")
        .and_then(|v| v.parse().ok())
        .unwrap_or(20);
    let with_mysql = query.get("with_mysql").map(|v| v == "1" || v == "true").unwrap_or(false);
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        diagnostics_value(&conn, &state.data_dir, &state.config, limit, with_mysql)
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
        import_document(&conn, &state.data_dir, &body, "http:import")
    })())
}

async fn http_regression(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let font = port_p42_mtg_card_analyzer::parse_font(port_p42_mtg_card_analyzer::FIXTURE_FONT)?;
        regression_value(&conn, &font, None)
    })())
}

async fn http_fallback() -> Response {
    error_response(anyhow!("not_found: route not found"))
}

fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(http_healthz))
        .route("/", get(http_ui_root))
        .route("/about", get(http_ui_root))
        .route("/app.js", get(http_app_js))
        .route("/style.css", get(http_style_css))
        .route("/static/{*path}", get(http_own_asset))
        .route("/assets/{*path}", get(http_shared_asset))
        .route("/api/status", get(http_status))
        .route("/api/names", get(http_names))
        .route("/api/names/seed", post(http_names_seed))
        .route("/api/cards", get(http_cards))
        .route("/api/analyze", get(http_analyze))
        .route("/api/scan", post(http_scan))
        .route("/api/batch", post(http_batch))
        .route("/api/log", get(http_log))
        .route("/api/log/stats", get(http_log_stats))
        .route("/api/collection", get(http_collection))
        .route("/api/collection/update", post(http_collection_update))
        .route("/api/collection", delete(http_collection_remove))
        .route("/api/config", get(http_config))
        .route("/api/config/set", post(http_config_set))
        .route("/api/diagnostics", get(http_diagnostics))
        .route("/api/regression", get(http_regression))
        .route("/api/provenance", get(http_provenance))
        .route("/api/export", get(http_export))
        .route("/api/import", post(http_import))
        .fallback(http_fallback)
        .with_state(state)
}

async fn serve(addr: String, conn: Connection, data_dir: PathBuf, config: Config) -> Result<()> {
    let state = AppState {
        db: Arc::new(Mutex::new(conn)),
        data_dir: Arc::new(data_dir),
        config: Arc::new(config),
    };
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .with_context(|| format!("bind {addr}"))?;
    eprintln!("{PORT_ID} listening on http://{addr}");
    axum::serve(listener, build_router(state)).await?;
    Ok(())
}
