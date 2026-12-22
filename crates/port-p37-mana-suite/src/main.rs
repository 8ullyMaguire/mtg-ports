//! CLI + HTTP surface for P37 — combined clean-room mana suite port.
//!
//! Subcommands mirror the combined inventories: symbol metadata/docs, generated
//! CSS, clean-room SVG glyphs, `<Mana>`-compatible rendering, mana-cost parsing
//! and rendering, storage snapshots/provenance, and `serve` for HTTP/UI.

use anyhow::{anyhow, bail, Context, Result};
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use port_core::{health_payload, resolve_data_dir, sha256_hex};
use port_p37_mana_suite::{
    active_snapshot_row, categories_value, export_state, fixture_hashes, glyph_svg, import_any,
    load_active_catalog, mana_css, mtg_font_css, open_store, parse_cost, parse_loyalty,
    provenance_value, react_value, render_cost, render_mana, snapshot_row_by_id, snapshot_summary,
    snapshots_value, status_value, symbol_value, symbols_value, Catalog, ManaProps, PORT_ID,
};
use rusqlite::Connection;
use rust_embed::RustEmbed;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const ROUTE_COUNT: usize = 22;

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
    name = "port-p37-mana-suite",
    version,
    about = "Local clean-room combined mana + mtg-font + react-mana suite port"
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
        #[arg(long, default_value = "127.0.0.1:18137")]
        addr: String,
    },
    Status,
    Symbols {
        #[arg(long)]
        source: Option<String>,
        #[arg(long)]
        category: Option<String>,
        #[arg(long)]
        search: Option<String>,
        #[arg(long)]
        limit: Option<usize>,
    },
    Symbol {
        class: String,
        #[arg(long, default_value = "mana")]
        source: String,
    },
    Categories,
    React,
    Css {
        #[arg(long, default_value = "mana")]
        source: String,
    },
    Svg {
        #[arg(long, default_value = "mana")]
        source: String,
        class: String,
    },
    Render {
        #[arg(long)]
        symbol: String,
        #[arg(long, default_value = "")]
        size: String,
        #[arg(long)]
        cost: bool,
        #[arg(long)]
        shadow: bool,
        #[arg(long)]
        half: bool,
        #[arg(long)]
        fixed: bool,
        #[arg(long)]
        loyalty: Option<String>,
        #[arg(long = "class-name")]
        class_name: Option<String>,
    },
    ParseCost {
        cost: String,
    },
    RenderCost {
        cost: String,
    },
    Provenance,
    Snapshots,
    Snapshot {
        id: Option<i64>,
    },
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

fn css_for(catalog: &Catalog, source: &str) -> Result<String> {
    match source {
        "mana" => Ok(mana_css(catalog)),
        "mtg-font" => Ok(mtg_font_css(catalog)),
        other => bail!("bad_query: unknown css source '{other}' (expected mana or mtg-font)"),
    }
}

