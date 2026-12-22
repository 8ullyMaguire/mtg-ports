//! P33 — clean-room whatsinstandard Standard rotation calendar + API v6 port.

use anyhow::{anyhow, bail, Context, Result};
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use port_core::{health_payload, open_db, record_provenance, resolve_data_dir, sha256_hex};
use port_p33_whatsinstandard::{
    bans_for_sets, dropped_rounds, dropped_sets, fixture_hashes, parse_iso_ms, relevant_rounds,
    roundify, rotation_report, standard_sets, undropped_sets, unreleased_sets, InternalSnapshot,
    ATTRIBUTION, FIXTURE_INTERNAL, FIXTURE_SCHEMA, MIGRATION_SQL, PORT_ID,
};
use rusqlite::{params, Connection, OptionalExtension};
use rust_embed::RustEmbed;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const ROUTE_COUNT: usize = 19;

type Db = Arc<Mutex<Connection>>;

#[derive(RustEmbed)]
#[folder = "assets/"]
struct OwnAssets;

#[derive(Clone)]
struct AppState {
    db: Db,
    data_dir: Arc<PathBuf>,
}

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

#[derive(ClapParser)]
#[command(
    name = "port-p33-whatsinstandard",
    version,
    about = "Local clean-room What's in Standard rotation calendar + API v6 port"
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
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    Serve {
        #[arg(long, default_value = "127.0.0.1:18133")]
        addr: String,
    },
    Status,
    Standard,
    Schema,
    Sets {
        #[arg(long, default_value = "all")]
        status: String,
        #[arg(long)]
        now: Option<String>,
    },
    Rounds {
        #[arg(long)]
        now: Option<String>,
    },
    Bans {
        #[arg(long)]
        now: Option<String>,
    },
    Rotation {
        #[arg(long)]
        now: Option<String>,
    },
    Snapshot,
    Snapshots,
    Import {
        file: PathBuf,
        #[arg(long)]
        version: Option<String>,
        #[arg(long)]
        source: Option<String>,
    },
    Export {
        file: PathBuf,
    },
    ExportApi {
        #[arg(long)]
        out: Option<PathBuf>,
    },
    Provenance,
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

fn current_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn resolve_now(arg: &Option<String>) -> Result<i64> {
    match arg {
        None => Ok(current_ms()),
        Some(raw) => {
            let s = raw.trim();
            if s.is_empty() {
                return Ok(current_ms());
            }
            if s.chars().all(|c| c.is_ascii_digit()) {
                s.parse::<i64>()
                    .map_err(|_| anyhow!("bad_query: invalid --now timestamp: {s}"))
            } else {
                parse_iso_ms(s)
                    .ok_or_else(|| anyhow!("bad_query: invalid --now ISO timestamp: {s}"))
            }
        }
    }
}

fn read_text(path: &Path) -> Result<String> {
    if path.as_os_str() == "-" {
        use std::io::Read;
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s)?;
        Ok(s)
    } else {
        fs::read_to_string(path).with_context(|| format!("read {}", path.display()))
    }
}

