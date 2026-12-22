//! P15 — GoldfishScrape parity port binary (CLI + HTTP + embedded UI).

use anyhow::{anyhow, Context, Result};
use axum::extract::{Path as AxPath, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use port_core::{health_payload, resolve_data_dir};
use port_p15_goldfishscrape::{
    fixture_hashes, parse_decklist, percent_decode, App, ImportDeckOpts, PORT_ID,
};
use rust_embed::RustEmbed;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

type Shared = Arc<Mutex<App>>;

#[derive(RustEmbed)]
#[folder = "assets/"]
struct OwnAssets;

#[derive(ClapParser)]
#[command(
    name = "port-p15-goldfishscrape",
    version,
    about = "Local clean-room GoldfishScrape parity port (deck, price and format pages from permitted fixtures; no live scraping)"
)]
struct Cli {
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    #[arg(long, global = true)]
    headless: bool,
    #[arg(long, global = true)]
    source: Option<String>,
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
        #[arg(long, default_value = "127.0.0.1:18115")]
        addr: String,
    },
    Status,
    Decks {
        #[arg(long)]
        format: Option<String>,
        #[arg(long)]
        archetype: Option<String>,
    },
    Deck {
        key: String,
    },
    Prices {
        #[arg(long)]
        q: Option<String>,
    },
    Price {
        card: String,
    },
    Formats,
    Format {
        code: String,
    },
    Sources,
    ParseDecklist {
        file: PathBuf,
    },
    ImportDecklist {
        file: PathBuf,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        author: Option<String>,
        #[arg(long)]
        format: Option<String>,
        #[arg(long)]
        archetype: Option<String>,
        #[arg(long)]
        event: Option<String>,
        #[arg(long)]
        date: Option<String>,
    },
    CleanDatabase {
        #[arg(long)]
        apply: bool,
    },
    Provenance,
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
    fs::read_to_string(path).with_context(|| format!("read {}", path.display()))
}

fn write_export(path: &Path, doc: &Value) -> Result<()> {
    fs::write(path, serde_json::to_string_pretty(doc)?)
        .with_context(|| format!("write {}", path.display()))
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    let data_dir = resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let mut app = App::open(&data_dir)?;

    if let Some(path) = &cli.import {
        let raw = read_text(path)?;
        let result = app.import_dataset(&raw, cli.source.as_deref())?;
        print_json(&result);
    }
    if let Some(path) = &cli.export {
        let doc = app.export_state()?;
        if path.as_os_str() == "-" {
            print_json(&doc);
        } else {
            write_export(path, &doc)?;
            print_json(&json!({
                "exported": true,
                "file": path.display().to_string(),
                "bytes": serde_json::to_string(&doc)?.len()
            }));
        }
    }

    let had_global_io = cli.import.is_some() || cli.export.is_some();
    let command = match cli.command {
        Some(c) => c,
        None if had_global_io => return Ok(()),
        None => Command::Serve {
            addr: "127.0.0.1:18115".into(),
        },
    };
    match command {
        Command::Serve { addr } => {
            let shared: Shared = Arc::new(Mutex::new(app));
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(async move {
                let router = build_router(shared);
                let listener = tokio::net::TcpListener::bind(&addr).await?;
                let bound = listener.local_addr()?;
                eprintln!("port-p15-goldfishscrape listening on http://{bound}");
                axum::serve(listener, router).await?;
                Ok::<(), anyhow::Error>(())
            })?;
        }
        Command::Status => print_json(&app.status_summary()?),
        Command::Decks { format, archetype } => {
            print_json(&app.list_decks_filtered(format.as_deref(), archetype.as_deref())?)
        }
        Command::Deck { key } => print_json(&app.deck_detail(&key)?),
        Command::Prices { q } => print_json(&app.prices_summary(q.as_deref())?),
        Command::Price { card } => print_json(&app.price_detail(&card)?),
        Command::Formats => print_json(&app.formats_summary()?),
        Command::Format { code } => print_json(&app.format_detail(&code)?),
        Command::Sources => print_json(&app.sources_summary()?),
        Command::ParseDecklist { file } => {
            let raw = read_text(&file)?;
            let parsed = parse_decklist(&raw)?;
            print_json(&serde_json::to_value(&parsed)?);
        }
        Command::ImportDecklist {
            file,
            name,
            author,
            format,
            archetype,
            event,
            date,
        } => {
            let raw = read_text(&file)?;
            let opts = ImportDeckOpts {
                name,
                author,
                format,
                archetype,
                event,
                date,
            };
            let result = app.import_decklist(&raw, cli.source.as_deref(), opts)?;
            print_json(&result);
        }
        Command::CleanDatabase { apply } => print_json(&app.clean_database(apply)?),
        Command::Provenance => print_json(&app.provenance()?),
        Command::Export { file } => {
            let doc = app.export_state()?;
            if file.as_os_str() == "-" {
                print_json(&doc);
            } else {
                write_export(&file, &doc)?;
                print_json(&json!({
                    "exported": true,
                    "file": file.display().to_string(),
                    "bytes": serde_json::to_string(&doc)?.len()
                }));
            }
        }
    }
    Ok(())
}

