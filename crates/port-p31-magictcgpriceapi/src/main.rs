//! P31 — clean-room MagicTCGPriceAPI parity port binary.

use anyhow::{anyhow, Context, Result};
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, HeaderName, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Args as ClapArgs, Parser as ClapParser, Subcommand};
use port_core::{health_payload, open_db, record_provenance, resolve_data_dir, sha256_hex};
use port_p31_magictcgpriceapi::{
    fixture_hashes, legacy_cache_key, legacy_empty_payload, parse_price_book, require_cardname,
    LegacyEndpoint, Observation, ParsedBook, PriceIndex, QueryError, QuoteCache, ATTRIBUTION,
    CACHE_TTL_SECONDS, FIXTURE_PRICE_BOOK, MIGRATION_SQL, PORT_ID, PROVIDERS, STATE_SCHEMA,
};
use rusqlite::{params, Connection, OptionalExtension};
use rust_embed::RustEmbed;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const ROUTE_COUNT: usize = 21;

type Db = Arc<Mutex<Connection>>;

#[derive(RustEmbed)]
#[folder = "assets/"]
struct OwnAssets;

#[derive(Clone)]
struct AppState {
    db: Db,
    data_dir: Arc<PathBuf>,
    cache: Arc<Mutex<QuoteCache>>,
}

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

#[derive(ClapParser)]
#[command(
    name = "port-p31-magictcgpriceapi",
    version,
    about = "Local clean-room MagicTCGPriceAPI price quote port (CLI + HTTP + UI)"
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

#[derive(ClapArgs, Clone, Debug)]
struct QuoteArgs {
    #[arg(long)]
    cardname: String,
    #[arg(long)]
    cardset: Option<String>,
}

#[derive(Subcommand)]
enum Command {
    Serve {
        #[arg(long, default_value = "127.0.0.1:18131")]
        addr: String,
    },
    Status,
    Tcgplayer(QuoteArgs),
    Ebay(QuoteArgs),
    Cfb(QuoteArgs),
    ImageUrl(QuoteArgs),
    History(QuoteArgs),
    Cards {
        #[arg(long)]
        query: Option<String>,
    },
    Import {
        file: PathBuf,
        #[arg(long)]
        version: Option<String>,
        #[arg(long)]
        source: Option<String>,
    },
    ImportState {
        file: PathBuf,
        #[arg(long)]
        source: Option<String>,
    },
    Export {
        #[arg(long)]
        out: Option<PathBuf>,
    },
    ExportBook {
        #[arg(long)]
        out: Option<PathBuf>,
    },
    Snapshots,
    Snapshot {
        id: i64,
    },
    Provenance,
    SampleBook,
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
    let _ = cli.headless;
    let data_dir = resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let conn = open_db(&data_dir, &[("0001_init", MIGRATION_SQL)])?;
    seed_if_empty(&conn, &data_dir)?;

