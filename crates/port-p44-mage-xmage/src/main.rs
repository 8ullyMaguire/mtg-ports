//! P44 — clean-room Mage/XMage reference-oracle harness binary.

use anyhow::{anyhow, Context, Result};
use axum::extract::{Path as AxPath, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use port_core::{health_payload, open_db, record_provenance, resolve_data_dir, sha256_hex};
use port_p44_mage_xmage::{
    compare_snapshots, fixture_hashes, parse_snapshot, SnapshotKind, ATTRIBUTION, ENGINE_SCHEMA,
    FIXTURE_CONTRACTS, MIGRATION_SQL, ORACLE_SCHEMA, PORT_ID, SURFACES,
};
use rusqlite::{params, Connection, OptionalExtension};
use rust_embed::RustEmbed;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const ROUTE_COUNT: usize = 16;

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
    name = "port-p44-mage-xmage",
    version,
    about = "Local clean-room Mage/XMage reference-oracle harness (reference/test oracle only)"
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
        #[arg(long, default_value = "127.0.0.1:18144")]
        addr: String,
    },
    Status,
    Fixtures,
    OracleImport {
        file: PathBuf,
        #[arg(long)]
        source: Option<String>,
    },
    OracleList,
    OracleShow { id: i64 },
    EngineImport {
        file: PathBuf,
        #[arg(long)]
        source: Option<String>,
    },
    EngineList,
    EngineShow { id: i64 },
    Compare {
        #[arg(long)]
        oracle: i64,
        #[arg(long)]
        engine: i64,
        #[arg(long)]
        surface: Option<String>,
    },
    Comparisons,
    Provenance,
    Import { file: PathBuf },
    Export { file: PathBuf },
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
    seed_if_needed(&conn, &data_dir)?;

    let mut global_import: Option<Value> = None;
    if let Some(path) = &cli.import {
        let raw = read_text(path)?;
        let source = format!("file:{}", path.display());
        let summary = import_state(&conn, &data_dir, &raw, &source)?;
        global_import = Some(summary);
        eprintln!("imported state {}", path.display());
    }
    let mut global_export: Option<Value> = None;
    if let Some(path) = &cli.export {
        let doc = export_state(&conn)?;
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
        print_json(&status_value(&conn)?);
        return Ok(());
    }

    match command.unwrap() {
        Command::Serve { addr } => {
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(serve(addr, conn, data_dir))?;
            Ok(())
        }
        Command::Status => {
            print_json(&status_value(&conn)?);
            Ok(())
        }
        Command::Fixtures => {
            let contract: Value = serde_json::from_str(FIXTURE_CONTRACTS)
                .map_err(|e| anyhow!("internal: embedded contracts JSON invalid: {e}"))?;
            let hashes: Vec<Value> = fixture_hashes()
                .iter()
                .map(|(name, sha, bytes)| json!({"name": name, "sha256": sha, "bytes": bytes}))
                .collect();
            print_json(&json!({
                "contracts": contract,
                "fixture_hashes": hashes,
                "data_policy": "fixtures only; no invented data"
            }));
            Ok(())
        }
        Command::OracleImport { file, source } => {
            let raw = read_text(&file)?;
            let source = source.unwrap_or_else(|| format!("file:{}", file.display()));
            print_json(&insert_snapshot(
                &conn,
                &data_dir,
                SnapshotKind::Oracle,
                &raw,
                &source,
            )?);
            Ok(())
        }
        Command::OracleList => {
            print_json(&snapshots_value(&conn, SnapshotKind::Oracle)?);
            Ok(())
        }
        Command::OracleShow { id } => {
            print_json(&snapshot_value(&conn, SnapshotKind::Oracle, id)?);
            Ok(())
        }
        Command::EngineImport { file, source } => {
            let raw = read_text(&file)?;
            let source = source.unwrap_or_else(|| format!("file:{}", file.display()));
            print_json(&insert_snapshot(
                &conn,
                &data_dir,
                SnapshotKind::Engine,
                &raw,
                &source,
            )?);
            Ok(())
        }
        Command::EngineList => {
            print_json(&snapshots_value(&conn, SnapshotKind::Engine)?);
            Ok(())
        }
        Command::EngineShow { id } => {
            print_json(&snapshot_value(&conn, SnapshotKind::Engine, id)?);
            Ok(())
        }
        Command::Compare {
            oracle,
            engine,
            surface,
        } => {
            print_json(&run_compare(
                &conn,
                oracle,
                engine,
                surface.as_deref(),
            )?);
            Ok(())
        }
        Command::Comparisons => {
            print_json(&comparisons_value(&conn)?);
            Ok(())
        }
        Command::Provenance => {
            print_json(&provenance_value(&data_dir)?);
            Ok(())
        }
        Command::Import { file } => {
            let raw = read_text(&file)?;
            let source = format!("file:{}", file.display());
            print_json(&import_state(&conn, &data_dir, &raw, &source)?);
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
    }
}

