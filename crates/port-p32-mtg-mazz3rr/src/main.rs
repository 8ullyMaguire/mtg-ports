//! P32 — clean-room mtg-mazz3rr parity port binary (CLI + HTTP + embedded UI).

use anyhow::{anyhow, Context, Result};
use axum::extract::{Path as AxPath, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Args as ClapArgs, Parser as ClapParser, Subcommand};
use port_core::{health_payload, resolve_data_dir};
use port_p32_mtg_mazz3rr::{
    export_formats_json, parse_decklists_value, percent_decode, validate_source_name, App, DeckOpts,
    PORT_ID,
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
    name = "port-p32-mtg-mazz3rr",
    version,
    about = "Local clean-room mtg-mazz3rr deck importer/normaliser port (no scraping; explicit source modes)"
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

#[derive(ClapArgs, Clone, Debug, Default)]
struct MetaArgs {
    #[arg(long)]
    name: Option<String>,
    #[arg(long)]
    author: Option<String>,
    #[arg(long)]
    format: Option<String>,
    #[arg(long)]
    archetype: Option<String>,
    #[arg(long)]
    theme: Option<String>,
    #[arg(long)]
    url: Option<String>,
    #[arg(long)]
    date: Option<String>,
}

impl MetaArgs {
    fn into_opts(self) -> DeckOpts {
        DeckOpts {
            name: self.name,
            author: self.author,
            format: self.format,
            archetype: self.archetype,
            theme: self.theme,
            url: self.url,
            date: self.date,
        }
    }
}

#[derive(Subcommand)]
enum Command {
    Serve {
        #[arg(long, default_value = "127.0.0.1:18132")]
        addr: String,
    },
    Status,
    Sources,
    Cards {
        #[arg(long)]
        q: Option<String>,
    },
    Card {
        name: String,
        #[arg(long)]
        set: Option<String>,
        #[arg(long)]
        collector: Option<String>,
        #[arg(long)]
        oracle_id: Option<String>,
    },
    Snapshots,
    Snapshot {
        id: i64,
    },
    ImportCards {
        file: PathBuf,
        #[arg(long)]
        version: Option<String>,
    },
    ExportCards {
        #[arg(long)]
        out: Option<PathBuf>,
    },
    ParseDecklist {
        file: PathBuf,
    },
    Normalize {
        file: PathBuf,
        #[command(flatten)]
        meta: MetaArgs,
    },
    ImportDeck {
        file: PathBuf,
        #[command(flatten)]
        meta: MetaArgs,
    },
    Decks {
        #[arg(long)]
        format: Option<String>,
        #[arg(long)]
        archetype: Option<String>,
    },
    Deck {
        key: String,
    },
    ExportDeck {
        key: String,
        #[arg(long, default_value = "arena")]
        format: String,
        #[arg(long)]
        out: Option<PathBuf>,
        /// Write the export into this directory using its descriptive generated filename.
        #[arg(long)]
        out_dir: Option<PathBuf>,
    },
    Provenance,
    Export {
        file: PathBuf,
    },
    Import {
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

fn write_export(path: &Path, doc: &Value) -> Result<()> {
    if path.as_os_str() == "-" {
        print_json(doc);
    } else {
        write_text(path, &serde_json::to_string_pretty(doc)?)?;
    }
    Ok(())
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    let data_dir = resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let mut app = App::open(&data_dir)?;

    if let Some(path) = &cli.import {
        let raw = read_text(path)?;
        let result = app.import_auto(&raw, cli.source.as_deref(), Some(&path.display().to_string()))?;
        print_json(&result);
    }
    if let Some(path) = &cli.export {
        let doc = app.export_state()?;
        write_export(path, &doc)?;
        if path.as_os_str() != "-" {
            print_json(&json!({
                "exported": true,
                "file": path.display().to_string(),
                "bytes": serde_json::to_string_pretty(&doc)?.len(),
                "schema": "port-p32-mtg-mazz3rr.state.v1"
            }));
        }
    }

    let had_global_io = cli.import.is_some() || cli.export.is_some();
    let command = match cli.command {
        Some(c) => c,
        None if had_global_io => return Ok(()),
        None => Command::Serve {
            addr: "127.0.0.1:18132".into(),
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
                eprintln!("port-p32-mtg-mazz3rr listening on http://{bound}");
                axum::serve(listener, router).await?;
                Ok::<(), anyhow::Error>(())
            })?;
        }
        Command::Status => print_json(&app.status_summary()?),
        Command::Sources => print_json(&app.sources_summary()?),
        Command::Cards { q } => print_json(&app.cards_summary(q.as_deref())?),
        Command::Card {
            name,
            set,
            collector,
            oracle_id,
        } => print_json(&app.card_detail(
            &name,
            set.as_deref(),
            collector.as_deref(),
            oracle_id.as_deref(),
        )?),
        Command::Snapshots => print_json(&app.snapshots_summary()?),
        Command::Snapshot { id } => print_json(&app.snapshot_detail(id)?),
        Command::ImportCards { file, version } => {
            let raw = read_text(&file)?;
            print_json(&app.import_cards(&raw, cli.source.as_deref(), version.as_deref())?);
        }
        Command::ExportCards { out } => {
            print_json(&app.export_cards(out.as_deref())?)
        }
        Command::ParseDecklist { file } => {
            let raw = read_text(&file)?;
            print_json(&parse_decklists_value(&raw)?);
        }
        Command::Normalize { file, meta } => {
            let raw = read_text(&file)?;
            let source = match cli.source.as_deref() {
                Some(s) => validate_source_name(Some(s))?,
                None => "normalize-preview".to_string(),
            };
            print_json(&app.normalize_preview(&raw, &meta.into_opts(), &source)?);
        }
        Command::ImportDeck { file, meta } => {
            let raw = read_text(&file)?;
            print_json(&app.import_deck(&raw, cli.source.as_deref(), meta.into_opts())?);
        }
        Command::Decks { format, archetype } => print_json(&app.decks_summary(
            format.as_deref(),
            archetype.as_deref(),
        )?),
        Command::Deck { key } => print_json(&app.deck_detail(&key)?),
        Command::ExportDeck {
            key,
            format,
            out,
            out_dir,
        } => {
            let value = app.deck_export(&key, &format)?;
            let text = value["text"].as_str().unwrap_or("");
            if let Some(dir) = out_dir {
                if out.is_some() {
                    return Err(anyhow!("bad_query: use either --out or --out-dir, not both"));
                }
                fs::create_dir_all(&dir)
                    .with_context(|| format!("create {}", dir.display()))?;
                let filename = value["filename"]
                    .as_str()
                    .unwrap_or("deck.txt")
                    .to_string();
                let path = dir.join(&filename);
                write_text(&path, text)?;
                print_json(&json!({
                    "exported": true,
                    "file": path.display().to_string(),
                    "out_dir": dir.display().to_string(),
                    "filename": filename,
                    "key": key,
                    "format": value["format"],
                    "sha256": value["sha256"],
                    "bytes": value["bytes"],
                }));
            } else {
                match out {
                    Some(path) => {
                        write_text(&path, text)?;
                        print_json(&json!({
                            "exported": true,
                            "file": path.display().to_string(),
                            "filename": value["filename"],
                            "key": key,
                            "format": value["format"],
                            "sha256": value["sha256"],
                            "bytes": value["bytes"],
                        }));
                    }
                    None => print!("{text}"),
                }
            }
        }
        Command::Provenance => print_json(&app.provenance()?),
        Command::Export { file } => {
            let doc = app.export_state()?;
            write_export(&file, &doc)?;
            if file.as_os_str() != "-" {
                print_json(&json!({
                    "exported": true,
                    "file": file.display().to_string(),
                    "bytes": serde_json::to_string_pretty(&doc)?.len()
                }));
            }
        }
        Command::Import { file } => {
            let raw = read_text(&file)?;
            print_json(&app.import_auto(&raw, cli.source.as_deref(), Some(&file.display().to_string()))?);
        }
    }
    Ok(())
}

// ------------------------------------------------------------------- HTTP

fn build_router(state: Shared) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/api/status", get(api_status))
        .route("/api/sources", get(api_sources))
        .route("/api/cards", get(api_cards))
        .route("/api/cards/{name}", get(api_card))
        .route("/api/snapshots", get(api_snapshots))
        .route("/api/snapshots/{id}", get(api_snapshot))
        .route("/api/import-cards", post(api_import_cards))
        .route("/api/parse-decklist", post(api_parse_decklist))
        .route("/api/normalize", post(api_normalize))
        .route("/api/import-deck", post(api_import_deck))
        .route("/api/import", post(api_import))
        .route("/api/decks", get(api_decks))
        .route("/api/decks/{key}", get(api_deck))
        .route("/api/decks/{key}/export", get(api_deck_export))
        .route("/api/provenance", get(api_provenance))
        .route("/api/export", get(api_export))
        .route("/api/export-formats", get(api_export_formats))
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
        "bad_request"
        | "bad_query"
        | "bad_decklist"
        | "invalid_deck"
        | "source_required"
        | "unknown_source"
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
    (
        code,
        Json(json!({"error": error, "code": code.as_u16(), "detail": detail})),
    )
        .into_response()
}