    let mut global_import: Option<Value> = None;
    if let Some(path) = &cli.import {
        let raw = read_text(path)?;
        let source = format!("file:{}", path.display());
        let summary =
            import_any(&conn, &data_dir, &raw, &source, None).map_err(|e| anyhow!("{e}"))?;
        global_import = Some(summary);
        eprintln!("imported {}", path.display());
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
        Command::Tcgplayer(args) => quote_cli(&conn, LegacyEndpoint::Tcgplayer, &args),
        Command::Ebay(args) => quote_cli(&conn, LegacyEndpoint::Ebay, &args),
        Command::Cfb(args) => quote_cli(&conn, LegacyEndpoint::Cfb, &args),
        Command::ImageUrl(args) => quote_cli(&conn, LegacyEndpoint::ImageUrl, &args),
        Command::History(args) => {
            let index = load_index(&conn)?;
            let cardset = args.cardset.unwrap_or_default();
            let value = index
                .history_value(&args.cardname, &cardset)
                .map_err(query_anyhow)?;
            print_json(&value);
            Ok(())
        }
        Command::Cards { query } => {
            let index = load_index(&conn)?;
            print_json(&index.cards_value(query.as_deref()));
            Ok(())
        }
        Command::Import {
            file,
            version,
            source,
        } => {
            let raw = read_text(&file)?;
            let src = source.unwrap_or_else(|| format!("file:{}", file.display()));
            let summary = import_any(&conn, &data_dir, &raw, &src, version.as_deref())
                .map_err(|e| anyhow!("{e}"))?;
            print_json(&summary);
            Ok(())
        }
        Command::ImportState { file, source } => {
            let raw = read_text(&file)?;
            let doc: Value = serde_json::from_str(&raw)
                .map_err(|e| anyhow!("bad_query: invalid JSON: {e}"))?;
            let src = source.unwrap_or_else(|| format!("cli:import-state:{}", file.display()));
            let summary =
                import_state(&conn, &data_dir, &doc, &src).map_err(|e| anyhow!("{e}"))?;
            print_json(&summary);
            Ok(())
        }
        Command::Export { out } => match out {
            Some(path) => {
                let doc = export_state(&conn)?;
                let text = serde_json::to_string_pretty(&doc)?;
                write_text(&path, &text)?;
                print_json(&json!({
                    "exported": true,
                    "file": path.display().to_string(),
                    "bytes": text.len(),
                    "sha256": sha256_hex(text.as_bytes())
                }));
                Ok(())
            }
            None => {
                let doc = export_state(&conn)?;
                print_json(&doc);
                Ok(())
            }
        },
        Command::ExportBook { out } => {
            let raw = active_snapshot_raw(&conn)?;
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
        Command::Snapshots => {
            print_json(&snapshots_value(&conn)?);
            Ok(())
        }
        Command::Snapshot { id } => {
            let snapshot = snapshot_by_id(&conn, id)?
                .ok_or_else(|| anyhow!("snapshot_not_found: no snapshot {id}"))?;
            print_json(&json!({
                "id": snapshot.id,
                "version": snapshot.version,
                "source": snapshot.source,
                "sha256": snapshot.sha256,
                "card_count": snapshot.card_count,
                "observation_count": snapshot.observation_count,
                "raw_bytes": snapshot.raw_json.len(),
                "imported_at": snapshot.imported_at,
                "active": is_active_snapshot(&conn, snapshot.id)?
            }));
            Ok(())
        }
        Command::Provenance => {
            print_json(&provenance_value(&data_dir)?);
            Ok(())
        }
        Command::SampleBook => {
            print!("{FIXTURE_PRICE_BOOK}");
            Ok(())
        }
    }
}

fn query_anyhow(err: QueryError) -> anyhow::Error {
    anyhow!("{}: {}", err.code, err.detail)
}

fn quote_cli(conn: &Connection, endpoint: LegacyEndpoint, args: &QuoteArgs) -> Result<()> {
    let index = load_index(conn)?;
    let cardset = args.cardset.clone().unwrap_or_default();
    let body = index
        .legacy_payload(endpoint, &args.cardname, &cardset)
        .map_err(query_anyhow)?;
    print!("{body}");
    Ok(())
}

// ---------------------------------------------------------------------------
// Storage
// ---------------------------------------------------------------------------

fn load_index(conn: &Connection) -> Result<PriceIndex> {
    let mut stmt = conn.prepare(
        "SELECT id, snapshot_id, card_name, card_name_lower, set_name, set_name_lower,
                set_code, set_code_lower, image_url, provider, observed_at,
                low_cents, mid_cents, high_cents, price_cents, currency
         FROM price_observations ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(Observation {
            id: row.get(0)?,
            snapshot_id: row.get(1)?,
            card_name: row.get(2)?,
            card_name_lower: row.get(3)?,
            set_name: row.get(4)?,
            set_name_lower: row.get(5)?,
            set_code: row.get(6)?,
            set_code_lower: row.get(7)?,
            image_url: row.get(8)?,
            provider: row.get(9)?,
            observed_at: row.get(10)?,
            low_cents: row.get(11)?,
            mid_cents: row.get(12)?,
            high_cents: row.get(13)?,
            price_cents: row.get(14)?,
            currency: row.get(15)?,
        })
    })?;
    let mut observations = Vec::new();
    for row in rows {
        observations.push(row?);
    }
    Ok(PriceIndex::new(observations))
}