// ---------------------------------------------------------------------------
// Storage
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct SnapshotRow {
    id: i64,
    name: String,
    source: String,
    schema_version: String,
    sha256: String,
    case_count: i64,
    raw_json: String,
    imported_at: String,
}

fn snapshot_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SnapshotRow> {
    Ok(SnapshotRow {
        id: row.get(0)?,
        name: row.get(1)?,
        source: row.get(2)?,
        schema_version: row.get(3)?,
        sha256: row.get(4)?,
        case_count: row.get(5)?,
        raw_json: row.get(6)?,
        imported_at: row.get(7)?,
    })
}

const SNAPSHOT_COLS: &str =
    "id, name, source, schema_version, sha256, case_count, raw_json, imported_at";

fn snapshot_row_by_id(
    conn: &Connection,
    kind: SnapshotKind,
    id: i64,
) -> Result<Option<SnapshotRow>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {SNAPSHOT_COLS} FROM {} WHERE id = ?1",
                kind.table()
            ),
            [id],
            snapshot_from_row,
        )
        .optional()?)
}

fn snapshot_summary(kind: SnapshotKind, row: &SnapshotRow) -> Value {
    json!({
        "object": kind.object_name(),
        "id": row.id,
        "name": row.name,
        "source": row.source,
        "schema": row.schema_version,
        "sha256": row.sha256,
        "case_count": row.case_count,
        "raw_bytes": row.raw_json.len(),
        "imported_at": row.imported_at
    })
}

fn seed_if_needed(conn: &Connection, data_dir: &Path) -> Result<()> {
    let seeded: Option<String> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'contracts_seeded'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    if seeded.is_none() {
        let sha = sha256_hex(FIXTURE_CONTRACTS.as_bytes());
        record_provenance(
            data_dir,
            "embedded:fixtures/contracts.json",
            &sha,
            FIXTURE_CONTRACTS.len(),
        )?;
        conn.execute(
            "INSERT OR REPLACE INTO meta(key, value) VALUES ('contracts_seeded', ?1)",
            [&sha],
        )?;
    }
    Ok(())
}

fn insert_snapshot(
    conn: &Connection,
    data_dir: &Path,
    kind: SnapshotKind,
    raw: &str,
    source: &str,
) -> Result<Value> {
    let snapshot = parse_snapshot(raw, kind).map_err(|e| anyhow!(e))?;
    let sha = sha256_hex(raw.as_bytes());
    let mut surfaces: BTreeMap<String, usize> = BTreeMap::new();
    for case in &snapshot.cases {
        *surfaces.entry(case.surface.clone()).or_insert(0) += 1;
    }
    conn.execute(
        &format!(
            "INSERT INTO {} (name, source, schema_version, sha256, case_count, raw_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            kind.table()
        ),
        params![
            snapshot.name,
            source,
            kind.schema(),
            sha,
            snapshot.cases.len() as i64,
            raw
        ],
    )?;
    let id = conn.last_insert_rowid();
    record_provenance(data_dir, source, &sha, raw.len())?;
    Ok(json!({
        "object": kind.object_name(),
        "imported": true,
        "id": id,
        "name": snapshot.name,
        "source": source,
        "schema": kind.schema(),
        "sha256": sha,
        "bytes": raw.len(),
        "case_count": snapshot.cases.len(),
        "surfaces": surfaces
    }))
}