fn lock_app(state: &Shared) -> Result<std::sync::MutexGuard<'_, App>> {
    state.lock().map_err(|_| anyhow!("internal_error: lock poisoned"))
}

fn parse_body(body: &str) -> Result<Value> {
    serde_json::from_str::<Value>(body).map_err(|e| anyhow!("bad_request: invalid JSON body: {e}"))
}

fn body_text_or_json(body: &str) -> Result<(String, Option<Value>)> {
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

fn source_param(
    query: &HashMap<String, String>,
    doc: &Option<Value>,
) -> Option<String> {
    query
        .get("source")
        .cloned()
        .or_else(|| {
            doc.as_ref()
                .and_then(|d| d.get("source"))
                .and_then(|v| v.as_str())
                .map(str::to_string)
        })
}

fn opts_from_doc(doc: &Option<Value>) -> DeckOpts {
    match doc {
        Some(d) => DeckOpts {
            name: d.get("name").and_then(|v| v.as_str()).map(str::to_string),
            author: d.get("author").and_then(|v| v.as_str()).map(str::to_string),
            format: d.get("format").and_then(|v| v.as_str()).map(str::to_string),
            archetype: d
                .get("archetype")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            theme: d.get("theme").and_then(|v| v.as_str()).map(str::to_string),
            url: d.get("url").and_then(|v| v.as_str()).map(str::to_string),
            date: d.get("date").and_then(|v| v.as_str()).map(str::to_string),
        },
        None => DeckOpts::default(),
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
    Json(health_payload(PORT_ID, extra))
}

async fn api_status(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.status_summary()))
}