fn seed_if_empty(conn: &Connection, data_dir: &Path) -> Result<()> {
    let count: i64 =
        conn.query_row("SELECT COUNT(*) FROM price_book_snapshots", [], |r| r.get(0))?;
    if count == 0 {
        let book = parse_price_book(FIXTURE_PRICE_BOOK)
            .map_err(|e| anyhow!("bad_fixture: {e}"))?;
        let version = book
            .version
            .clone()
            .unwrap_or_else(|| "embedded-fixture-1".to_string());
        insert_book_rows(
            conn,
            &book,
            FIXTURE_PRICE_BOOK,
            &version,
            "embedded:fixtures/price-book.json",
        )?;
        let sha = sha256_hex(FIXTURE_PRICE_BOOK.as_bytes());
        record_provenance(
            data_dir,
            "embedded:fixtures/price-book.json",
            &sha,
            FIXTURE_PRICE_BOOK.len(),
        )?;
    }
    Ok(())
}

fn insert_book_rows(
    conn: &Connection,
    book: &ParsedBook,
    raw: &str,
    version: &str,
    source: &str,
) -> Result<i64> {
    let observations = book.to_observations(0);
    let sha = sha256_hex(raw.as_bytes());
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO price_book_snapshots
         (version, source, sha256, card_count, observation_count, raw_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            version,
            source,
            sha,
            book.cards.len() as i64,
            observations.len() as i64,
            raw
        ],
    )?;
    let snapshot_id = tx.last_insert_rowid();
    for obs in &observations {
        tx.execute(
            "INSERT INTO price_observations
             (snapshot_id, card_name, card_name_lower, set_name, set_name_lower,
              set_code, set_code_lower, image_url, provider, observed_at,
              low_cents, mid_cents, high_cents, price_cents, currency)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            params![
                snapshot_id,
                obs.card_name,
                obs.card_name_lower,
                obs.set_name,
                obs.set_name_lower,
                obs.set_code,
                obs.set_code_lower,
                obs.image_url,
                obs.provider,
                obs.observed_at,
                obs.low_cents,
                obs.mid_cents,
                obs.high_cents,
                obs.price_cents,
                obs.currency
            ],
        )?;
    }
    tx.commit()?;
    Ok(snapshot_id)
}

fn insert_book(
    conn: &Connection,
    data_dir: &Path,
    raw: &str,
    version_override: Option<&str>,
    source: &str,
) -> std::result::Result<Value, String> {
    let book = parse_price_book(raw).map_err(|e| format!("bad_query: {e}"))?;
    let version = version_override
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| book.version.clone())
        .unwrap_or_else(|| "imported-book".to_string());
    let sha = sha256_hex(raw.as_bytes());
    let id = insert_book_rows(conn, &book, raw, &version, source).map_err(|e| e.to_string())?;
    record_provenance(data_dir, source, &sha, raw.len()).map_err(|e| e.to_string())?;
    Ok(json!({
        "object": "price_book_snapshot",
        "snapshot_id": id,
        "version": version,
        "source": source,
        "cards": book.cards.len(),
        "observations": book.observation_count(),
        "bytes": raw.len(),
        "sha256": sha,
        "active": true
    }))
}

fn import_state(
    conn: &Connection,
    data_dir: &Path,
    doc: &Value,
    source: &str,
) -> std::result::Result<Value, String> {
    if doc.get("schema").and_then(|v| v.as_str()) != Some(STATE_SCHEMA) {
        return Err(format!("bad_request: expected {STATE_SCHEMA} document"));
    }
    let active = doc
        .get("active_snapshot")
        .ok_or_else(|| "bad_request: state document is missing active_snapshot".to_string())?;
    let raw = active
        .get("raw_json")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "bad_query: state active_snapshot is missing raw_json".to_string())?;
    let version = active
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("state-import");
    let summary = insert_book(conn, data_dir, raw, Some(version), source)?;
    Ok(json!({
        "object": "state_import",
        "kind": "state-snapshot",
        "imported": true,
        "cards": summary["cards"],
        "observations": summary["observations"],
        "snapshot_id": summary["snapshot_id"],
        "version": version,
        "sha256": summary["sha256"],
        "source": source
    }))
}