fn write_text(path: &Path, text: &str) -> Result<()> {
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

fn run() -> Result<()> {
    let cli = Cli::parse();
    let data_dir = resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let conn = open_db(&data_dir, &[("0001_init", MIGRATION_SQL)])?;
    seed_if_empty(&conn, &data_dir)?;

    let mut global_import: Option<Value> = None;
    if let Some(path) = &cli.import {
        let raw = read_text(path)?;
        let source = format!("file:{}", path.display());
        let summary = import_any(&conn, &data_dir, &raw, &source)?;
        global_import = Some(summary);
        eprintln!("imported {}", path.display());
    }
    let mut global_export: Option<Value> = None;
    if let Some(path) = &cli.export {
        let snapshot = load_active_snapshot(&conn)?;
        let doc = export_state(&conn, &snapshot)?;
        let text = serde_json::to_string_pretty(&doc)?;
        write_text(path, &text)?;
        global_export = Some(json!({
            "exported": true,
            "file": path.display().to_string(),
            "bytes": text.len(),
            "sha256": sha256_hex(text.as_bytes())
        }));
        eprintln!("exported state to {}", path.display());
    }

    let command = cli.command;
    if command.is_none() {
        if let Some(v) = global_import {
            print_json(&v);
            return Ok(());
        }
        if let Some(v) = global_export {
            print_json(&v);
            return Ok(());
        }
        let snapshot = load_active_snapshot(&conn)?;
        print_json(&status_value(&conn, &snapshot)?);
        return Ok(());
    }

    match command.unwrap() {
        Command::Serve { addr } => {
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(serve(addr, conn, data_dir))?;
            Ok(())
        }
        Command::Status => {
            let snapshot = load_active_snapshot(&conn)?;
            print_json(&status_value(&conn, &snapshot)?);
            Ok(())
        }
        Command::Standard => {
            let snapshot = load_active_snapshot(&conn)?;
            print!("{}", snapshot.api_v6_string());
            Ok(())
        }
        Command::Schema => {
            print!("{FIXTURE_SCHEMA}");
            Ok(())
        }
        Command::Sets { status, now } => {
            let now_ms = resolve_now(&now)?;
            let snapshot = load_active_snapshot(&conn)?;
            print_json(&sets_value(&snapshot, &status, now_ms)?);
            Ok(())
        }
        Command::Rounds { now } => {
            let now_ms = resolve_now(&now)?;
            let snapshot = load_active_snapshot(&conn)?;
            print_json(&rounds_value(&snapshot, now_ms));
            Ok(())
        }
        Command::Bans { now } => {
            let now_ms = resolve_now(&now)?;
            let snapshot = load_active_snapshot(&conn)?;
            print_json(&bans_value(&snapshot, now_ms));
            Ok(())
        }
        Command::Rotation { now } => {
            let now_ms = resolve_now(&now)?;
            let snapshot = load_active_snapshot(&conn)?;
            print_json(&rotation_report(&snapshot, now_ms));
            Ok(())
        }
        Command::Snapshot => {
            let row = active_snapshot_row(&conn)?
                .ok_or_else(|| anyhow!("snapshot_not_found: no active snapshot"))?;
            print_json(&snapshot_summary(&row));
            Ok(())
        }
        Command::Snapshots => {
            print_json(&snapshots_value(&conn)?);
            Ok(())
        }
        Command::Import {
            file,
            version,
            source,
        } => {
            let raw = read_text(&file)?;
            let version = version.unwrap_or_else(|| {
                file.file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("imported-snapshot")
                    .to_string()
            });
            let source = source.unwrap_or_else(|| format!("file:{}", file.display()));
            print_json(&insert_snapshot(&conn, &data_dir, &raw, &version, &source)?);
            Ok(())
        }
        Command::Export { file } => {
            let snapshot = load_active_snapshot(&conn)?;
            let doc = export_state(&conn, &snapshot)?;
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
        Command::ExportApi { out } => {
            let snapshot = load_active_snapshot(&conn)?;
            let raw = snapshot.api_v6_string();
            match out {
                Some(path) => {
                    write_text(&path, &raw)?;
                    print_json(&json!({
                        "exported": true,
                        "file": path.display().to_string(),
                        "bytes": raw.len(),
                        "sha256": sha256_hex(raw.as_bytes())
                    }));
                }
                None => print!("{raw}"),
            }
            Ok(())
        }
        Command::Provenance => {
            print_json(&provenance_value(&data_dir)?);
            Ok(())
        }
    }
}

// ---------------------------------------------------------------------------
// Storage
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct SnapshotRow {
    id: i64,
    version: String,
    source: String,
    sha256: String,
    set_count: i64,
    ban_count: i64,
    raw_json: String,
    imported_at: String,
}

fn snapshot_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SnapshotRow> {
    Ok(SnapshotRow {
        id: row.get(0)?,
        version: row.get(1)?,
        source: row.get(2)?,
        sha256: row.get(3)?,
        set_count: row.get(4)?,
        ban_count: row.get(5)?,
        raw_json: row.get(6)?,
        imported_at: row.get(7)?,
    })
}

const SNAPSHOT_COLS: &str =
    "id, version, source, sha256, set_count, ban_count, raw_json, imported_at";

fn active_snapshot_row(conn: &Connection) -> Result<Option<SnapshotRow>> {
    Ok(conn
        .query_row(
            &format!("SELECT {SNAPSHOT_COLS} FROM snapshots ORDER BY id DESC LIMIT 1"),
            [],
            snapshot_from_row,
        )
        .optional()?)
}

fn snapshot_row_by_id(conn: &Connection, id: i64) -> Result<Option<SnapshotRow>> {
    Ok(conn
        .query_row(
            &format!("SELECT {SNAPSHOT_COLS} FROM snapshots WHERE id = ?1"),
            [id],
            snapshot_from_row,
        )
        .optional()?)
}

fn load_active_snapshot(conn: &Connection) -> Result<InternalSnapshot> {
    let row = active_snapshot_row(conn)?
        .ok_or_else(|| anyhow!("snapshot_not_found: no active snapshot"))?;
    port_p33_whatsinstandard::parse_snapshot_json(&row.raw_json)
        .map_err(|e| anyhow!("bad_snapshot: {e}"))
}

fn snapshot_summary(row: &SnapshotRow) -> Value {
    json!({
        "object": "snapshot",
        "id": row.id,
        "version": row.version,
        "source": row.source,
        "sha256": row.sha256,
        "set_count": row.set_count,
        "ban_count": row.ban_count,
        "raw_bytes": row.raw_json.len(),
        "imported_at": row.imported_at
    })
}

fn seed_if_empty(conn: &Connection, data_dir: &Path) -> Result<()> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM snapshots", [], |r| r.get(0))?;
    if count == 0 {
        let snapshot = InternalSnapshot::embedded().map_err(|e| anyhow!("bad_snapshot: {e}"))?;
        let sha = sha256_hex(FIXTURE_INTERNAL.as_bytes());
        conn.execute(
            "INSERT INTO snapshots (version, source, sha256, set_count, ban_count, raw_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                "embedded-fixture-1",
                "embedded:fixtures/internal.json",
                sha,
                snapshot.sets.len() as i64,
                snapshot.bans.len() as i64,
                FIXTURE_INTERNAL
            ],
        )?;
        record_provenance(
            data_dir,
            "embedded:fixtures/internal.json",
            &sha,
            FIXTURE_INTERNAL.len(),
        )?;
    }
    Ok(())
}