async fn api_sources(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.sources_summary()))
}

async fn api_cards(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response(lock_app(&state).and_then(|app| app.cards_summary(query.get("q").map(String::as_str))))
}

async fn api_card(
    State(state): State<Shared>,
    AxPath(name): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        app.card_detail(
            &percent_decode(&name),
            query.get("set").map(String::as_str),
            query.get("collector").map(String::as_str),
            query.get("oracle_id").map(String::as_str),
        )
    }))
}

async fn api_snapshots(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.snapshots_summary()))
}

async fn api_snapshot(State(state): State<Shared>, AxPath(id): AxPath<String>) -> Response {
    let result = id
        .parse::<i64>()
        .map_err(|_| anyhow!("bad_query: snapshot id must be an integer"))
        .and_then(|id| lock_app(&state)?.snapshot_detail(id));
    api_response(result)
}

async fn api_import_cards(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    body: String,
) -> Response {
    api_response(lock_app(&state).and_then(|mut app| {
        let doc = if body.trim_start().starts_with('{') {
            parse_body(&body).ok()
        } else {
            None
        };
        // Raw card bulk can be an object with data[]/cards[]; only treat body
        // source metadata separately when it is a state-like wrapper.
        let source = source_param(&query, &doc);
        app.import_cards(&body, source.as_deref(), query.get("version").map(String::as_str))
    }))
}