fn import_any(
    conn: &Connection,
    data_dir: &Path,
    raw: &str,
    source: &str,
    version_override: Option<&str>,
) -> std::result::Result<Value, String> {
    let parsed: Value =
        serde_json::from_str(raw).map_err(|e| format!("bad_query: invalid JSON: {e}"))?;
    if let Some(schema) = parsed.get("schema").and_then(|v| v.as_str()) {
        if schema == STATE_SCHEMA {
            return import_state(conn, data_dir, &parsed, source);
        }
        return Err(format!("bad_query: unknown document schema '{schema}'"));
    }
    insert_book(conn, data_dir, raw, version_override, source)
}

#[derive(Clone, Debug)]
struct SnapshotRow {
    id: i64,
    version: String,
    source: String,
    sha256: String,
    card_count: i64,
    observation_count: i64,
    raw_json: String,
    imported_at: String,
}

fn snapshot_by_id(conn: &Connection, id: i64) -> Result<Option<SnapshotRow>> {
    Ok(conn
        .query_row(
            "SELECT id, version, source, sha256, card_count, observation_count, raw_json, imported_at
             FROM price_book_snapshots WHERE id = ?1",
            [id],
            |row| {
                Ok(SnapshotRow {
                    id: row.get(0)?,
                    version: row.get(1)?,
                    source: row.get(2)?,
                    sha256: row.get(3)?,
                    card_count: row.get(4)?,
                    observation_count: row.get(5)?,
                    raw_json: row.get(6)?,
                    imported_at: row.get(7)?,
                })
            },
        )
        .optional()?)
}

fn active_snapshot(conn: &Connection) -> Result<Option<SnapshotRow>> {
    Ok(conn
        .query_row(
            "SELECT id, version, source, sha256, card_count, observation_count, raw_json, imported_at
             FROM price_book_snapshots ORDER BY id DESC LIMIT 1",
            [],
            |row| {
                Ok(SnapshotRow {
                    id: row.get(0)?,
                    version: row.get(1)?,
                    source: row.get(2)?,
                    sha256: row.get(3)?,
                    card_count: row.get(4)?,
                    observation_count: row.get(5)?,
                    raw_json: row.get(6)?,
                    imported_at: row.get(7)?,
                })
            },
        )
        .optional()?)
}

fn is_active_snapshot(conn: &Connection, id: i64) -> Result<bool> {
    Ok(active_snapshot(conn)?.map(|s| s.id == id).unwrap_or(false))
}

fn active_snapshot_raw(conn: &Connection) -> Result<String> {
    active_snapshot(conn)?
        .map(|s| s.raw_json)
        .ok_or_else(|| anyhow!("not_found: no active price book snapshot"))
}

fn snapshots_value(conn: &Connection) -> Result<Value> {
    let active_id = active_snapshot(conn)?.map(|s| s.id);
    let mut stmt = conn.prepare(
        "SELECT id, version, source, sha256, card_count, observation_count, imported_at
         FROM price_book_snapshots ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(json!({
            "id": row.get::<_, i64>(0)?,
            "version": row.get::<_, String>(1)?,
            "source": row.get::<_, String>(2)?,
            "sha256": row.get::<_, String>(3)?,
            "card_count": row.get::<_, i64>(4)?,
            "observation_count": row.get::<_, i64>(5)?,
            "imported_at": row.get::<_, String>(6)?,
        }))
    })?;
    let mut snapshots = Vec::new();
    for row in rows {
        let mut value = row?;
        value["active"] = json!(active_id == value["id"].as_i64());
        snapshots.push(value);
    }
    Ok(json!({
        "object": "price_book_snapshot_list",
        "count": snapshots.len(),
        "active_id": active_id,
        "snapshots": snapshots
    }))
}

fn export_state(conn: &Connection) -> Result<Value> {
    let active = active_snapshot(conn)?
        .ok_or_else(|| anyhow!("not_found: no active price book snapshot"))?;
    let snaps = snapshots_value(conn)?;
    Ok(json!({
        "schema": STATE_SCHEMA,
        "port": PORT_ID,
        "active_snapshot": {
            "id": active.id,
            "version": active.version,
            "source": active.source,
            "sha256": active.sha256,
            "card_count": active.card_count,
            "observation_count": active.observation_count,
            "raw_json": active.raw_json
        },
        "snapshots": snaps["snapshots"],
        "attribution": ATTRIBUTION
    }))
}

