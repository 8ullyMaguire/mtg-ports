//! P11 — legality_checker parity port binary (CLI + HTTP + embedded UI).

use anyhow::{anyhow, Context, Result};
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use port_core::{health_payload, resolve_data_dir};
use port_p11_legality_checker::{
    capitalize, fixture_hashes, html_escape, normalize_format_id, parse_oracle_cards, today_utc,
    App, DEFAULT_FORMAT, MAX_TIX_PRICE, MAX_USD_PRICE, PORT_ID, RARITY_TARGET_PERCENTAGE,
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
    name = "port-p11-legality-checker",
    version,
    about = "Local clean-room legality_checker parity port (custom formats, percentile rules, Moxfield CSV, CLI + HTTP + UI)"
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
        #[arg(long, default_value = "127.0.0.1:18111")]
        addr: String,
    },
    Status,
    Formats,
    Format {
        id: String,
    },
    FormatFile {
        id: String,
    },
    FormatCards {
        id: String,
    },
    Definitions,
    Definition {
        id: String,
    },
    BuildFormat {
        id: String,
        #[arg(long)]
        max_usd: Option<f64>,
        #[arg(long)]
        max_tix: Option<f64>,
        #[arg(long)]
        legality: Option<String>,
        #[arg(long, value_delimiter = ',')]
        allowed_rarities: Vec<String>,
        #[arg(long, value_delimiter = ',')]
        banned: Vec<String>,
    },
    BuildFormats {
        #[arg(long, default_value_t = MAX_USD_PRICE)]
        max_usd: f64,
        #[arg(long, default_value_t = MAX_TIX_PRICE)]
        max_tix: f64,
    },
    BuildHeirloom {
        #[arg(default_value = "heirloom")]
        def: String,
        #[arg(long)]
        id: Option<String>,
    },
    BuildRarity {
        #[arg(long, default_value = "rarity_percentile")]
        id: String,
        #[arg(long)]
        input: Option<PathBuf>,
        #[arg(long, default_value_t = RARITY_TARGET_PERCENTAGE)]
        percentage: f64,
        #[arg(long, default_value = "standard")]
        legality: String,
    },
    Percentile {
        #[arg(long, default_value = "global")]
        mode: String,
        #[arg(long)]
        percentage: Option<f64>,
        #[arg(long, default_value = "standard")]
        legality: String,
        #[arg(long)]
        input: Option<PathBuf>,
    },
    Validate {
        format: String,
        #[arg(long)]
        deck: Option<PathBuf>,
        #[arg(long)]
        decklist: Option<String>,
        #[arg(long)]
        max_deck_usd: Option<f64>,
        #[arg(long)]
        max_deck_tix: Option<f64>,
    },
    CheckCard {
        name: String,
        #[arg(long, default_value = "standard")]
        format: String,
    },
    Search {
        q: String,
        #[arg(long, default_value = "name")]
        sort: String,
        #[arg(long, default_value = "asc")]
        dir: String,
        #[arg(long)]
        limit: Option<usize>,
    },
    ExportCsv {
        format: String,
        out: PathBuf,
    },
    ImportCsv {
        path: PathBuf,
        #[arg(long, default_value = "imported")]
        id: String,
    },
    ImportFormat {
        file: PathBuf,
        #[arg(long)]
        id: Option<String>,
        #[arg(long)]
        definition: bool,
    },
    ExportFormat {
        id: String,
        file: PathBuf,
    },
    ImportOracle {
        file: PathBuf,
    },
    UpdateCheck {
        #[arg(long)]
        sets: Option<PathBuf>,
        #[arg(long)]
        now: Option<String>,
        #[arg(long)]
        force: bool,
    },
    Snapshots,
    Snapshot {
        id: i64,
    },
    Validations,
    Provenance,
    Export {
        file: PathBuf,
    },
    Import {
        file: PathBuf,
        #[arg(long)]
        source: Option<String>,
    },
}

fn main() {
    match run() {
        Ok(0) => {}
        Ok(code) => std::process::exit(code),
        Err(err) => {
            eprintln!("error: {err:#}");
            std::process::exit(1);
        }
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
        let mut s = String::new();
        use std::io::Read;
        std::io::stdin().read_to_string(&mut s)?;
        Ok(s)
    } else {
        fs::read_to_string(path).with_context(|| format!("read {}", path.display()))
    }
}

fn write_text(path: &Path, text: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(path, text).with_context(|| format!("write {}", path.display()))
}