fn insert_snapshot(
    conn: &Connection,
    data_dir: &Path,
    raw: &str,
    version: &str,
    source: &str,
) -> Result<Value> {
    let snapshot = port_p33_whatsinstandard::parse_snapshot_json(raw)
        .map_err(|e| anyhow!("bad_snapshot: {e}"))?;
    let sha = sha256_hex(raw.as_bytes());
    conn.execute(
        "INSERT INTO snapshots (version, source, sha256, set_count, ban_count, raw_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            version,
            source,
            sha,
            snapshot.sets.len() as i64,
            snapshot.bans.len() as i64,
            raw
        ],
    )?;
    let id = conn.last_insert_rowid();
    record_provenance(data_dir, source, &sha, raw.len())?;
    Ok(json!({
        "object": "snapshot",
        "imported": true,
        "snapshot_id": id,
        "version": version,
        "source": source,
        "sets": snapshot.sets.len(),
        "bans": snapshot.bans.len(),
        "bytes": raw.len(),
        "sha256": sha,
        "active": true
    }))
}

fn snapshots_value(conn: &Connection) -> Result<Value> {
    let active_id = active_snapshot_row(conn)?.map(|s| s.id);
    let mut stmt = conn.prepare(&format!(
        "SELECT {SNAPSHOT_COLS} FROM snapshots ORDER BY id ASC"
    ))?;
    let rows = stmt.query_map([], snapshot_from_row)?;
    let mut snapshots = Vec::new();
    for row in rows {
        let row = row?;
        let mut v = snapshot_summary(&row);
        v["active"] = json!(active_id == Some(row.id));
        snapshots.push(v);
    }
    Ok(json!({
        "count": snapshots.len(),
        "active_id": active_id,
        "snapshots": snapshots
    }))
}