fn snapshots_value(conn: &Connection, kind: SnapshotKind) -> Result<Value> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {SNAPSHOT_COLS} FROM {} ORDER BY id ASC",
        kind.table()
    ))?;
    let rows = stmt.query_map([], snapshot_from_row)?;
    let mut snapshots = Vec::new();
    for row in rows {
        snapshots.push(snapshot_summary(kind, &row?));
    }
    Ok(json!({
        "count": snapshots.len(),
        "snapshots": snapshots
    }))
}

fn snapshot_value(conn: &Connection, kind: SnapshotKind, id: i64) -> Result<Value> {
    let row = snapshot_row_by_id(conn, kind, id)?
        .ok_or_else(|| anyhow!("{}_not_found: no {} snapshot {id}", kind.label(), kind.label()))?;
    let snapshot = parse_snapshot(&row.raw_json, kind).map_err(|e| anyhow!(e))?;
    let cases: Vec<Value> = snapshot
        .cases
        .iter()
        .map(|case| {
            let mut obj = serde_json::Map::new();
            obj.insert("id".into(), json!(case.id));
            obj.insert("surface".into(), json!(case.surface));
            obj.insert(kind.value_key().into(), case.value.clone());
            if let Some(notes) = &case.notes {
                obj.insert("notes".into(), json!(notes));
            }
            Value::Object(obj)
        })
        .collect();
    let mut summary = snapshot_summary(kind, &row);
    if let Some(obj) = summary.as_object_mut() {
        obj.insert("cases".into(), Value::Array(cases));
    }
    Ok(summary)
}

fn run_compare(
    conn: &Connection,
    oracle_id: i64,
    engine_id: i64,
    surface: Option<&str>,
) -> Result<Value> {
    let oracle_row = snapshot_row_by_id(conn, SnapshotKind::Oracle, oracle_id)?
        .ok_or_else(|| anyhow!("oracle_not_found: no oracle snapshot {oracle_id}"))?;
    let engine_row = snapshot_row_by_id(conn, SnapshotKind::Engine, engine_id)?
        .ok_or_else(|| anyhow!("engine_not_found: no engine snapshot {engine_id}"))?;
    let oracle_doc =
        parse_snapshot(&oracle_row.raw_json, SnapshotKind::Oracle).map_err(|e| anyhow!(e))?;
    let engine_doc =
        parse_snapshot(&engine_row.raw_json, SnapshotKind::Engine).map_err(|e| anyhow!(e))?;
    let report = compare_snapshots(&oracle_doc, &engine_doc, surface).map_err(|e| anyhow!(e))?;
    let counts = &report.counts;
    let report_json = serde_json::to_string(&report)?;
    let surface_label = surface.unwrap_or("all");
    conn.execute(
        "INSERT INTO comparisons
           (oracle_id, engine_id, surface, verdict, total_count, match_count, mismatch_count, missing_count, extra_count, report_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            oracle_id,
            engine_id,
            surface_label,
            report.verdict,
            counts.total as i64,
            counts.match_count as i64,
            counts.mismatch_count as i64,
            counts.missing_engine_count as i64,
            counts.extra_engine_count as i64,
            report_json
        ],
    )?;
    let comparison_id = conn.last_insert_rowid();
    let report_value = serde_json::to_value(&report)?;
    Ok(json!({
        "object": "comparison",
        "id": comparison_id,
        "oracle": {
            "id": oracle_row.id,
            "name": oracle_row.name,
            "sha256": oracle_row.sha256
        },
        "engine": {
            "id": engine_row.id,
            "name": engine_row.name,
            "sha256": engine_row.sha256
        },
        "surface": surface_label,
        "verdict": report.verdict,
        "counts": report_value["counts"],
        "cases": report_value["cases"]
    }))
}