fn run() -> Result<i32> {
    let cli = Cli::parse();
    let data_dir = resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let mut app = App::open(&data_dir)?;

    if let Some(path) = &cli.import {
        let raw = read_text(path)?;
        let source = format!("cli:--import:{}", path.display());
        print_json(&app.import_snapshot(&raw, &source)?);
    }
    if let Some(path) = &cli.export {
        let doc = app.export_state()?;
        let text = serde_json::to_string_pretty(&doc)?;
        if path.as_os_str() == "-" {
            println!("{text}");
        } else {
            write_text(path, &text)?;
            print_json(&json!({
                "exported": true,
                "file": path.display().to_string(),
                "bytes": text.len()
            }));
        }
    }

    let had_global_io = cli.import.is_some() || cli.export.is_some();
    let command = match cli.command {
        Some(c) => c,
        None if had_global_io => return Ok(0),
        None => Command::Serve {
            addr: "127.0.0.1:18111".into(),
        },
    };
    match command {
        Command::Serve { addr } => {
            let shared: Shared = Arc::new(Mutex::new(app));
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(async move {
                let router = build_router(shared);
                let listener = tokio::net::TcpListener::bind(&addr).await?;
                eprintln!("port-p11-legality-checker listening on http://{addr}");
                axum::serve(listener, router).await?;
                Ok::<(), anyhow::Error>(())
            })?;
            Ok(0)
        }
        Command::Status => {
            print_json(&app.status_summary()?);
            Ok(0)
        }
        Command::Formats => {
            print_json(&app.formats_summary()?);
            Ok(0)
        }
        Command::Format { id } => {
            print_json(&app.format_detail(&id)?);
            Ok(0)
        }
        Command::FormatFile { id } => {
            let file = app.format_file(&id)?;
            print_json(&serde_json::to_value(file)?);
            Ok(0)
        }
        Command::FormatCards { id } => {
            print_json(&app.format_cards(&id)?);
            Ok(0)
        }
        Command::Definitions => {
            print_json(&app.definitions_summary()?);
            Ok(0)
        }
        Command::Definition { id } => {
            print_json(&app.get_definition_record(&id)?.to_value());
            Ok(0)
        }
        Command::BuildFormat {
            id,
            max_usd,
            max_tix,
            legality,
            allowed_rarities,
            banned,
        } => {
            let normalized = normalize_format_id(&id)?;
            let legality = legality.or_else(|| {
                if normalized == "standard" {
                    Some("standard".to_string())
                } else {
                    None
                }
            });
            let rarities = if allowed_rarities.is_empty() {
                None
            } else {
                Some(allowed_rarities.as_slice())
            };
            let banned_opt = if banned.is_empty() {
                None
            } else {
                Some(banned.as_slice())
            };
            let record = app.build_format_from_definition(
                &id,
                max_usd.or(Some(MAX_USD_PRICE)),
                max_tix.or(Some(MAX_TIX_PRICE)),
                legality.as_deref(),
                rarities,
                banned_opt,
            )?;
            print_json(&record.to_value());
            Ok(0)
        }
        Command::BuildFormats { max_usd, max_tix } => {
            let records = app.build_all_formats(max_usd, max_tix)?;
            print_json(&json!({
                "built": records.len(),
                "formats": records.iter().map(|r| r.to_value()).collect::<Vec<_>>()
            }));
            Ok(0)
        }
        Command::BuildHeirloom { def, id } => {
            let record = app.build_heirloom_format(&def, id.as_deref())?;
            print_json(&record.to_value());
            Ok(0)
        }
        Command::BuildRarity {
            id,
            input,
            percentage,
            legality,
        } => {
            let parsed;
            let input_cards = match &input {
                Some(path) => {
                    let raw = read_text(path)?;
                    parsed = parse_oracle_cards(&raw)?;
                    Some(parsed.as_slice())
                }
                None => None,
            };
            let source = match &input {
                Some(path) => format!("cli:build-rarity:{}", path.display()),
                None => "rules:rarity_percentile".to_string(),
            };
            let (thresholds, record) =
                app.build_rarity_format(&id, percentage, &legality, input_cards, &source)?;
            print_json(&json!({
                "thresholds": thresholds,
                "format": record.to_value(),
            }));
            Ok(0)
        }
        Command::Percentile {
            mode,
            percentage,
            legality,
            input,
        } => {
            let parsed;
            let input_cards = match &input {
                Some(path) => {
                    let raw = read_text(path)?;
                    parsed = parse_oracle_cards(&raw)?;
                    Some(parsed.as_slice())
                }
                None => None,
            };
            print_json(&app.percentile_report(&mode, percentage, &legality, input_cards)?);
            Ok(0)
        }
        Command::Validate {
            format,
            deck,
            decklist,
            max_deck_usd,
            max_deck_tix,
        } => {
            let deck_text = if let Some(text) = decklist {
                text
            } else if let Some(path) = deck {
                read_text(&path)?
            } else {
                return Err(anyhow!(
                    "bad_request: provide --deck <path> or --decklist <text>"
                ));
            };
            let result = app.validate(&format, &deck_text, max_deck_usd, max_deck_tix)?;
            print_json(&serde_json::to_value(&result)?);
            Ok(if result.legal { 0 } else { 1 })
        }
        Command::CheckCard { name, format } => {
            print_json(&app.check_card(&format, &name)?);
            Ok(0)
        }
        Command::Search {
            q,
            sort,
            dir,
            limit,
        } => {
            let results = app.search(&q, &sort, &dir, limit)?;
            print_json(&json!({
                "query": q,
                "count": results.len(),
                "results": results,
            }));
            Ok(0)
        }
        Command::ExportCsv { format, out } => {
            let csv_text = app.format_moxfield_csv(&format)?;
            if out.as_os_str() == "-" {
                print!("{csv_text}");
                Ok(0)
            } else {
                write_text(&out, &csv_text)?;
                print_json(&json!({
                    "exported": true,
                    "format": normalize_format_id(&format)?,
                    "file": out.display().to_string(),
                    "bytes": csv_text.len()
                }));
                Ok(0)
            }
        }
        Command::ImportCsv { path, id } => {
            let raw = read_text(&path)?;
            let source = format!("cli:import-csv:{}", path.display());
            let record = app.import_csv_format(&raw, &source, &id)?;
            print_json(&record.to_value());
            Ok(0)
        }
        Command::ImportFormat {
            file,
            id,
            definition,
        } => {
            let raw = read_text(&file)?;
            let source = format!("cli:import-format:{}", file.display());
            let record = if definition {
                app.import_format_definition(&raw, &source, id.as_deref())?
                    .to_value()
            } else {
                app.import_format(&raw, &source, id.as_deref())?.to_value()
            };
            print_json(&record);
            Ok(0)
        }
        Command::ExportFormat { id, file } => {
            let fmt = app.format_file(&id)?;
            let text = serde_json::to_string_pretty(&fmt)?;
            if file.as_os_str() == "-" {
                println!("{text}");
            } else {
                write_text(&file, &text)?;
                print_json(&json!({
                    "exported": true,
                    "format": normalize_format_id(&id)?,
                    "file": file.display().to_string(),
                    "bytes": text.len()
                }));
            }
            Ok(0)
        }
        Command::ImportOracle { file } => {
            let raw = read_text(&file)?;
            let source = format!("cli:import-oracle:{}", file.display());
            let count = app.import_oracle_cards(&raw, &source)?;
            print_json(&json!({"imported": true, "cards": count, "source": source}));
            Ok(0)
        }
        Command::UpdateCheck { sets, now, force } => {
            let now = now.unwrap_or_else(today_utc);
            let (raw, source) = match &sets {
                Some(path) => (read_text(path)?, format!("cli:update-sets:{}", path.display())),
                None => (
                    String::new(),
                    "embedded:fixtures/whatsinstandard.json".to_string(),
                ),
            };
            let raw_opt = if raw.is_empty() { None } else { Some(raw.as_str()) };
            print_json(&app.update_check(raw_opt, &source, &now, force)?);
            Ok(0)
        }
        Command::Snapshots => {
            print_json(&app.snapshots()?);
            Ok(0)
        }
        Command::Snapshot { id } => {
            print_json(&app.snapshot_detail(id)?);
            Ok(0)
        }
        Command::Validations => {
            print_json(&app.validations_summary()?);
            Ok(0)
        }
        Command::Provenance => {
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
            print_json(&json!({"count": entries.len(), "entries": entries}));
            Ok(0)
        }
        Command::Export { file } => {
            let doc = app.export_state()?;
            let text = serde_json::to_string_pretty(&doc)?;
            if file.as_os_str() == "-" {
                println!("{text}");
            } else {
                write_text(&file, &text)?;
                print_json(&json!({
                    "exported": true,
                    "file": file.display().to_string(),
                    "bytes": text.len()
                }));
            }
            Ok(0)
        }
        Command::Import { file, source } => {
            let raw = read_text(&file)?;
            let src = source.unwrap_or_else(|| format!("cli:import:{}", file.display()));
            print_json(&app.import_snapshot(&raw, &src)?);
            Ok(0)
        }
    }
}

