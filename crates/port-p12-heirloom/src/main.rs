//! P12 — Heirloom v1 + v2 parity port binary (CLI + HTTP + embedded UI).

use anyhow::{anyhow, Context, Result};
use axum::extract::{Path as AxPath, Query, RawQuery, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use port_core::{health_payload, resolve_data_dir};
use port_p12_heirloom::{
    fixture_deck, fixture_hashes, policy_json, write_export_file, App, PORT_ID,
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
    name = "port-p12-heirloom",
    version,
    about = "Local clean-room Heirloom v1 + v2 parity port (per-rarity price legality, one-cheap-printing, promo/precon policy, monthly refresh, trend/table views, v2 price history)"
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
        #[arg(long, default_value = "127.0.0.1:18112")]
        addr: String,
    },
    Status,
    Policy,
    Updated,
    Snapshots,
    Sets,
    Cards {
        #[arg(long)]
        q: Option<String>,
        #[arg(long)]
        rarity: Option<String>,
        #[arg(long)]
        color: Option<String>,
        #[arg(long)]
        legal: Option<String>,
        #[arg(long)]
        month: Option<String>,
    },
    Card { name: String },
    Legal {
        card: String,
        #[arg(long)]
        mode: Option<String>,
        #[arg(long)]
        policy: Option<String>,
        #[arg(long)]
        month: Option<String>,
    },
    LegalList {
        #[arg(long)]
        mode: Option<String>,
        #[arg(long)]
        policy: Option<String>,
        #[arg(long)]
        month: Option<String>,
        #[arg(long)]
        rarity: Option<String>,
    },
    Price { card: String },
    Prices {
        #[arg(long)]
        sort: Option<String>,
        #[arg(long)]
        currency: Option<String>,
        #[arg(long)]
        month: Option<String>,
    },
    Table {
        #[arg(long)]
        sort: Option<String>,
        #[arg(long)]
        currency: Option<String>,
        #[arg(long)]
        month: Option<String>,
    },
    Trends {
        #[arg(long)]
        card: Option<String>,
        #[arg(long)]
        currency: Option<String>,
    },
    History { card: String },
    Printings {
        #[arg(long)]
        card: Option<String>,
        #[arg(long)]
        set: Option<String>,
    },
    CheckDeck {
        file: String,
        #[arg(long)]
        mode: Option<String>,
        #[arg(long)]
        policy: Option<String>,
        #[arg(long)]
        month: Option<String>,
    },
    Refresh {
        #[arg(long)]
        month: Option<String>,
        #[arg(long)]
        note: Option<String>,
    },
    ImportPricebook {
        file: String,
        #[arg(long)]
        source: Option<String>,
    },
    Template,
    Admin {
        #[command(subcommand)]
        action: AdminCommand,
    },
    Export { file: PathBuf },
    Import {
        file: PathBuf,
        #[arg(long)]
        source: Option<String>,
    },
    /// Print the embedded synthetic smoke deck fixture.
    FixtureDeck,
    /// Documented help for the clean-room port.
    ParityHelp,
}

#[derive(Subcommand)]
enum AdminCommand {
    Update {
        file: String,
        #[arg(long)]
        month: Option<String>,
        #[arg(long)]
        source: Option<String>,
    },
    Legality {
        #[arg(long)]
        month: Option<String>,
        #[arg(long)]
        note: Option<String>,
    },
    Imports,
}

fn main() {
    if let Err(err) = run() {
        eprintln!("error: {err:#}");
        std::process::exit(1);
    }
}