fn provenance_entries(data_dir: &Path) -> Result<Vec<Value>> {
    let path = data_dir.join("provenance.jsonl");
    let mut entries = Vec::new();
    if path.exists() {
        let raw = fs::read_to_string(&path)?;
        for line in raw.lines().filter(|l| !l.trim().is_empty()) {
            if let Ok(v) = serde_json::from_str::<Value>(line) {
                entries.push(v);
            }
        }
    }
    Ok(entries)
}

fn provenance_value(data_dir: &Path) -> Result<Value> {
    let entries = provenance_entries(data_dir)?;
    Ok(json!({
        "port": PORT_ID,
        "attribution": ATTRIBUTION,
        "count": entries.len(),
        "entries": entries
    }))
}

fn export_state(conn: &Connection, snapshot: &InternalSnapshot) -> Result<Value> {
    let active = active_snapshot_row(conn)?
        .ok_or_else(|| anyhow!("snapshot_not_found: no active snapshot"))?;
    let snapshots = snapshots_value(conn)?;
    Ok(json!({
        "schema": "port-p33-whatsinstandard.state.v1",
        "port": PORT_ID,
        "attribution": ATTRIBUTION,
        "active_snapshot": {
            "id": active.id,
            "version": active.version,
            "source": active.source,
            "sha256": active.sha256,
            "set_count": active.set_count,
            "ban_count": active.ban_count,
            "raw_json": active.raw_json
        },
        "counts": {
            "sets": snapshot.sets.len(),
            "bans": snapshot.bans.len()
        },
        "snapshots": snapshots["snapshots"]
    }))
}

fn import_state(conn: &Connection, data_dir: &Path, doc: &Value, source: &str) -> Result<Value> {
    let active = doc
        .get("active_snapshot")
        .ok_or_else(|| anyhow!("bad_request: state snapshot missing active_snapshot"))?;
    let raw = active
        .get("raw_json")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("bad_request: state snapshot missing active_snapshot.raw_json"))?;
    let version = active
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("state-import");
    let summary = insert_snapshot(conn, data_dir, raw, version, source)?;
    Ok(json!({
        "object": "state_import",
        "imported": true,
        "kind": "state-snapshot",
        "snapshot_id": summary["snapshot_id"],
        "version": version,
        "sets": summary["sets"],
        "bans": summary["bans"],
        "sha256": summary["sha256"],
        "source": source
    }))
}

fn import_any(conn: &Connection, data_dir: &Path, raw: &str, source: &str) -> Result<Value> {
    let trimmed = raw.trim();
    if trimmed.starts_with('{') {
        if let Ok(doc) = serde_json::from_str::<Value>(trimmed) {
            if doc.get("schema").and_then(|v| v.as_str())
                == Some("port-p33-whatsinstandard.state.v1")
            {
                return import_state(conn, data_dir, &doc, source);
            }
        }
    }
    insert_snapshot(conn, data_dir, raw, "imported-snapshot", source)
}