// ------------------------------------------------------------------- HTTP

fn build_router(state: Shared) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/api/status", get(api_status))
        .route("/api/formats", get(api_formats).post(api_create_format))
        .route("/api/formats/{id}", get(api_format))
        .route("/api/formats/{id}/file", get(api_format_file))
        .route("/api/formats/{id}/cards", get(api_format_cards))
        .route("/api/formats/{id}/csv", get(api_format_csv))
        .route("/api/formats/{id}/build", post(api_build_format))
        .route("/api/definitions", get(api_definitions))
        .route("/api/definitions/{id}", get(api_definition))
        .route("/api/validate", post(api_validate))
        .route("/api/validate/card", get(api_check_card))
        .route("/api/validations", get(api_validations))
        .route("/api/percentile", get(api_percentile))
        .route("/api/search", get(api_search))
        .route("/api/update-check", post(api_update_check))
        .route("/api/snapshots", get(api_snapshots))
        .route("/api/snapshots/{id}", get(api_snapshot))
        .route("/api/export", get(api_export))
        .route("/api/import", post(api_import))
        .route("/api/import/format", post(api_import_format))
        .route("/api/import/csv", post(api_import_csv))
        .route("/api/import/oracle", post(api_import_oracle))
        .route("/format_cards/{key}", get(route_format_cards))
        .route("/static/{*path}", get(static_asset))
        .route("/assets/{*path}", get(shared_asset))
        .route("/", get(ui_root))
        .route("/search", get(ui_search))
        .route("/validator", get(ui_validator_get).post(ui_validator_post))
        .route("/formats", get(ui_formats))
        .route("/format/{id}", get(ui_format))
        .route("/{*path}", get(ui_path))
        .with_state(state)
}