fn provenance_value(data_dir: &Path) -> Result<Value> {
    let path = data_dir.join("provenance.jsonl");
    let mut entries = Vec::new();
    if let Ok(text) = fs::read_to_string(&path) {
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            if let Ok(value) = serde_json::from_str::<Value>(line) {
                entries.push(value);
            }
        }
    }
    Ok(json!({
        "object": "provenance",
        "path": "provenance.jsonl",
        "count": entries.len(),
        "entries": entries
    }))
}

fn status_value(conn: &Connection) -> Result<Value> {
    let count = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0);
    let cards = count(
        "SELECT COUNT(*) FROM (SELECT DISTINCT card_name_lower FROM price_observations)",
    );
    let printings = count(
        "SELECT COUNT(*) FROM (SELECT DISTINCT card_name_lower, set_name_lower, set_code_lower
         FROM price_observations)",
    );
    let observations = count("SELECT COUNT(*) FROM price_observations");
    let price_books = count("SELECT COUNT(*) FROM price_book_snapshots");
    let active = active_snapshot(conn)?.map(|s| {
        json!({
            "id": s.id,
            "version": s.version,
            "source": s.source,
            "sha256": s.sha256,
            "card_count": s.card_count,
            "observation_count": s.observation_count,
            "imported_at": s.imported_at
        })
    });
    let hashes: Vec<Value> = fixture_hashes()
        .iter()
        .map(|(name, sha, bytes)| json!({"name": name, "sha256": sha, "bytes": bytes}))
        .collect();
    Ok(json!({
        "port": PORT_ID,
        "version": port_core::VERSION,
        "runtime": "rust-single-binary",
        "cards": cards,
        "printings": printings,
        "observations": observations,
        "price_books": price_books,
        "active_snapshot": active,
        "providers": PROVIDERS,
        "endpoints": [
            "/",
            "/api/tcgplayer/price.json",
            "/api/ebay/price.json",
            "/api/cfb/price.json",
            "/api/images/imageurl.json",
            "/api/history/price.json"
        ],
        "routes": ROUTE_COUNT,
        "cache_ttl_seconds": CACHE_TTL_SECONDS,
        "attribution": ATTRIBUTION,
        "fixture_hashes": hashes,
        "ui_assets": OwnAssets::iter().count(),
        "shared_ui_assets": port_ui::asset_count()
    }))
}

// ---------------------------------------------------------------------------
// HTTP
// ---------------------------------------------------------------------------

fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/api/tcgplayer/price.json", get(http_tcgplayer))
        .route("/api/ebay/price.json", get(http_ebay))
        .route("/api/cfb/price.json", get(http_cfb))
        .route("/api/images/imageurl.json", get(http_image))
        .route("/api/history/price.json", get(http_history))
        .route("/api/status", get(http_status))
        .route("/api/cards", get(http_cards))
        .route("/api/snapshots", get(http_snapshots))
        .route("/api/snapshots/{id}", get(http_snapshot))
        .route("/api/provenance", get(http_provenance))
        .route("/api/export", get(http_export))
        .route("/api/export-book", get(http_export_book))
        .route("/api/import", post(http_import))
        .route("/api/sample-book", get(http_sample_book))
        .route("/healthz", get(http_healthz))
        .route("/", get(http_ui_root))
        .route("/ui", get(http_ui_root))
        .route("/ui/", get(http_ui_root))
        .route("/static/{*path}", get(http_static))
        .route("/assets/{*path}", get(http_shared_asset))
        .fallback(http_fallback)
        .with_state(state)
}

async fn serve(addr: String, conn: Connection, data_dir: PathBuf) -> Result<()> {
    let state = AppState {
        db: Arc::new(Mutex::new(conn)),
        data_dir: Arc::new(data_dir),
        cache: Arc::new(Mutex::new(QuoteCache::default())),
    };
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .with_context(|| format!("bind {addr}"))?;
    eprintln!("port-p31-magictcgpriceapi listening on http://{addr}");
    axum::serve(listener, build_router(state)).await?;
    Ok(())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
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
        "bad_request" | "bad_query" => StatusCode::BAD_REQUEST,
        c if c.ends_with("_not_found") || c == "not_found" => StatusCode::NOT_FOUND,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    json_status(status, error_json(status.as_u16(), &code, &msg))
}