fn print_json(value: &Value) {
    println!("{}", serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".into()));
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    let data_dir = resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let mut app = App::open(&data_dir)?;

    if let Some(path) = &cli.import {
        let raw = read_text(path)?;
        let source = format!("cli:--import:{}", path.display());
        print_json(&app.import_pricebook(&raw, &source)?);
    }
    if let Some(path) = &cli.export {
        let doc = app.export_state()?;
        if path.as_os_str() == "-" {
            print_json(&doc);
        } else {
            write_export_file(path, &doc)?;
            print_json(&json!({"exported": true, "file": path.display().to_string(), "cards": doc["cards"].as_array().map(|a| a.len()).unwrap_or(0)}));
        }
    }

    let had_global_io = cli.import.is_some() || cli.export.is_some();
    let command = match cli.command {
        Some(c) => c,
        None if had_global_io => return Ok(()),
        None => Command::Serve { addr: "127.0.0.1:18112".into() },
    };
    match command {
        Command::Serve { addr } => {
            let shared: Shared = Arc::new(Mutex::new(app));
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(async move {
                let router = build_router(shared);
                let listener = tokio::net::TcpListener::bind(&addr).await?;
                eprintln!("port-p12-heirloom listening on http://{addr}");
                axum::serve(listener, router).await?;
                Ok::<(), anyhow::Error>(())
            })?;
        }
        Command::Status => print_json(&app.status_summary()?),
        Command::Policy => print_json(&policy_json()),
        Command::Updated => print_json(&app.updated()?),
        Command::Snapshots => print_json(&app.snapshots()?),
        Command::Sets => print_json(&app.sets()?),
        Command::Cards { q, rarity, color, legal, month } => print_json(
            &app.cards_list(q.as_deref(), rarity.as_deref(), color.as_deref(), legal.as_deref(), month.as_deref())?,
        ),
        Command::Card { name } => print_json(&app.card_detail(&name)?),
        Command::Legal { card, mode, policy, month } => print_json(
            &app.legality(&card, mode.as_deref(), policy.as_deref(), month.as_deref())?,
        ),
        Command::LegalList { mode, policy, month, rarity } => print_json(
            &app.legal_list(mode.as_deref(), policy.as_deref(), month.as_deref(), rarity.as_deref())?,
        ),
        Command::Price { card } => print_json(&app.price(&card)?),
        Command::Prices { sort, currency, month } | Command::Table { sort, currency, month } => print_json(
            &app.prices_table(sort.as_deref(), currency.as_deref(), month.as_deref())?,
        ),
        Command::Trends { card, currency } => print_json(
            &app.trends(card.as_deref(), currency.as_deref())?,
        ),
        Command::History { card } => print_json(&app.history(&card)?),
        Command::Printings { card, set } => print_json(
            &app.printings(card.as_deref(), set.as_deref())?,
        ),
        Command::CheckDeck { file, mode, policy, month } => {
            let raw = read_text(Path::new(&file))?;
            print_json(&app.check_deck(&raw, mode.as_deref(), policy.as_deref(), month.as_deref())?);
        }
        Command::Refresh { month, note } => print_json(
            &app.refresh(month.as_deref(), note.as_deref())?,
        ),
        Command::ImportPricebook { file, source } => {
            let raw = read_text(Path::new(&file))?;
            let src = source.unwrap_or_else(|| format!("cli:import-pricebook:{file}"));
            print_json(&app.import_pricebook(&raw, &src)?);
        }
        Command::Template => print_json(&app.pricebook_template()),
        Command::Admin { action } => match action {
            AdminCommand::Update { file, month, source } => {
                let raw = read_text(Path::new(&file))?;
                let src = source.unwrap_or_else(|| format!("cli:admin-update:{file}"));
                let imported = app.import_pricebook(&raw, &src)?;
                let refreshed = app.refresh(month.as_deref(), Some("admin update + monthly refresh"))?;
                print_json(&json!({"imported": imported, "refresh": refreshed}));
            }
            AdminCommand::Legality { month, note } => {
                print_json(&app.refresh(month.as_deref(), note.as_deref())?)
            }
            AdminCommand::Imports => {
                print_json(&imports_list(&app.conn)?)
            }
        },
        Command::Export { file } => {
            let doc = app.export_state()?;
            if file.as_os_str() == "-" {
                print_json(&doc);
            } else {
                write_export_file(&file, &doc)?;
                print_json(&json!({"exported": true, "file": file.display().to_string(), "cards": doc["cards"].as_array().map(|a| a.len()).unwrap_or(0)}));
            }
        }
        Command::Import { file, source } => {
            let raw = read_text(&file)?;
            let src = source.unwrap_or_else(|| format!("cli:import:{}", file.display()));
            print_json(&app.import_pricebook(&raw, &src)?);
        }
        Command::FixtureDeck => println!("{}", fixture_deck()),
        Command::ParityHelp => print_json(&json!({
            "port": PORT_ID,
            "v1": {
                "policies": ["v1-mtgo", "v1-paper-eur", "v1-mysql"],
                "rule": "per-rarity caps; one cheap eligible printing makes the card legal; promo/precon evaluated at original highest rarity; monthly snapshots",
                "routes": ["/v1", "/v1/index", "/heirloom", "/check", "/prices", "/trends", "/history"]
            },
            "v2": {
                "rule": "usd<=0.5 and tix<=0.2 on lowest price seen across sets; per-card heirloom_legal flag; per-set prices and price history",
                "routes": ["/v2", "/index", "/search", "/user/<name>", "/api/v2/cards", "/api/v2/schema"]
            },
            "data_policy": "embedded clean-room synthetic fixture plus user JSON imports only; no scraping; network never used",
            "blocked": ["live MTGO seller/cardbot price feed"],
            "out_of_scope": ["MTGGoldfish scraping (data policy)"]
        })),
    }
    Ok(())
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

fn imports_list(conn: &rusqlite::Connection) -> Result<Value> {
    let mut stmt = conn.prepare("SELECT id,kind,source,sha256,bytes,imported_at,detail FROM imports ORDER BY id")?;
    let rows = stmt.query_map([], |r| {
        Ok(json!({
            "id": r.get::<_, i64>(0)?,
            "kind": r.get::<_, String>(1)?,
            "source": r.get::<_, String>(2)?,
            "sha256": r.get::<_, String>(3)?,
            "bytes": r.get::<_, i64>(4)?,
            "imported_at": r.get::<_, String>(5)?,
            "detail": r.get::<_, String>(6)?
        }))
    })?;
    let mut list = Vec::new();
    for r in rows {
        list.push(r?);
    }
    Ok(json!({"count": list.len(), "imports": list}))
}

// ------------------------------------------------------------------- HTTP

fn build_router(state: Shared) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/api/status", get(api_status))
        .route("/api/policy", get(api_policy))
        .route("/api/policies", get(api_policy))
        .route("/api/updated", get(api_updated))
        .route("/api/snapshots", get(api_snapshots))
        .route("/api/sets", get(api_sets))
        .route("/api/cards", get(api_cards))
        .route("/api/cards/{name}", get(api_card))
        .route("/api/legal/{name}", get(api_legal))
        .route("/api/legal-list", get(api_legal_list))
        .route("/api/prices/table", get(api_prices_table))
        .route("/api/prices/trends", get(api_trends))
        .route("/api/prices/history/{name}", get(api_history_card))
        .route("/api/history", get(api_history))
        .route("/api/printings", get(api_printings))
        .route("/api/check-deck", post(api_check_deck))
        .route("/api/refresh", post(api_refresh))
        .route("/api/admin/update", post(api_admin_update))
        .route("/api/admin/legality", post(api_admin_legality))
        .route("/api/admin/imports", get(api_imports))
        .route("/api/import/pricebook", post(api_import_pricebook))
        .route("/api/import", post(api_import))
        .route("/api/export", get(api_export))
        .route("/api/template", get(api_template))
        .route("/api/v2/schema", get(api_v2_schema))
        .route("/api/v2/cards", get(api_v2_cards))
        .route("/api/v2/card/{name}", get(api_v2_card))
        .route("/api/v2/legality-list", get(api_legal_list))
        .route("/static/{*path}", get(static_asset))
        .route("/assets/{*path}", get(shared_asset))
        .route("/api/{*path}", any(api_not_found))
        .route("/", get(ui_root))
        .route("/{*path}", get(ui_path))
        .with_state(state)
}

fn error_response(err: anyhow::Error) -> Response {
    let msg = err.to_string();
    let code = msg.split(':').next().unwrap_or("error").trim().to_string();
    let status = match code.as_str() {
        "bad_request" | "bad_query" | "unknown_policy" => StatusCode::BAD_REQUEST,
        "unauthorized" => StatusCode::UNAUTHORIZED,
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
    serde_json::from_str::<Value>(body)
        .map_err(|e| anyhow!("bad_request: invalid JSON body: {e}"))
}

async fn healthz(State(state): State<Shared>) -> Json<Value> {
    let summary = {
        let guard = lock_app(&state).ok();
        match guard {
            Some(app) => app.status_summary().unwrap_or_else(|_| json!({"status": "degraded"})),
            None => json!({"status": "degraded"}),
        }
    };
    Json(health_payload(
        PORT_ID,
        json!({
            "summary": summary,
            "ui_assets": OwnAssets::iter().count(),
            "shared_ui_assets": port_ui::asset_count(),
            "fixture_hashes": fixture_hashes().iter().map(|(n, h, b)| json!({"name": n, "sha256": h, "bytes": b})).collect::<Vec<_>>()
        }),
    ))
}

async fn api_status(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.status_summary()))
}