fn error_response(err: anyhow::Error) -> Response {
    let msg = format!("{err:#}");
    let code = msg.split(':').next().unwrap_or("error").trim().to_string();
    let status = match code.as_str() {
        "bad_request" | "bad_query" | "invalid_format" => StatusCode::BAD_REQUEST,
        "unauthorized" => StatusCode::UNAUTHORIZED,
        c if c.ends_with("_not_found") || c == "not_found" => StatusCode::NOT_FOUND,
        "lock_poisoned" => StatusCode::INTERNAL_SERVER_ERROR,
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
    state.lock().map_err(|_| anyhow!("lock_poisoned"))
}

fn parse_body(body: &str) -> Result<Value> {
    serde_json::from_str::<Value>(body).map_err(|e| anyhow!("bad_request: invalid JSON body: {e}"))
}

fn q_f64(query: &HashMap<String, String>, key: &str) -> Result<Option<f64>> {
    match query.get(key) {
        None => Ok(None),
        Some(v) if v.trim().is_empty() => Ok(None),
        Some(v) => v
            .parse::<f64>()
            .map(Some)
            .map_err(|_| anyhow!("bad_request: {key} must be a number")),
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

async fn api_formats(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.formats_summary()))
}

async fn api_create_format(State(state): State<Shared>, body: String) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        let doc = parse_body(&body)?;
        let id = doc
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("bad_request: id is required"))?;
        let name = doc
            .get("name")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| capitalize(&normalize_format_id(id).unwrap_or_default()));
        let file = port_p11_legality_checker::FormatFile {
            sets: string_array(&doc, "sets")?,
            cards: string_array(&doc, "cards")?,
            banned: string_array(&doc, "banned")?,
        };
        let record = app.upsert_format(id, &name, &file, "http:format")?;
        Ok(record.to_value())
    }))
}

fn string_array(doc: &Value, key: &str) -> Result<Vec<String>> {
    match doc.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => Ok(items
            .iter()
            .filter_map(|x| x.as_str().map(|s| s.to_string()))
            .collect()),
        Some(_) => Err(anyhow!("bad_request: {key} must be an array of strings")),
    }
}

async fn api_format(State(state): State<Shared>, AxPath(id): AxPath<String>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.format_detail(&id)))
}

async fn api_format_file(State(state): State<Shared>, AxPath(id): AxPath<String>) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        let file = app.format_file(&id)?;
        Ok(serde_json::to_value(file)?)
    }))
}