fn comparisons_value(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare(
        "SELECT id, oracle_id, engine_id, surface, verdict, total_count, match_count,
                mismatch_count, missing_count, extra_count, report_json, created_at
         FROM comparisons ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(json!({
            "object": "comparison",
            "id": row.get::<_, i64>(0)?,
            "oracle_id": row.get::<_, i64>(1)?,
            "engine_id": row.get::<_, i64>(2)?,
            "surface": row.get::<_, String>(3)?,
            "verdict": row.get::<_, String>(4)?,
            "total_count": row.get::<_, i64>(5)?,
            "match_count": row.get::<_, i64>(6)?,
            "mismatch_count": row.get::<_, i64>(7)?,
            "missing_count": row.get::<_, i64>(8)?,
            "extra_count": row.get::<_, i64>(9)?,
            "report": serde_json::from_str::<Value>(&row.get::<_, String>(10)?).unwrap_or(Value::Null),
            "created_at": row.get::<_, String>(11)?
        }))
    })?;
    let mut comparisons = Vec::new();
    for row in rows {
        comparisons.push(row?);
    }
    Ok(json!({
        "count": comparisons.len(),
        "comparisons": comparisons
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

fn count_table(conn: &Connection, table: &str) -> Result<i64> {
    Ok(conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))?)
}

fn status_value(conn: &Connection) -> Result<Value> {
    let hashes: Vec<Value> = fixture_hashes()
        .iter()
        .map(|(name, sha, bytes)| json!({"name": name, "sha256": sha, "bytes": bytes}))
        .collect();
    let contract: Value = serde_json::from_str(FIXTURE_CONTRACTS)
        .map_err(|e| anyhow!("internal: embedded contracts JSON invalid: {e}"))?;
    Ok(json!({
        "port": PORT_ID,
        "runtime": "rust-single-binary",
        "version": port_core::VERSION,
        "upstream": "magefree/mage (XMage)",
        "reference_only": true,
        "java_runtime": false,
        "attribution": ATTRIBUTION,
        "surfaces": SURFACES,
        "oracle_schema": ORACLE_SCHEMA,
        "engine_schema": ENGINE_SCHEMA,
        "routes": ROUTE_COUNT,
        "ui_assets": OwnAssets::iter().count(),
        "shared_ui_assets": port_ui::asset_count(),
        "counts": {
            "oracle_snapshots": count_table(conn, "oracle_snapshots")?,
            "engine_snapshots": count_table(conn, "engine_snapshots")?,
            "comparisons": count_table(conn, "comparisons")?
        },
        "blocked_rows": ["P44-03", "P44-05"],
        "blocked_inputs": contract.get("blocked_inputs").cloned().unwrap_or(json!([])),
        "fixture_hashes": hashes
    }))
}

fn export_state(conn: &Connection) -> Result<Value> {
    let mut oracle_stmt = conn.prepare(&format!(
        "SELECT {SNAPSHOT_COLS} FROM oracle_snapshots ORDER BY id ASC"
    ))?;
    let oracle_rows: Vec<SnapshotRow> = oracle_stmt
        .query_map([], snapshot_from_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut engine_stmt = conn.prepare(&format!(
        "SELECT {SNAPSHOT_COLS} FROM engine_snapshots ORDER BY id ASC"
    ))?;
    let engine_rows: Vec<SnapshotRow> = engine_stmt
        .query_map([], snapshot_from_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let oracle: Vec<Value> = oracle_rows
        .iter()
        .map(|r| {
            json!({
                "id": r.id,
                "name": r.name,
                "source": r.source,
                "schema": r.schema_version,
                "sha256": r.sha256,
                "case_count": r.case_count,
                "imported_at": r.imported_at,
                "raw_json": r.raw_json
            })
        })
        .collect();
    let engine: Vec<Value> = engine_rows
        .iter()
        .map(|r| {
            json!({
                "id": r.id,
                "name": r.name,
                "source": r.source,
                "schema": r.schema_version,
                "sha256": r.sha256,
                "case_count": r.case_count,
                "imported_at": r.imported_at,
                "raw_json": r.raw_json
            })
        })
        .collect();
    Ok(json!({
        "schema": "p44-state-v1",
        "port": PORT_ID,
        "attribution": ATTRIBUTION,
        "oracle_snapshots": oracle,
        "engine_snapshots": engine,
        "comparisons_derived": true,
        "comparison_count": count_table(conn, "comparisons")?
    }))
}

fn import_state(
    conn: &Connection,
    data_dir: &Path,
    raw: &str,
    source: &str,
) -> Result<Value> {
    let doc: Value =
        serde_json::from_str(raw).map_err(|e| anyhow!("bad_request: invalid state JSON: {e}"))?;
    let schema = doc
        .get("schema")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("bad_request: state missing string schema"))?;
    if schema != "p44-state-v1" {
        return Err(anyhow!(
            "bad_request: state schema must be p44-state-v1, got {schema}"
        ));
    }
    let oracle = doc
        .get("oracle_snapshots")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("bad_request: state missing array oracle_snapshots"))?;
    let engine = doc
        .get("engine_snapshots")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("bad_request: state missing array engine_snapshots"))?;
    let mut oracle_n = 0usize;
    for entry in oracle {
        let raw_json = entry
            .get("raw_json")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("bad_request: oracle_snapshots entry missing raw_json"))?;
        let original = entry.get("source").and_then(Value::as_str).unwrap_or("state");
        let label = format!("{source}:oracle:{original}");
        insert_snapshot(conn, data_dir, SnapshotKind::Oracle, raw_json, &label)?;
        oracle_n += 1;
    }
    let mut engine_n = 0usize;
    for entry in engine {
        let raw_json = entry
            .get("raw_json")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("bad_request: engine_snapshots entry missing raw_json"))?;
        let original = entry.get("source").and_then(Value::as_str).unwrap_or("state");
        let label = format!("{source}:engine:{original}");
        insert_snapshot(conn, data_dir, SnapshotKind::Engine, raw_json, &label)?;
        engine_n += 1;
    }
    Ok(json!({
        "object": "state_import",
        "imported": true,
        "schema": "p44-state-v1",
        "oracle_snapshots": oracle_n,
        "engine_snapshots": engine_n,
        "comparisons_ignored": doc.get("comparison_count").and_then(Value::as_u64).unwrap_or(0)
    }))
}