// ------------------------------------------------------------------- HTTP

fn build_router(state: Shared) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/api/status", get(api_status))
        .route("/api/decks", get(api_decks))
        .route("/api/decks/{key}", get(api_deck))
        .route("/api/prices", get(api_prices))
        .route("/api/prices/{name}", get(api_price))
        .route("/api/formats", get(api_formats))
        .route("/api/formats/{code}", get(api_format))
        .route("/api/sources", get(api_sources))
        .route("/api/parse-decklist", post(api_parse_decklist))
        .route("/api/import/decklist", post(api_import_decklist))
        .route("/api/import", post(api_import))
        .route("/api/clean-database", post(api_clean))
        .route("/api/provenance", get(api_provenance))
        .route("/api/export", get(api_export))
        .route("/static/{*path}", get(static_asset))
        .route("/assets/{*path}", get(shared_asset))
        .route("/", get(ui_root))
        .route("/{*path}", get(ui_path))
        .with_state(state)
}

fn error_response(err: anyhow::Error) -> Response {
    let msg = err.to_string();
    let code = msg.split(':').next().unwrap_or("error").trim().to_string();
    let status = match code.as_str() {
        "bad_request" | "bad_query" | "bad_decklist" | "source_required" | "unknown_source"
        | "bad_import" => StatusCode::BAD_REQUEST,
        "source_disabled" => StatusCode::FORBIDDEN,
        c if c.ends_with("_not_found") || c == "not_found" => StatusCode::NOT_FOUND,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    let body = json!({"error": code, "code": status.as_u16(), "detail": msg});
    (status, Json(body)).into_response()
}

fn api_response(result: Result<Value>) -> Response {
    match result {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err(e) => error_response(e),
    }
}

fn status_response(code: StatusCode, error: &str, detail: &str) -> Response {
    (code, Json(json!({"error": error, "code": code.as_u16(), "detail": detail}))).into_response()
}

fn lock_app(state: &Shared) -> Result<std::sync::MutexGuard<'_, App>> {
    state.lock().map_err(|_| anyhow!("lock_poisoned"))
}

fn parse_body(body: &str) -> Result<Value> {
    serde_json::from_str::<Value>(body).map_err(|e| anyhow!("bad_request: invalid JSON body: {e}"))
}

fn body_decklist_or_json(body: &str) -> Result<(String, Option<Value>)> {
    let trimmed = body.trim_start();
    if trimmed.starts_with('{') {
        let doc = parse_body(body)?;
        let decklist = doc
            .get("decklist")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("bad_request: decklist is required"))?
            .to_string();
        Ok((decklist, Some(doc)))
    } else {
        Ok((body.to_string(), None))
    }
}

async fn healthz(State(state): State<Shared>) -> Json<Value> {
    let extra = {
        let guard = lock_app(&state).ok();
        match guard {
            Some(app) => app
                .status_summary()
                .unwrap_or_else(|_| json!({"status": "degraded"})),
            None => json!({"status": "degraded"}),
        }
    };
    Json(health_payload(
        PORT_ID,
        json!({
            "summary": extra,
            "ui_assets": OwnAssets::iter().count(),
            "shared_ui_assets": port_ui::asset_count(),
            "fixture_hashes": fixture_hashes().iter().map(|(n, h, b)| json!({"name": n, "sha256": h, "bytes": b})).collect::<Vec<_>>(),
        }),
    ))
}

async fn api_status(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.status_summary()))
}