async fn api_format_cards(State(state): State<Shared>, AxPath(id): AxPath<String>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.format_cards(&id)))
}

async fn api_format_csv(State(state): State<Shared>, AxPath(id): AxPath<String>) -> Response {
    match lock_app(&state).and_then(|app| app.format_moxfield_csv(&id)) {
        Ok(csv_text) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/csv; charset=utf-8")],
            csv_text,
        )
            .into_response(),
        Err(e) => error_response(e),
    }
}

async fn api_build_format(
    State(state): State<Shared>,
    AxPath(id): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response(lock_app(&state).and_then(|mut app| {
        let max_usd = q_f64(&query, "max_usd")?.or(Some(MAX_USD_PRICE));
        let max_tix = q_f64(&query, "max_tix")?.or(Some(MAX_TIX_PRICE));
        let legality = query.get("legality").map(|s| s.as_str());
        let rarities: Vec<String> = query
            .get("rarities")
            .map(|s| {
                s.split(',')
                    .map(|x| x.trim().to_string())
                    .filter(|x| !x.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let rarities_opt = if rarities.is_empty() {
            None
        } else {
            Some(rarities.as_slice())
        };
        let record =
            app.build_format_from_definition(&id, max_usd, max_tix, legality, rarities_opt, None)?;
        Ok(record.to_value())
    }))
}

async fn api_definitions(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.definitions_summary()))
}

async fn api_definition(State(state): State<Shared>, AxPath(id): AxPath<String>) -> Response {
    api_response(lock_app(&state).and_then(|app| Ok(app.get_definition_record(&id)?.to_value())))
}

async fn api_validate(State(state): State<Shared>, body: String) -> Response {
    api_response(lock_app(&state).and_then(|mut app| {
        let doc = parse_body(&body)?;
        let format = doc
            .get("format")
            .or_else(|| doc.get("format_id"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("bad_request: format is required"))?;
        let deck = doc
            .get("decklist")
            .or_else(|| doc.get("deck"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("bad_request: decklist is required"))?;
        let max_usd = doc.get("max_deck_usd").and_then(|v| v.as_f64());
        let max_tix = doc.get("max_deck_tix").and_then(|v| v.as_f64());
        let result = app.validate(format, deck, max_usd, max_tix)?;
        Ok(serde_json::to_value(result)?)
    }))
}

async fn api_check_card(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        let format = query
            .get("format")
            .cloned()
            .unwrap_or_else(|| "standard".to_string());
        match query.get("name") {
            Some(name) => app.check_card(&format, name),
            None => Err(anyhow!("bad_request: name is required")),
        }
    }))
}

async fn api_validations(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.validations_summary()))
}

async fn api_percentile(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        let mode = query
            .get("mode")
            .cloned()
            .unwrap_or_else(|| "global".to_string());
        let percentage = q_f64(&query, "percentage")?;
        let legality = query
            .get("legality")
            .cloned()
            .unwrap_or_else(|| "standard".to_string());
        app.percentile_report(&mode, percentage, &legality, None)
    }))
}

async fn api_search(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    match query.get("q") {
        Some(q) => api_response(lock_app(&state).and_then(|app| {
            let sort = query.get("sort").map(|s| s.as_str()).unwrap_or("name");
            let dir = query
                .get("dir")
                .or_else(|| query.get("direction"))
                .map(|s| s.as_str())
                .unwrap_or("asc");
            let limit = match query.get("limit") {
                Some(v) if !v.trim().is_empty() => Some(
                    v.parse::<usize>()
                        .map_err(|_| anyhow!("bad_request: limit must be an integer"))?,
                ),
                _ => Some(50),
            };
            app.search_json(q, sort, dir, limit)
        })),
        None => status_response(StatusCode::BAD_REQUEST, "bad_query", "q is required"),
    }
}

async fn api_update_check(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    body: String,
) -> Response {
    api_response(lock_app(&state).and_then(|mut app| {
        let now = query.get("now").cloned().unwrap_or_else(today_utc);
        let force = query
            .get("force")
            .map(|v| v == "true" || v == "1")
            .unwrap_or(false);
        let trimmed = body.trim();
        if trimmed.is_empty() {
            app.update_check(
                None,
                "embedded:fixtures/whatsinstandard.json",
                &now,
                force,
            )
        } else {
            let doc = parse_body(trimmed)?;
            if doc.get("sets").and_then(|v| v.as_array()).is_none() {
                return Err(anyhow!("bad_request: body must contain a sets array"));
            }
            app.update_check(Some(trimmed), "http:update-sets", &now, force)
        }
    }))
}