async fn api_policy(State(_state): State<Shared>) -> Response {
    api_response(Ok(policy_json()))
}

async fn api_updated(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.updated()))
}

async fn api_snapshots(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.snapshots()))
}

async fn api_sets(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.sets()))
}

async fn api_cards(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        app.cards_list(
            query.get("q").map(|s| s.as_str()),
            query.get("rarity").map(|s| s.as_str()),
            query.get("color").map(|s| s.as_str()),
            query.get("legal").map(|s| s.as_str()),
            query.get("month").map(|s| s.as_str()),
        )
    }))
}

async fn api_card(State(state): State<Shared>, AxPath(name): AxPath<String>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.card_detail(&name)))
}

async fn api_legal(
    State(state): State<Shared>,
    AxPath(name): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        app.legality(
            &name,
            query.get("mode").map(|s| s.as_str()),
            query.get("policy").map(|s| s.as_str()),
            query.get("month").map(|s| s.as_str()),
        )
    }))
}

async fn api_legal_list(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        app.legal_list(
            query.get("mode").map(|s| s.as_str()),
            query.get("policy").map(|s| s.as_str()),
            query.get("month").map(|s| s.as_str()),
            query.get("rarity").map(|s| s.as_str()),
        )
    }))
}

async fn api_prices_table(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        app.prices_table(
            query.get("sort").map(|s| s.as_str()),
            query.get("currency").map(|s| s.as_str()),
            query.get("month").map(|s| s.as_str()),
        )
    }))
}