async fn api_decks(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        app.list_decks_filtered(
            query.get("format").map(String::as_str),
            query.get("archetype").map(String::as_str),
        )
    }))
}

async fn api_deck(State(state): State<Shared>, AxPath(key): AxPath<String>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.deck_detail(&percent_decode(&key))))
}

async fn api_prices(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response(
        lock_app(&state).and_then(|app| app.prices_summary(query.get("q").map(String::as_str))),
    )
}

async fn api_price(State(state): State<Shared>, AxPath(name): AxPath<String>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.price_detail(&percent_decode(&name))))
}

async fn api_formats(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.formats_summary()))
}

async fn api_format(State(state): State<Shared>, AxPath(code): AxPath<String>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.format_detail(&percent_decode(&code))))
}

async fn api_sources(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.sources_summary()))
}

async fn api_parse_decklist(State(_state): State<Shared>, body: String) -> Response {
    let result = (|| -> Result<Value> {
        let (text, _) = body_decklist_or_json(&body)?;
        let parsed = parse_decklist(&text)?;
        Ok(serde_json::to_value(parsed)?)
    })();
    api_response(result)
}

async fn api_import_decklist(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    body: String,
) -> Response {
    api_response(lock_app(&state).and_then(|mut app| {
        let (text, doc) = body_decklist_or_json(&body)?;
        let opts = match doc {
            Some(doc) => ImportDeckOpts {
                name: doc.get("name").and_then(|v| v.as_str()).map(str::to_string),
                author: doc.get("author").and_then(|v| v.as_str()).map(str::to_string),
                format: doc.get("format").and_then(|v| v.as_str()).map(str::to_string),
                archetype: doc
                    .get("archetype")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                event: doc.get("event").and_then(|v| v.as_str()).map(str::to_string),
                date: doc.get("date").and_then(|v| v.as_str()).map(str::to_string),
            },
            None => ImportDeckOpts::default(),
        };
        app.import_decklist(&text, query.get("source").map(String::as_str), opts)
    }))
}

async fn api_import(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    body: String,
) -> Response {
    api_response(lock_app(&state).and_then(|mut app| {
        app.import_dataset(&body, query.get("source").map(String::as_str))
    }))
}

async fn api_clean(State(state): State<Shared>, body: String) -> Response {
    api_response(lock_app(&state).and_then(|mut app| {
        let apply = if body.trim().is_empty() {
            false
        } else {
            let doc = parse_body(&body)?;
            doc.get("apply").and_then(|v| v.as_bool()).unwrap_or(false)
        };
        app.clean_database(apply)
    }))
}

async fn api_provenance(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.provenance()))
}

async fn api_export(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.export_state()))
}

fn mime_for(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "css" => "text/css; charset=utf-8",
        "js" => "application/javascript; charset=utf-8",
        "html" => "text/html; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

async fn static_asset(AxPath(path): AxPath<String>) -> Response {
    match OwnAssets::get(&path) {
        Some(asset) => (
            StatusCode::OK,
            [(axum::http::header::CONTENT_TYPE, mime_for(&path))],
            asset.data.into_owned(),
        )
            .into_response(),
        None => {
            status_response(StatusCode::NOT_FOUND, "not_found", &format!("asset {path} not found"))
        }
    }
}

async fn shared_asset(AxPath(path): AxPath<String>) -> Response {
    match port_ui::get(&path) {
        Some((mime, bytes)) => (
            StatusCode::OK,
            [(axum::http::header::CONTENT_TYPE, mime.as_str())],
            bytes,
        )
            .into_response(),
        None => {
            status_response(StatusCode::NOT_FOUND, "not_found", &format!("asset {path} not found"))
        }
    }
}

async fn ui_root(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    render_ui(&state, "/", &query)
}

async fn ui_path(
    State(state): State<Shared>,
    AxPath(path): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let full = format!("/{path}");
    render_ui(&state, &full, &query)
}

fn render_ui(state: &Shared, path: &str, query: &HashMap<String, String>) -> Response {
    match lock_app(state).and_then(|app| app.render_page(path, query)) {
        Ok(Some(html)) => (
            StatusCode::OK,
            [(axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8")],
            html,
        )
            .into_response(),
        Ok(None) => status_response(
            StatusCode::NOT_FOUND,
            "not_found",
            &format!("route {path} not found"),
        ),
        Err(e) => error_response(e),
    }
}