fn status_value(conn: &Connection, snapshot: &InternalSnapshot) -> Result<Value> {
    let snapshot_count: i64 =
        conn.query_row("SELECT COUNT(*) FROM snapshots", [], |r| r.get(0))?;
    let active = active_snapshot_row(conn)?;
    let hashes: Vec<Value> = fixture_hashes()
        .iter()
        .map(|(name, sha, bytes)| json!({"name": name, "sha256": sha, "bytes": bytes}))
        .collect();
    Ok(json!({
        "port": PORT_ID,
        "version": port_core::VERSION,
        "runtime": "rust-single-binary",
        "api": "/api/v6/standard.json",
        "api_schema_url": port_p33_whatsinstandard::API_SCHEMA_URL,
        "sets": snapshot.sets.len(),
        "bans": snapshot.bans.len(),
        "snapshots": snapshot_count,
        "active_snapshot": active.as_ref().map(snapshot_summary),
        "routes": ROUTE_COUNT,
        "attribution": ATTRIBUTION,
        "fixture_hashes": hashes,
        "ui_assets": OwnAssets::iter().count(),
        "shared_ui_assets": port_ui::asset_count()
    }))
}

// ---------------------------------------------------------------------------
// Derived views
// ---------------------------------------------------------------------------

fn sets_value(snapshot: &InternalSnapshot, status: &str, now_ms: i64) -> Result<Value> {
    let api = snapshot.api_v6();
    let sets = match status {
        "all" => api.sets.clone(),
        "standard" => standard_sets(&api.sets, now_ms),
        "dropped" => dropped_sets(&api.sets, now_ms),
        "unreleased" => unreleased_sets(&api.sets, now_ms),
        "undropped" => undropped_sets(&api.sets, now_ms),
        other => bail!(
            "bad_query: unknown status '{other}' (expected all, standard, dropped, unreleased, undropped)"
        ),
    };
    Ok(json!({
        "now": now_ms,
        "nowIso": port_p33_whatsinstandard::iso_from_ms(now_ms),
        "status": status,
        "count": sets.len(),
        "sets": sets
    }))
}

fn rounds_value(snapshot: &InternalSnapshot, now_ms: i64) -> Value {
    let api = snapshot.api_v6();
    let rounds = roundify(&api.sets);
    let relevant = relevant_rounds(&rounds, now_ms);
    let dropped = dropped_rounds(&rounds, now_ms);
    json!({
        "now": now_ms,
        "nowIso": port_p33_whatsinstandard::iso_from_ms(now_ms),
        "count": relevant.len(),
        "rounds": relevant.iter().map(|r| r.to_json(now_ms)).collect::<Vec<_>>(),
        "dropped_count": dropped.len(),
        "dropped": dropped.iter().map(|r| r.to_json(now_ms)).collect::<Vec<_>>(),
    })
}

fn bans_value(snapshot: &InternalSnapshot, now_ms: i64) -> Value {
    let api = snapshot.api_v6();
    let undropped = undropped_sets(&api.sets, now_ms);
    let current = bans_for_sets(&undropped, &api.bans);
    json!({
        "now": now_ms,
        "nowIso": port_p33_whatsinstandard::iso_from_ms(now_ms),
        "count": current.len(),
        "total_bans": api.bans.len(),
        "bans": current
    })
}

// ---------------------------------------------------------------------------
// HTTP
// ---------------------------------------------------------------------------

fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(http_healthz))
        .route("/api/v6/standard.json", get(http_standard))
        .route("/api/v6/schema.json", get(http_schema))
        .route("/api/status", get(http_status))
        .route("/api/sets", get(http_sets))
        .route("/api/rounds", get(http_rounds))
        .route("/api/bans", get(http_bans))
        .route("/api/rotation", get(http_rotation))
        .route("/api/snapshot", get(http_snapshot))
        .route("/api/snapshots", get(http_snapshots))
        .route("/api/snapshots/{id}", get(http_snapshot_by_id))
        .route("/api/provenance", get(http_provenance))
        .route("/api/export", get(http_export))
        .route("/api/import", post(http_import))
        .route("/api/export-api", get(http_export_api))
        .route("/static/{*path}", get(http_static))
        .route("/assets/{*path}", get(http_shared_asset))
        .route("/about", get(http_ui_root))
        .route("/", get(http_ui_root))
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
    eprintln!("port-p33-whatsinstandard listening on http://{addr}");
    axum::serve(listener, build_router(state)).await?;
    Ok(())
}