fn svg_for(catalog: &Catalog, source: &str, class: &str) -> Result<String> {
    let class = class.trim().trim_end_matches(".svg");
    let entry = catalog
        .find(source, class)
        .ok_or_else(|| anyhow!("symbol_not_found: no symbol {source}:{class}"))?;
    let _ = entry;
    if let Some(asset) = OwnAssets::get(&format!("glyphs/{source}/{class}.svg")) {
        return Ok(String::from_utf8_lossy(&asset.data).to_string());
    }
    glyph_svg(catalog, source, class)
        .ok_or_else(|| anyhow!("symbol_not_found: no symbol {source}:{class}"))
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    let data_dir = resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let conn = open_store(&data_dir)?;
    let ui_assets = OwnAssets::iter().count();

    let mut global_import: Option<Value> = None;
    if let Some(path) = &cli.import {
        let raw = read_text(path)?;
        let source = format!("file:{}", path.display());
        let summary = import_any(&conn, &data_dir, &raw, "imported-catalog", &source)?;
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
            "sha256": sha256_hex(text.as_bytes()),
            "counts": doc["counts"]
        }));
        eprintln!("exported catalog state to {}", path.display());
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
        print_json(&status_value(&conn, &data_dir, ui_assets, ROUTE_COUNT)?);
        return Ok(());
    }

    match command.unwrap() {
        Command::Serve { addr } => {
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(serve(addr, conn, data_dir))?;
            Ok(())
        }
        Command::Status => {
            print_json(&status_value(&conn, &data_dir, ui_assets, ROUTE_COUNT)?);
            Ok(())
        }
        Command::Symbols {
            source,
            category,
            search,
            limit,
        } => {
            print_json(&symbols_value(
                &conn,
                source.as_deref(),
                category.as_deref(),
                search.as_deref(),
                limit,
            )?);
            Ok(())
        }
        Command::Symbol { class, source } => {
            print_json(&symbol_value(&conn, &source, &class)?);
            Ok(())
        }
        Command::Categories => {
            print_json(&categories_value(&conn)?);
            Ok(())
        }
        Command::React => {
            print_json(&react_value(&conn)?);
            Ok(())
        }
        Command::Css { source } => {
            let (catalog, _) = load_active_catalog(&conn)?;
            print!("{}", css_for(&catalog, &source)?);
            Ok(())
        }
        Command::Svg { source, class } => {
            let (catalog, _) = load_active_catalog(&conn)?;
            print!("{}", svg_for(&catalog, &source, &class)?);
            Ok(())
        }
        Command::Render {
            symbol,
            size,
            cost,
            shadow,
            half,
            fixed,
            loyalty,
            class_name,
        } => {
            let (catalog, _) = load_active_catalog(&conn)?;
            let props = ManaProps {
                symbol,
                size,
                cost,
                shadow,
                half,
                fixed,
                loyalty: loyalty.as_deref().and_then(parse_loyalty),
                class_name,
            };
            print!("{}", render_mana(&props, &catalog));
            Ok(())
        }
        Command::ParseCost { cost } => {
            let (catalog, _) = load_active_catalog(&conn)?;
            let tokens = parse_cost(&cost, &catalog)?;
            print_json(&json!({
                "cost": cost,
                "count": tokens.len(),
                "tokens": tokens
            }));
            Ok(())
        }
        Command::RenderCost { cost } => {
            let (catalog, _) = load_active_catalog(&conn)?;
            print!("{}", render_cost(&cost, &catalog)?);
            Ok(())
        }
        Command::Provenance => {
            print_json(&provenance_value(&data_dir)?);
            Ok(())
        }
        Command::Snapshots => {
            print_json(&snapshots_value(&conn)?);
            Ok(())
        }
        Command::Snapshot { id } => {
            let row = match id {
                Some(id) => snapshot_row_by_id(&conn, id)?
                    .ok_or_else(|| anyhow!("snapshot_not_found: no snapshot {id}"))?,
                None => active_snapshot_row(&conn)?
                    .ok_or_else(|| anyhow!("snapshot_not_found: no active snapshot"))?,
            };
            let active_id = active_snapshot_row(&conn)?.map(|s| s.id);
            let mut value = snapshot_summary(&row);
            value["active"] = json!(active_id == Some(row.id));
            print_json(&value);
            Ok(())
        }
        Command::Import {
            file,
            version,
            source,
        } => {
            let raw = read_text(&file)?;
            let version = version.unwrap_or_else(|| "imported-catalog".to_string());
            let source = source.unwrap_or_else(|| format!("file:{}", file.display()));
            print_json(&import_any(&conn, &data_dir, &raw, &version, &source)?);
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
                "sha256": sha256_hex(text.as_bytes()),
                "counts": doc["counts"]
            }));
            Ok(())
        }
    }
}

// ---------------------------------------------------------------------------
// HTTP
// ---------------------------------------------------------------------------

fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(http_healthz))
        .route("/api/status", get(http_status))
        .route("/api/symbols", get(http_symbols))
        .route("/api/symbols/{source}/{class}", get(http_symbol_source))
        .route("/api/symbols/{class}", get(http_symbol))
        .route("/api/categories", get(http_categories))
        .route("/api/react", get(http_react))
        .route("/api/css/mana.css", get(http_css_mana))
        .route("/api/css/mtg-font.css", get(http_css_mtg_font))
        .route("/api/render", get(http_render))
        .route("/api/cost", get(http_cost))
        .route("/api/parse-cost", get(http_parse_cost))
        .route("/api/provenance", get(http_provenance))
        .route("/api/export", get(http_export))
        .route("/api/import", post(http_import))
        .route("/api/snapshots", get(http_snapshots))
        .route("/api/snapshots/{id}", get(http_snapshot_by_id))
        .route("/svg/{source}/{class}", get(http_svg_source))
        .route("/svg/{class}", get(http_svg))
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
    eprintln!("port-p37-mana-suite listening on http://{addr}");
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
        "bad_request" | "bad_query" | "bad_catalog" | "bad_snapshot" => StatusCode::BAD_REQUEST,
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
    (
        status,
        [(header::CONTENT_TYPE, content_type.to_string())],
        body,
    )
        .into_response()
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
    let (mana, mtg, react, snapshots) = match guard {
        Some(conn) => (
            conn.query_row(
                "SELECT COUNT(*) FROM symbols WHERE source='mana'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0),
            conn.query_row(
                "SELECT COUNT(*) FROM symbols WHERE source='mtg-font'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0),
            conn.query_row("SELECT COUNT(*) FROM react_symbols", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap_or(0),
            conn.query_row("SELECT COUNT(*) FROM catalog_snapshots", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap_or(0),
        ),
        None => (0, 0, 0, 0),
    };
    let hashes: Vec<Value> = fixture_hashes()
        .iter()
        .map(|(name, sha, bytes)| json!({"name": name, "sha256": sha, "bytes": bytes}))
        .collect();
    Json(health_payload(
        PORT_ID,
        json!({
            "mana_symbols": mana,
            "mtg_font_symbols": mtg,
            "react_symbols": react,
            "snapshots": snapshots,
            "routes": ROUTE_COUNT,
            "ui_assets": OwnAssets::iter().count(),
            "shared_ui_assets": port_ui::asset_count(),
            "fixture_hashes": hashes
        }),
    ))
}

async fn http_status(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        status_value(
            &conn,
            &state.data_dir,
            OwnAssets::iter().count(),
            ROUTE_COUNT,
        )
    })())
}

fn query_bool(query: &HashMap<String, String>, key: &str) -> bool {
    match query.get(key) {
        None => false,
        Some(v) => {
            let v = v.trim().to_ascii_lowercase();
            !(v == "0" || v == "false" || v == "no" || v == "off")
        }
    }
}

async fn http_symbols(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response((|| {
        let source = query.get("source").map(String::as_str);
        let category = query.get("category").map(String::as_str);
        let search = query.get("search").map(String::as_str);
        let limit = match query.get("limit") {
            Some(raw) => Some(
                raw.trim()
                    .parse::<usize>()
                    .map_err(|_| anyhow!("bad_query: invalid limit '{raw}'"))?,
            ),
            None => None,
        };
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        symbols_value(&conn, source, category, search, limit)
    })())
}

async fn http_symbol(State(state): State<AppState>, AxPath(class): AxPath<String>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        match symbol_value(&conn, "mana", &class) {
            Ok(v) => Ok(v),
            Err(mana_err) => match symbol_value(&conn, "mtg-font", &class) {
                Ok(v) => Ok(v),
                Err(_) => Err(mana_err),
            },
        }
    })())
}

async fn http_symbol_source(
    State(state): State<AppState>,
    AxPath((source, class)): AxPath<(String, String)>,
) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        symbol_value(&conn, &source, &class)
    })())
}

async fn http_categories(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        categories_value(&conn)
    })())
}

async fn http_react(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        react_value(&conn)
    })())
}

async fn http_css_mana(State(state): State<AppState>) -> Response {
    let result: Result<String> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let (catalog, _) = load_active_catalog(&conn)?;
        Ok(mana_css(&catalog))
    })();
    match result {
        Ok(body) => body_text(StatusCode::OK, "text/css; charset=utf-8", body),
        Err(e) => error_response(e),
    }
}

async fn http_css_mtg_font(State(state): State<AppState>) -> Response {
    let result: Result<String> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let (catalog, _) = load_active_catalog(&conn)?;
        Ok(mtg_font_css(&catalog))
    })();
    match result {
        Ok(body) => body_text(StatusCode::OK, "text/css; charset=utf-8", body),
        Err(e) => error_response(e),
    }
}