async fn api_snapshots(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.snapshots()))
}

async fn api_snapshot(State(state): State<Shared>, AxPath(id): AxPath<String>) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        let id: i64 = id
            .parse()
            .map_err(|_| anyhow!("snapshot_not_found: {id}"))?;
        app.snapshot_detail(id)
    }))
}

async fn api_export(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.export_state()))
}

async fn api_import(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    body: String,
) -> Response {
    api_response(lock_app(&state).and_then(|mut app| {
        let source = query
            .get("source")
            .cloned()
            .unwrap_or_else(|| "http:import".to_string());
        app.import_snapshot(&body, &source)
    }))
}

async fn api_import_format(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    body: String,
) -> Response {
    api_response(lock_app(&state).and_then(|mut app| {
        let source = query
            .get("source")
            .cloned()
            .unwrap_or_else(|| "http:import-format".to_string());
        let id = query.get("id").map(|s| s.as_str());
        let definition = query
            .get("kind")
            .map(|k| k == "definition")
            .unwrap_or(false);
        if definition {
            Ok(app.import_format_definition(&body, &source, id)?.to_value())
        } else {
            Ok(app.import_format(&body, &source, id)?.to_value())
        }
    }))
}

async fn api_import_csv(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    body: String,
) -> Response {
    api_response(lock_app(&state).and_then(|mut app| {
        let source = query
            .get("source")
            .cloned()
            .unwrap_or_else(|| "http:import-csv".to_string());
        let id = query.get("id").map(|s| s.as_str()).unwrap_or("imported");
        Ok(app.import_csv_format(&body, &source, id)?.to_value())
    }))
}

async fn api_import_oracle(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    body: String,
) -> Response {
    api_response(lock_app(&state).and_then(|mut app| {
        let source = query
            .get("source")
            .cloned()
            .unwrap_or_else(|| "http:import-oracle".to_string());
        let count = app.import_oracle_cards(&body, &source)?;
        Ok(json!({"imported": true, "cards": count, "source": source}))
    }))
}

async fn route_format_cards(State(state): State<Shared>, AxPath(key): AxPath<String>) -> Response {
    match lock_app(&state).and_then(|app| app.format_file(&key)) {
        Ok(file) => {
            let body = file
                .cards
                .iter()
                .map(|c| html_escape(c))
                .collect::<Vec<_>>()
                .join("<br>");
            (
                StatusCode::OK,
                [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
                body,
            )
                .into_response()
        }
        Err(e) if e.to_string().contains("format_not_found") => {
            (StatusCode::NOT_FOUND, "Format not found").into_response()
        }
        Err(e) => error_response(e),
    }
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
            [(header::CONTENT_TYPE, mime_for(&path))],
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
            [(header::CONTENT_TYPE, mime.as_str())],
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

async fn ui_search(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    render_ui(&state, "/search", &query)
}

async fn ui_formats(State(state): State<Shared>) -> Response {
    render_ui(&state, "/formats", &HashMap::new())
}

async fn ui_format(State(state): State<Shared>, AxPath(id): AxPath<String>) -> Response {
    render_ui(&state, &format!("/format/{id}"), &HashMap::new())
}

async fn ui_validator_get(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    render_ui(&state, "/validator", &query)
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hi = (bytes[i + 1] as char).to_digit(16);
                let lo = (bytes[i + 2] as char).to_digit(16);
                if let (Some(hi), Some(lo)) = (hi, lo) {
                    out.push(((hi * 16 + lo) as u8) as u8);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_form(body: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in body.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        map.insert(percent_decode(k), percent_decode(v));
    }
    map
}

async fn ui_validator_post(State(state): State<Shared>, body: String) -> Response {
    let form = parse_form(&body);
    let selected = form
        .get("format")
        .map(|s| normalize_format_id(s).unwrap_or_else(|_| s.clone()))
        .unwrap_or_else(|| DEFAULT_FORMAT.trim_end_matches(".json").to_string());
    let decklist = form.get("decklist").cloned().unwrap_or_default();
    match lock_app(&state).and_then(|mut app| {
        let result = if app.format_file(&selected).is_ok() {
            Some(app.validate(&selected, &decklist, None, None)?)
        } else {
            None
        };
        app.render_validator_page(&selected, &decklist, result.as_ref())
    }) {
        Ok(html) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            html,
        )
            .into_response(),
        Err(e) => error_response(e),
    }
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
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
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