fn error_json(code: u16, error: &str, detail: &str) -> Value {
    json!({"error": error, "code": code, "detail": detail})
}

fn json_status(status: StatusCode, body: Value) -> Response {
    (status, Json(body)).into_response()
}

fn error_response(err: anyhow::Error) -> Response {
    let msg = format!("{err:#}");
    let code = msg.split(':').next().unwrap_or("error").trim().to_string();
    let status = match code.as_str() {
        "bad_request" | "bad_query" | "bad_snapshot" => StatusCode::BAD_REQUEST,
        c if c.ends_with("_not_found") || c == "not_found" => StatusCode::NOT_FOUND,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    json_status(status, error_json(status.as_u16(), &code, &msg))
}

fn api_response(result: Result<Value>) -> Response {
    match result {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err(e) => error_response(e),
    }
}

fn body_text(status: StatusCode, content_type: &str, body: String) -> Response {
    (status, [(header::CONTENT_TYPE, content_type.to_string())], body).into_response()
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

async fn http_healthz(State(state): State<AppState>) -> Json<Value> {
    let guard = state.db.lock().ok();
    let (sets, bans, snapshots) = match guard {
        Some(conn) => (
            conn.query_row("SELECT COALESCE(set_count, 0) FROM snapshots ORDER BY id DESC LIMIT 1", [], |r| r.get::<_, i64>(0)).unwrap_or(0),
            conn.query_row("SELECT COALESCE(ban_count, 0) FROM snapshots ORDER BY id DESC LIMIT 1", [], |r| r.get::<_, i64>(0)).unwrap_or(0),
            conn.query_row("SELECT COUNT(*) FROM snapshots", [], |r| r.get::<_, i64>(0)).unwrap_or(0),
        ),
        None => (0, 0, 0),
    };
    let hashes: Vec<Value> = fixture_hashes()
        .iter()
        .map(|(name, sha, bytes)| json!({"name": name, "sha256": sha, "bytes": bytes}))
        .collect();
    Json(health_payload(
        PORT_ID,
        json!({
            "sets": sets,
            "bans": bans,
            "snapshots": snapshots,
            "routes": ROUTE_COUNT,
            "ui_assets": OwnAssets::iter().count(),
            "shared_ui_assets": port_ui::asset_count(),
            "fixture_hashes": hashes
        }),
    ))
}

async fn http_standard(State(state): State<AppState>) -> Response {
    match (|| -> Result<String> {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let snapshot = load_active_snapshot(&conn)?;
        Ok(snapshot.api_v6_string())
    })() {
        Ok(body) => body_text(StatusCode::OK, "application/json; charset=utf-8", body),
        Err(e) => error_response(e),
    }
}

async fn http_schema() -> Response {
    body_text(
        StatusCode::OK,
        "application/json; charset=utf-8",
        FIXTURE_SCHEMA.to_string(),
    )
}

async fn http_status(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let snapshot = load_active_snapshot(&conn)?;
        status_value(&conn, &snapshot)
    })())
}

fn query_now(query: &HashMap<String, String>) -> Result<i64> {
    let raw = query.get("now").cloned();
    resolve_now(&raw)
}

async fn http_sets(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response((|| {
        let now_ms = query_now(&query)?;
        let status = query
            .get("status")
            .cloned()
            .unwrap_or_else(|| "all".to_string());
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let snapshot = load_active_snapshot(&conn)?;
        sets_value(&snapshot, &status, now_ms)
    })())
}

async fn http_rounds(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response((|| {
        let now_ms = query_now(&query)?;
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let snapshot = load_active_snapshot(&conn)?;
        Ok(rounds_value(&snapshot, now_ms))
    })())
}