fn query_error_response(err: QueryError) -> Response {
    let status = if err.code == "bad_query" {
        StatusCode::BAD_REQUEST
    } else {
        StatusCode::NOT_FOUND
    };
    json_status(status, error_json(status.as_u16(), err.code, &err.detail))
}

fn api_response(result: Result<Value>) -> Response {
    match result {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err(e) => error_response(e),
    }
}

fn legacy_body_response(body: String, cache_state: &'static str) -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::CACHE_CONTROL, "no-cache"),
            (HeaderName::from_static("x-cache"), cache_state),
            (HeaderName::from_static("x-cache-ttl"), "300"),
        ],
        body,
    )
        .into_response()
}

fn legacy_http(
    state: AppState,
    endpoint: LegacyEndpoint,
    params: HashMap<String, String>,
) -> Response {
    let cardname_raw = params.get("cardname").cloned().unwrap_or_default();
    let cardset = params
        .get("cardset")
        .or_else(|| params.get("setname"))
        .cloned()
        .unwrap_or_default();
    // Original App Engine routes answered a missing/blank cardname with HTTP
    // 200 and empty placeholder strings; keep that legacy shape (the CLI still
    // validates the argument, as it is a local extension).
    let cardname = cardname_raw.trim().to_string();
    let key = legacy_cache_key(endpoint, &cardname, &cardset);
    let now = now_ms();
    if let Ok(mut cache) = state.cache.lock() {
        if let Some(body) = cache.get(&key, now) {
            return legacy_body_response(body, "HIT");
        }
    }
    let result: Result<String> = (|| {
        if cardname.is_empty() {
            return Ok(legacy_empty_payload(endpoint).to_string());
        }
        let conn = state.db.lock().map_err(|_| anyhow!("internal_error: lock poisoned"))?;
        let index = load_index(&conn)?;
        index
            .legacy_payload(endpoint, &cardname, &cardset)
            .map_err(query_anyhow)
    })();
    match result {
        Ok(body) => {
            if let Ok(mut cache) = state.cache.lock() {
                cache.insert(&key, &body, now);
            }
            legacy_body_response(body, "MISS")
        }
        Err(e) => error_response(e),
    }
}


async fn http_tcgplayer(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    legacy_http(state, LegacyEndpoint::Tcgplayer, params)
}

async fn http_ebay(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    legacy_http(state, LegacyEndpoint::Ebay, params)
}

async fn http_cfb(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    legacy_http(state, LegacyEndpoint::Cfb, params)
}

async fn http_image(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    legacy_http(state, LegacyEndpoint::ImageUrl, params)
}

async fn http_history(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let cardname_raw = params.get("cardname").cloned().unwrap_or_default();
    let cardset = params
        .get("cardset")
        .or_else(|| params.get("setname"))
        .cloned()
        .unwrap_or_default();
    let cardname = match require_cardname(&cardname_raw) {
        Ok(name) => name,
        Err(e) => return query_error_response(e),
    };
    let result: std::result::Result<Value, QueryError> = (|| {
        let conn = match state.db.lock() {
            Ok(conn) => conn,
            Err(_) => return Err(QueryError::bad_query("database lock poisoned")),
        };
        let index = match load_index(&conn) {
            Ok(index) => index,
            Err(e) => return Err(QueryError::bad_query(e.to_string())),
        };
        index.history_value(&cardname, &cardset)
    })();
    match result {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err(e) => query_error_response(e),
    }
}

async fn http_cards(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let query = params
        .get("query")
        .or_else(|| params.get("q"))
        .cloned();
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("internal_error: lock poisoned"))?;
        let index = load_index(&conn)?;
        Ok(index.cards_value(query.as_deref()))
    })())
}

async fn http_status(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("internal_error: lock poisoned"))?;
        status_value(&conn)
    })())
}

async fn http_snapshots(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("internal_error: lock poisoned"))?;
        snapshots_value(&conn)
    })())
}

async fn http_snapshot(
    State(state): State<AppState>,
    AxPath(id): AxPath<i64>,
) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("internal_error: lock poisoned"))?;
        let snapshot = snapshot_by_id(&conn, id)?
            .ok_or_else(|| anyhow!("snapshot_not_found: no snapshot {id}"))?;
        Ok(json!({
            "id": snapshot.id,
            "version": snapshot.version,
            "source": snapshot.source,
            "sha256": snapshot.sha256,
            "card_count": snapshot.card_count,
            "observation_count": snapshot.observation_count,
            "raw_bytes": snapshot.raw_json.len(),
            "imported_at": snapshot.imported_at,
            "active": is_active_snapshot(&conn, snapshot.id)?
        }))
    })())
}