// ---------------------------------------------------------------------------
// HTTP
// ---------------------------------------------------------------------------

fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(http_healthz))
        .route("/api/status", get(http_status))
        .route("/api/fixtures", get(http_fixtures))
        .route("/api/oracle", get(http_oracle_list).post(http_oracle_import))
        .route("/api/oracle/{id}", get(http_oracle_show))
        .route("/api/engine", get(http_engine_list).post(http_engine_import))
        .route("/api/engine/{id}", get(http_engine_show))
        .route("/api/compare", post(http_compare))
        .route("/api/comparisons", get(http_comparisons))
        .route("/api/provenance", get(http_provenance))
        .route("/api/export", get(http_export))
        .route("/api/import", post(http_import))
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
    eprintln!("port-p44-mage-xmage listening on http://{addr}");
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

fn respond_json<F>(state: &AppState, f: F) -> Response
where
    F: FnOnce(&Connection) -> Result<Value>,
{
    match state.db.lock() {
        Ok(conn) => api_response(f(&conn)),
        Err(_) => error_response(anyhow!("internal: database lock poisoned")),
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

async fn http_healthz(State(state): State<AppState>) -> Json<Value> {
    let guard = state.db.lock().ok();
    let (oracle, engine, comparisons) = match guard {
        Some(conn) => (
            count_table(&conn, "oracle_snapshots").unwrap_or(0),
            count_table(&conn, "engine_snapshots").unwrap_or(0),
            count_table(&conn, "comparisons").unwrap_or(0),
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
            "reference_only": true,
            "oracle_snapshots": oracle,
            "engine_snapshots": engine,
            "comparisons": comparisons,
            "routes": ROUTE_COUNT,
            "ui_assets": OwnAssets::iter().count(),
            "shared_ui_assets": port_ui::asset_count(),
            "fixture_hashes": hashes
        }),
    ))
}

async fn http_status(State(state): State<AppState>) -> Response {
    respond_json(&state, |conn| status_value(conn))
}