async fn api_trends(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        app.trends(
            query.get("card").map(|s| s.as_str()),
            query.get("currency").map(|s| s.as_str()),
        )
    }))
}

async fn api_history_card(
    State(state): State<Shared>,
    AxPath(name): AxPath<String>,
) -> Response {
    api_response(lock_app(&state).and_then(|app| app.history(&name)))
}

async fn api_history(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    match query.get("card") {
        Some(card) => api_response(lock_app(&state).and_then(|app| app.history(card))),
        None => status_response(StatusCode::BAD_REQUEST, "bad_request", "card query parameter is required"),
    }
}

async fn api_printings(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        app.printings(
            query.get("card").map(|s| s.as_str()),
            query.get("set").map(|s| s.as_str()),
        )
    }))
}

async fn api_check_deck(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    body: String,
) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        let trimmed = body.trim_start();
        let mut deck = body.clone();
        let mut mode = query.get("mode").cloned();
        let mut policy = query.get("policy").cloned();
        let mut month = query.get("month").cloned();
        if trimmed.starts_with('{') {
            let doc = parse_body(&body)?;
            deck = doc
                .get("deck")
                .and_then(Value::as_str)
                .or_else(|| doc.get("text").and_then(Value::as_str))
                .map(str::to_string)
                .ok_or_else(|| anyhow!("bad_request: deck is required"))?;
            if mode.is_none() {
                mode = doc.get("mode").and_then(Value::as_str).map(str::to_string);
            }
            if policy.is_none() {
                policy = doc.get("policy").and_then(Value::as_str).map(str::to_string);
            }
            if month.is_none() {
                month = doc.get("month").and_then(Value::as_str).map(str::to_string);
            }
        }
        app.check_deck(&deck, mode.as_deref(), policy.as_deref(), month.as_deref())
    }))
}

async fn api_refresh(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    body: String,
) -> Response {
    api_response(lock_app(&state).and_then(|mut app| {
        let mut month = query.get("month").cloned();
        let mut note = query.get("note").cloned();
        if !body.trim().is_empty() {
            let doc = parse_body(&body)?;
            if month.is_none() {
                month = doc.get("month").and_then(Value::as_str).map(str::to_string);
            }
            if note.is_none() {
                note = doc.get("note").and_then(Value::as_str).map(str::to_string);
            }
        }
        app.refresh(month.as_deref(), note.as_deref())
    }))
}

async fn api_admin_legality(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    body: String,
) -> Response {
    api_refresh(State(state), Query(query), body).await
}