async fn http_provenance(State(state): State<AppState>) -> Response {
    api_response(provenance_value(&state.data_dir))
}

async fn http_export(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("internal_error: lock poisoned"))?;
        export_state(&conn)
    })())
}

async fn http_export_book(State(state): State<AppState>) -> Response {
    let result: Result<String> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("internal_error: lock poisoned"))?;
        active_snapshot_raw(&conn)
    })();
    match result {
        Ok(raw) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
            raw,
        )
            .into_response(),
        Err(e) => error_response(e),
    }
}

async fn http_import(State(state): State<AppState>, body: String) -> Response {
    let result: Result<Value> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("internal_error: lock poisoned"))?;
        import_any(&conn, &state.data_dir, &body, "http:import", None).map_err(|e| anyhow!("{e}"))
    })();
    if result.is_ok() {
        if let Ok(mut cache) = state.cache.lock() {
            cache.clear();
        }
    }
    api_response(result)
}

async fn http_sample_book() -> Json<Value> {
    Json(json!({
        "file": "price-book.json",
        "code": FIXTURE_PRICE_BOOK
    }))
}

async fn http_healthz(State(state): State<AppState>) -> Json<Value> {
    let (cards, printings, observations, price_books) = match state.db.lock() {
        Ok(conn) => {
            let count = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0);
            (
                count("SELECT COUNT(*) FROM (SELECT DISTINCT card_name_lower FROM price_observations)"),
                count("SELECT COUNT(*) FROM (SELECT DISTINCT card_name_lower, set_name_lower, set_code_lower FROM price_observations)"),
                count("SELECT COUNT(*) FROM price_observations"),
                count("SELECT COUNT(*) FROM price_book_snapshots"),
            )
        }
        Err(_) => (0, 0, 0, 0),
    };
    let (cache_entries, cache_hits, cache_misses) = state
        .cache
        .lock()
        .map(|c| c.stats())
        .unwrap_or((0, 0, 0));
    let hashes: Vec<Value> = fixture_hashes()
        .iter()
        .map(|(name, sha, bytes)| json!({"name": name, "sha256": sha, "bytes": bytes}))
        .collect();
    Json(health_payload(
        PORT_ID,
        json!({
            "cards": cards,
            "printings": printings,
            "observations": observations,
            "price_books": price_books,
            "routes": ROUTE_COUNT,
            "cache_ttl_seconds": CACHE_TTL_SECONDS,
            "cache": {"entries": cache_entries, "hits": cache_hits, "misses": cache_misses},
            "ui_assets": OwnAssets::iter().count(),
            "shared_ui_assets": port_ui::asset_count(),
            "attribution": ATTRIBUTION,
            "fixture_hashes": hashes
        }),
    ))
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
    let clean = path.trim_start_matches('/');
    match OwnAssets::get(clean) {
        Some(asset) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, mime_for(clean))],
            asset.data.into_owned(),
        )
            .into_response(),
        None => json_status(
            StatusCode::NOT_FOUND,
            error_json(404, "not_found", &format!("static asset not found: {clean}")),
        ),
    }
}

async fn http_shared_asset(AxPath(path): AxPath<String>) -> Response {
    match port_ui::get(&path) {
        Some((mime, bytes)) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, mime.as_str())],
            bytes,
        )
            .into_response(),
        None => json_status(
            StatusCode::NOT_FOUND,
            error_json(404, "not_found", &format!("shared asset not found: {path}")),
        ),
    }
}

async fn http_ui_root() -> Response {
    match OwnAssets::get("index.html") {
        Some(asset) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            asset.data.into_owned(),
        )
            .into_response(),
        None => json_status(
            StatusCode::INTERNAL_SERVER_ERROR,
            error_json(500, "internal_error", "embedded UI index missing"),
        ),
    }
}

async fn http_fallback() -> Response {
    json_status(
        StatusCode::NOT_FOUND,
        error_json(404, "not_found", "no such route"),
    )
}