async fn http_fixtures() -> Response {
    let contract: Result<Value> = serde_json::from_str(FIXTURE_CONTRACTS)
        .map_err(|e| anyhow!("internal: embedded contracts JSON invalid: {e}"))
        .map(|v: Value| {
            json!({
                "contracts": v,
                "fixture_hashes": fixture_hashes().iter().map(|(name, sha, bytes)| json!({"name": name, "sha256": sha, "bytes": bytes})).collect::<Vec<_>>()
            })
        });
    api_response(contract)
}

async fn http_oracle_list(State(state): State<AppState>) -> Response {
    respond_json(&state, |conn| snapshots_value(conn, SnapshotKind::Oracle))
}

async fn http_oracle_show(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    respond_json(&state, |conn| {
        snapshot_value(conn, SnapshotKind::Oracle, id)
    })
}

async fn http_oracle_import(State(state): State<AppState>, body: String) -> Response {
    let data_dir = state.data_dir.clone();
    respond_json(&state, |conn| {
        insert_snapshot(
            conn,
            &data_dir,
            SnapshotKind::Oracle,
            &body,
            "http:oracle",
        )
    })
}

async fn http_engine_list(State(state): State<AppState>) -> Response {
    respond_json(&state, |conn| snapshots_value(conn, SnapshotKind::Engine))
}

async fn http_engine_show(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    respond_json(&state, |conn| {
        snapshot_value(conn, SnapshotKind::Engine, id)
    })
}

async fn http_engine_import(State(state): State<AppState>, body: String) -> Response {
    let data_dir = state.data_dir.clone();
    respond_json(&state, |conn| {
        insert_snapshot(
            conn,
            &data_dir,
            SnapshotKind::Engine,
            &body,
            "http:engine",
        )
    })
}

async fn http_compare(State(state): State<AppState>, body: String) -> Response {
    let parsed: Result<Value> = (|| {
        let v: Value = serde_json::from_str(&body)
            .map_err(|e| anyhow!("bad_request: compare body invalid JSON: {e}"))?;
        Ok(v)
    })();
    let v = match parsed {
        Ok(v) => v,
        Err(e) => return error_response(e),
    };
    let oracle_id = match v.get("oracle_id").and_then(Value::as_i64) {
        Some(id) if id > 0 => id,
        _ => return error_response(anyhow!("bad_request: oracle_id must be a positive integer")),
    };
    let engine_id = match v.get("engine_id").and_then(Value::as_i64) {
        Some(id) if id > 0 => id,
        _ => return error_response(anyhow!("bad_request: engine_id must be a positive integer")),
    };
    let surface = match v.get("surface").and_then(Value::as_str) {
        Some(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        _ => None,
    };
    respond_json(&state, |conn| {
        run_compare(conn, oracle_id, engine_id, surface.as_deref())
    })
}

async fn http_comparisons(State(state): State<AppState>) -> Response {
    respond_json(&state, |conn| comparisons_value(conn))
}

async fn http_provenance(State(state): State<AppState>) -> Response {
    let data_dir = state.data_dir.clone();
    respond_json(&state, move |_| provenance_value(&data_dir))
}

async fn http_export(State(state): State<AppState>) -> Response {
    respond_json(&state, |conn| export_state(conn))
}

async fn http_import(State(state): State<AppState>, body: String) -> Response {
    let data_dir = state.data_dir.clone();
    respond_json(&state, |conn| {
        import_state(conn, &data_dir, &body, "http:import")
    })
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

async fn http_static(AxPath(path): AxPath<String>) -> Response {
    match OwnAssets::get(&path) {
        Some(asset) => body_text(
            StatusCode::OK,
            mime_for(&path),
            String::from_utf8_lossy(&asset.data).to_string(),
        ),
        None => error_response(anyhow!("not_found: no static asset {path}")),
    }
}

async fn http_shared_asset(AxPath(path): AxPath<String>) -> Response {
    match port_ui::get(&path) {
        Some((mime, bytes)) => {
            (StatusCode::OK, [(header::CONTENT_TYPE, mime)], bytes).into_response()
        }
        None => error_response(anyhow!("not_found: no shared asset {path}")),
    }
}

async fn http_ui_root() -> Response {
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