async fn api_parse_decklist(State(_state): State<Shared>, body: String) -> Response {
    let result = (|| -> Result<Value> {
        let (text, _) = body_text_or_json(&body)?;
        parse_decklists_value(&text)
    })();
    api_response(result)
}

async fn api_normalize(State(state): State<Shared>, body: String) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        let (text, doc) = body_text_or_json(&body)?;
        let opts = opts_from_doc(&doc);
        let source = match source_param(&HashMap::new(), &doc) {
            Some(s) => validate_source_name(Some(&s))?,
            None => "normalize-preview".to_string(),
        };
        app.normalize_preview(&text, &opts, &source)
    }))
}

async fn api_import_deck(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    body: String,
) -> Response {
    api_response(lock_app(&state).and_then(|mut app| {
        let (text, doc) = body_text_or_json(&body)?;
        let source = source_param(&query, &doc);
        let opts = opts_from_doc(&doc);
        app.import_deck(&text, source.as_deref(), opts)
    }))
}

async fn api_import(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    body: String,
) -> Response {
    api_response(lock_app(&state).and_then(|mut app| {
        let doc = if body.trim_start().starts_with('{') {
            parse_body(&body).ok()
        } else {
            None
        };
        let source = source_param(&query, &doc);
        app.import_auto(&body, source.as_deref(), None)
    }))
}

async fn api_decks(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        app.decks_summary(
            query.get("format").map(String::as_str),
            query.get("archetype").map(String::as_str),
        )
    }))
}

async fn api_deck(State(state): State<Shared>, AxPath(key): AxPath<String>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.deck_detail(&percent_decode(&key))))
}

async fn api_deck_export(
    State(state): State<Shared>,
    AxPath(key): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let key = percent_decode(&key);
    let format = query
        .get("format")
        .cloned()
        .unwrap_or_else(|| "arena".to_string());
    let flag = |name: &str| {
        matches!(
            query.get(name).map(|s| s.as_str()),
            Some("1") | Some("true") | Some("yes")
        )
    };
    let download = flag("download");
    let raw = flag("raw") || download;
    let result = lock_app(&state).and_then(|app| app.deck_export(&key, &format));
    match result {
        Ok(value) => {
            if raw {
                let text = value["text"].as_str().unwrap_or("").to_string();
                let mime = if value["format"].as_str() == Some("json") {
                    "application/json"
                } else {
                    "text/plain; charset=utf-8"
                };
                let mut headers = axum::http::HeaderMap::new();
                headers.insert(
                    axum::http::header::CONTENT_TYPE,
                    axum::http::HeaderValue::from_static(mime),
                );
                if download {
                    let filename = value["filename"]
                        .as_str()
                        .unwrap_or("deck.txt")
                        .replace('"', "");
                    if let Ok(value) = axum::http::HeaderValue::from_str(&format!(
                        "attachment; filename=\"{filename}\""
                    )) {
                        headers.insert(axum::http::header::CONTENT_DISPOSITION, value);
                    }
                }
                (StatusCode::OK, headers, text).into_response()
            } else {
                (StatusCode::OK, Json(value)).into_response()
            }
        }
        Err(e) => error_response(e),
    }
}

async fn api_provenance(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.provenance()))
}

async fn api_export(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.export_state()))
}

async fn api_export_formats(State(_state): State<Shared>) -> Response {
    Json(export_formats_json()).into_response()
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
        None => status_response(
            StatusCode::NOT_FOUND,
            "not_found",
            &format!("asset {path} not found"),
        ),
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
        None => status_response(
            StatusCode::NOT_FOUND,
            "not_found",
            &format!("asset {path} not found"),
        ),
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