async fn http_bans(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response((|| {
        let now_ms = query_now(&query)?;
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let snapshot = load_active_snapshot(&conn)?;
        Ok(bans_value(&snapshot, now_ms))
    })())
}

async fn http_rotation(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response((|| {
        let now_ms = query_now(&query)?;
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let snapshot = load_active_snapshot(&conn)?;
        Ok(rotation_report(&snapshot, now_ms))
    })())
}

async fn http_snapshot(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let row = active_snapshot_row(&conn)?
            .ok_or_else(|| anyhow!("snapshot_not_found: no active snapshot"))?;
        Ok(snapshot_summary(&row))
    })())
}

async fn http_snapshots(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        snapshots_value(&conn)
    })())
}

async fn http_snapshot_by_id(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let row = snapshot_row_by_id(&conn, id)?
            .ok_or_else(|| anyhow!("snapshot_not_found: no snapshot {id}"))?;
        let active_id = active_snapshot_row(&conn)?.map(|s| s.id);
        let mut value = snapshot_summary(&row);
        value["active"] = json!(active_id == Some(id));
        Ok(value)
    })())
}

async fn http_provenance(State(state): State<AppState>) -> Response {
    api_response(provenance_value(&state.data_dir))
}

async fn http_export(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let snapshot = load_active_snapshot(&conn)?;
        export_state(&conn, &snapshot)
    })())
}

async fn http_export_api(State(state): State<AppState>) -> Response {
    match (|| -> Result<String> {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let snapshot = load_active_snapshot(&conn)?;
        Ok(snapshot.api_v6_string())
    })() {
        Ok(body) => body_text(StatusCode::OK, "application/json; charset=utf-8", body),
        Err(e) => error_response(e),
    }
}

async fn http_import(State(state): State<AppState>, body: String) -> Response {
    let result: Result<Value> = (|| {
        let trimmed = body.trim();
        let doc: Value = serde_json::from_str(trimmed)
            .map_err(|e| anyhow!("bad_request: invalid JSON body: {e}"))?;
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        if doc.get("schema").and_then(|v| v.as_str()) == Some("port-p33-whatsinstandard.state.v1")
        {
            import_state(&conn, &state.data_dir, &doc, "http:import")
        } else if doc.get("sets").is_some() && doc.get("bans").is_some() {
            insert_snapshot(
                &conn,
                &state.data_dir,
                &body,
                "http-snapshot",
                "http:import",
            )
        } else {
            bail!("bad_request: expected snapshot ({{sets,bans}}) or port-p33-whatsinstandard.state.v1 document")
        }
    })();
    api_response(result)
}

async fn http_static(State(_state): State<AppState>, AxPath(path): AxPath<String>) -> Response {
    match OwnAssets::get(&path) {
        Some(asset) => body_text(
            StatusCode::OK,
            mime_for(&path),
            String::from_utf8_lossy(&asset.data).to_string(),
        ),
        None => error_response(anyhow!("not_found: no static asset {path}")),
    }
}

async fn http_shared_asset(
    State(_state): State<AppState>,
    AxPath(path): AxPath<String>,
) -> Response {
    match port_ui::get(&path) {
        Some((mime, bytes)) => {
            (StatusCode::OK, [(header::CONTENT_TYPE, mime)], bytes).into_response()
        }
        None => error_response(anyhow!("not_found: no shared asset {path}")),
    }
}

async fn http_ui_root(State(_state): State<AppState>) -> Response {
    match OwnAssets::get("index.html") {
        Some(asset) => body_text(
            StatusCode::OK,
            "text/html; charset=utf-8",
            String::from_utf8_lossy(&asset.data).to_string(),
        ),
        None => error_response(anyhow!("not_found: missing embedded UI")),
    }
}

async fn http_fallback() -> Response {
    json_status(
        StatusCode::NOT_FOUND,
        error_json(404, "not_found", "no route matches this path"),
    )
}