async fn api_admin_update(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    body: String,
) -> Response {
    api_response(lock_app(&state).and_then(|mut app| {
        let doc = parse_body(&body)?;
        let (pricebook, month, source) = if doc.get("cards").is_some() {
            (
                doc.clone(),
                query
                    .get("month")
                    .cloned()
                    .or_else(|| doc.get("month").and_then(Value::as_str).map(str::to_string)),
                query
                    .get("source")
                    .cloned()
                    .unwrap_or_else(|| "http:admin/update".to_string()),
            )
        } else if let Some(pb) = doc.get("pricebook") {
            (
                pb.clone(),
                query
                    .get("month")
                    .cloned()
                    .or_else(|| doc.get("month").and_then(Value::as_str).map(str::to_string)),
                query
                    .get("source")
                    .cloned()
                    .or_else(|| doc.get("source").and_then(Value::as_str).map(str::to_string))
                    .unwrap_or_else(|| "http:admin/update".to_string()),
            )
        } else {
            return Err(anyhow!("bad_request: provide a pricebook object with cards array"));
        };
        let raw = serde_json::to_string(&pricebook)?;
        let imported = app.import_pricebook(&raw, &source)?;
        let refreshed = app.refresh(month.as_deref(), Some("admin update + monthly refresh"))?;
        Ok(json!({"imported": imported, "refresh": refreshed}))
    }))
}

async fn api_import_pricebook(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    body: String,
) -> Response {
    api_response(lock_app(&state).and_then(|mut app| {
        let source = query
            .get("source")
            .cloned()
            .unwrap_or_else(|| "http:import/pricebook".to_string());
        app.import_pricebook(&body, &source)
    }))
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
        app.import_pricebook(&body, &source)
    }))
}

async fn api_export(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.export_state()))
}

async fn api_template(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| Ok(app.pricebook_template())))
}

async fn api_imports(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| imports_list(&app.conn)))
}

async fn api_not_found() -> Response {
    status_response(StatusCode::NOT_FOUND, "not_found", "unknown API route")
}

async fn api_v2_schema(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.v2_schema()))
}

async fn api_v2_cards(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        let legal = query.get("legal").and_then(|v| match v.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" => Some(true),
            "0" | "false" | "no" => Some(false),
            _ => None,
        });
        app.v2_cards(query.get("q").map(|s| s.as_str()), legal)
    }))
}

async fn api_v2_card(State(state): State<Shared>, AxPath(name): AxPath<String>) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        let detail = app.card_detail(&name)?;
        let flag = detail["heirloom_legal"].as_i64().or_else(|| detail["heirloom_legal"].as_bool().map(|b| if b { 1 } else { 0 })).unwrap_or(0);
        Ok(json!({
            "id": detail["id"],
            "layout": detail["layout"],
            "name": detail["card"],
            "mana_cost": detail["mana_cost"],
            "cmc": detail["cmc"],
            "type": detail["type"],
            "text": detail["text"],
            "power": detail["power"],
            "toughness": detail["toughness"],
            "loyalty": detail["loyalty"],
            "image_name": detail["image_name"],
            "heirloom_legal": flag,
            "tix": detail["lowest_seen_across_sets"]["tix"],
            "usd": detail["lowest_seen_across_sets"]["usd"],
            "eur": detail["lowest_seen_across_sets"]["eur"],
            "v2": detail["live"]["v2"],
            "v1": detail["live"]["v1-mtgo"],
            "printings": detail["printings"],
            "history": detail["history"]
        }))
    }))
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
        None => status_response(StatusCode::NOT_FOUND, "not_found", &format!("asset {path} not found")),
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
        None => status_response(StatusCode::NOT_FOUND, "not_found", &format!("asset {path} not found")),
    }
}

async fn ui_root(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
) -> Response {
    render_ui(&state, "/", &query, raw.as_deref().unwrap_or(""))
}

async fn ui_path(
    State(state): State<Shared>,
    AxPath(path): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
    RawQuery(raw): RawQuery,
) -> Response {
    let full = format!("/{path}");
    render_ui(&state, &full, &query, raw.as_deref().unwrap_or(""))
}

fn render_ui(
    state: &Shared,
    path: &str,
    query: &HashMap<String, String>,
    raw_query: &str,
) -> Response {
    match lock_app(state).and_then(|mut app| app.render_page(path, query, raw_query)) {
        Ok((code, html)) => (
            StatusCode::from_u16(code).unwrap_or(StatusCode::OK),
            [(axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8")],
            html,
        )
            .into_response(),
        Err(e) => {
            let msg = e.to_string();
            if msg.starts_with("bad_request") {
                status_response(StatusCode::BAD_REQUEST, "bad_request", &msg)
            } else if msg.starts_with("card_not_found") || msg.starts_with("snapshot_not_found") {
                status_response(StatusCode::NOT_FOUND, msg.split(':').next().unwrap_or("not_found"), &msg)
            } else {
                error_response(e)
            }
        }
    }
}