fn props_from_query(query: &HashMap<String, String>) -> ManaProps {
    ManaProps {
        symbol: query.get("symbol").cloned().unwrap_or_default(),
        size: query.get("size").cloned().unwrap_or_default(),
        cost: query_bool(query, "cost"),
        shadow: query_bool(query, "shadow"),
        half: query_bool(query, "half"),
        fixed: query_bool(query, "fixed"),
        loyalty: query
            .get("loyalty")
            .and_then(|raw| parse_loyalty(raw)),
        class_name: query
            .get("className")
            .or_else(|| query.get("class_name"))
            .or_else(|| query.get("class"))
            .cloned(),
    }
}

async fn http_render(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let result: Result<String> = (|| {
        let props = props_from_query(&query);
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let (catalog, _) = load_active_catalog(&conn)?;
        Ok(render_mana(&props, &catalog))
    })();
    match result {
        Ok(body) => body_text(StatusCode::OK, "text/html; charset=utf-8", body),
        Err(e) => error_response(e),
    }
}

async fn http_cost(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let result: Result<String> = (|| {
        let cost = query.get("cost").map(String::as_str).unwrap_or("");
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let (catalog, _) = load_active_catalog(&conn)?;
        render_cost(cost, &catalog)
    })();
    match result {
        Ok(body) => body_text(StatusCode::OK, "text/html; charset=utf-8", body),
        Err(e) => error_response(e),
    }
}

async fn http_parse_cost(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response((|| {
        let cost = query.get("cost").map(String::as_str).unwrap_or("");
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let (catalog, _) = load_active_catalog(&conn)?;
        let tokens = parse_cost(cost, &catalog)?;
        Ok(json!({
            "cost": cost,
            "count": tokens.len(),
            "tokens": tokens
        }))
    })())
}

async fn http_provenance(State(state): State<AppState>) -> Response {
    api_response(provenance_value(&state.data_dir))
}

async fn http_export(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        export_state(&conn)
    })())
}

async fn http_import(State(state): State<AppState>, body: String) -> Response {
    api_response((|| {
        let trimmed = body.trim();
        if trimmed.is_empty() {
            bail!("bad_catalog: empty request body");
        }
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        import_any(
            &conn,
            &state.data_dir,
            trimmed,
            "http-import",
            "http:import",
        )
    })())
}

async fn http_snapshots(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        snapshots_value(&conn)
    })())
}

async fn http_snapshot_by_id(
    State(state): State<AppState>,
    AxPath(id): AxPath<i64>,
) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let row = snapshot_row_by_id(&conn, id)?
            .ok_or_else(|| anyhow!("snapshot_not_found: no snapshot {id}"))?;
        let active_id = active_snapshot_row(&conn)?.map(|s| s.id);
        let mut value = snapshot_summary(&row);
        value["active"] = json!(active_id == Some(row.id));
        Ok(value)
    })())
}

fn svg_response(state: &AppState, source: &str, class: &str) -> Response {
    let result: Result<String> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let (catalog, _) = load_active_catalog(&conn)?;
        svg_for(&catalog, source, class)
    })();
    match result {
        Ok(body) => body_text(StatusCode::OK, "image/svg+xml", body),
        Err(e) => error_response(e),
    }
}

async fn http_svg_source(
    State(state): State<AppState>,
    AxPath((source, class)): AxPath<(String, String)>,
) -> Response {
    svg_response(&state, &source, &class)
}

async fn http_svg(State(state): State<AppState>, AxPath(class): AxPath<String>) -> Response {
    svg_response(&state, "mana", &class)
}

async fn http_static(
    State(state): State<AppState>,
    AxPath(path): AxPath<String>,
) -> Response {
    if path == "mana.css" {
        return http_css_mana(State(state)).await;
    }
    if path == "mtg-font.css" {
        return http_css_mtg_font(State(state)).await;
    }
    match OwnAssets::get(&path) {
        Some(asset) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, mime_for(&path).to_string())],
            asset.data.to_vec(),
        )
            .into_response(),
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
