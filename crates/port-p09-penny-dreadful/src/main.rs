//! P09 — Penny Dreadful Tools parity port binary (CLI + HTTP + embedded UI).

use anyhow::{anyhow, Context, Result};
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use port_core::{health_payload, resolve_data_dir};
use rust_embed::RustEmbed;
use port_p09_penny_dreadful::{
    fixture_hashes, parse_mtgo_log, App, ADMIN_DEFAULT_TOKEN, PORT_ID,
};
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
    name = "port-p09-penny-dreadful",
    version,
    about = "Local clean-room Penny Dreadful Tools parity port (seasons, leagues, metagame, players, MTGO logs, bot verbs)"
)]
struct Cli {
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    #[arg(long, global = true)]
    headless: bool,
    #[arg(long, global = true)]
    admin_token: Option<String>,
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
        #[arg(long, default_value = "127.0.0.1:18109")]
        addr: String,
    },
    Status,
    Seasons,
    Season { season: String },
    Legal {
        card: String,
        #[arg(long)]
        season: Option<String>,
    },
    History { card: String },
    Rotation {
        #[arg(long)]
        date: Option<String>,
    },
    RotationChanges {
        #[arg(long)]
        season: Option<String>,
    },
    Leagues,
    League { id: i64 },
    Leaderboard {
        #[arg(long)]
        season: Option<i64>,
        #[arg(long)]
        competition: Option<i64>,
    },
    Trophies {
        #[arg(long)]
        season: Option<i64>,
        #[arg(long)]
        competition: Option<i64>,
        #[arg(long)]
        person: Option<String>,
    },
    Metagame {
        #[arg(long)]
        season: Option<i64>,
    },
    Archetypes,
    Archetype { id: String },
    Matchups {
        #[arg(long)]
        season: Option<i64>,
    },
    People,
    Person { name: String },
    Achievements {
        #[arg(long)]
        season: Option<i64>,
    },
    Decks,
    Deck { id: i64 },
    SubmitDeck {
        #[arg(long)]
        person: String,
        #[arg(long)]
        name: String,
        #[arg(long, value_delimiter = ',')]
        cards: Vec<String>,
        #[arg(long)]
        competition: Option<i64>,
        #[arg(long)]
        format: Option<String>,
    },
    Vote {
        deck_id: i64,
        #[arg(long)]
        person: String,
    },
    Comment {
        deck_id: i64,
        #[arg(long)]
        person: String,
        #[arg(long)]
        body: String,
    },
    Logs,
    LogMatch { id: i64 },
    LogStats,
    LogPlayer { name: String },
    AnalyzeLog { path: PathBuf },
    ImportLog {
        path: String,
        #[arg(long)]
        source: Option<String>,
    },
    Bot {
        verb: String,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    Search { q: String },
    Formats,
    Format { id: String },
    Scoreboard,
    Matches {
        #[arg(long)]
        season: Option<i64>,
        #[arg(long)]
        competition: Option<i64>,
    },
    Match { id: i64 },
    Export { file: PathBuf },
    Import {
        file: PathBuf,
        #[arg(long)]
        source: Option<String>,
    },
    Admin {
        #[command(subcommand)]
        action: AdminCommand,
    },
}

#[derive(Subcommand)]
enum AdminCommand {
    Ban {
        #[arg(long)]
        season: String,
        #[arg(long)]
        card: String,
        #[arg(long)]
        actor: Option<String>,
    },
    RetireDeck {
        deck_id: i64,
        #[arg(long)]
        actor: Option<String>,
    },
    DeleteComment {
        comment_id: i64,
        #[arg(long)]
        actor: Option<String>,
    },
    Actions,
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
    let token = cli
        .admin_token
        .clone()
        .or_else(|| std::env::var("PORT_P09_ADMIN_TOKEN").ok())
        .unwrap_or_else(|| ADMIN_DEFAULT_TOKEN.to_string());
    let mut app = App::open(&data_dir, &token)?;

    if let Some(path) = &cli.import {
        let raw = read_text(path)?;
        let source = format!("cli:--import:{}", path.display());
        print_json(&app.import_snapshot(&raw, &source)?);
    }
    if let Some(path) = &cli.export {
        let doc = app.export_state()?;
        if path.as_os_str() == "-" {
            print_json(&doc);
        } else {
            write_export(path, &doc)?;
            print_json(&json!({"exported": true, "file": path.display().to_string(), "bytes": doc.to_string().len()}));
        }
    }

    let had_global_io = cli.import.is_some() || cli.export.is_some();
    let command = match cli.command {
        Some(c) => c,
        None if had_global_io => return Ok(()),
        None => Command::Serve {
            addr: "127.0.0.1:18109".into(),
        },
    };
    match command {
        Command::Serve { addr } => {
            let shared: Shared = Arc::new(Mutex::new(app));
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(async move {
                let router = build_router(shared);
                let listener = tokio::net::TcpListener::bind(&addr).await?;
                eprintln!("port-p09-penny-dreadful listening on http://{addr}");
                axum::serve(listener, router).await?;
                Ok::<(), anyhow::Error>(())
            })?;
        }
        Command::Status => print_json(&app.status_summary()?),
        Command::Seasons => print_json(&app.seasons_summary()?),
        Command::Season { season } => print_json(&app.season_detail(&season)?),
        Command::Legal { card, season } => {
            let s = season.unwrap_or_else(|| "current".to_string());
            print_json(&app.card_status(&s, &card)?);
        }
        Command::History { card } => print_json(&app.card_history(&card)?),
        Command::Rotation { date } => print_json(&app.rotation(date.as_deref())?),
        Command::RotationChanges { season } => {
            print_json(&app.rotation_changes(season.as_deref())?)
        }
        Command::Leagues => print_json(&app.competitions()?),
        Command::League { id } => print_json(&app.competition_detail(id)?),
        Command::Leaderboard { season, competition } => {
            print_json(&app.leaderboard(season, competition)?)
        }
        Command::Trophies { season, competition, person } => {
            print_json(&app.trophies(season, competition, person.as_deref())?)
        }
        Command::Metagame { season } => print_json(&app.metagame(season)?),
        Command::Archetypes => print_json(&app.archetypes()?),
        Command::Archetype { id } => print_json(&app.archetype_detail(&id)?),
        Command::Matchups { season } => print_json(&app.matchups(season)?),
        Command::People => print_json(&app.people()?),
        Command::Person { name } => print_json(&app.person_detail(&name)?),
        Command::Achievements { season } => print_json(&app.achievements(season)?),
        Command::Decks => print_json(&app.list_decks()?),
        Command::Deck { id } => print_json(&app.deck_detail(id)?),
        Command::SubmitDeck { person, name, cards, competition, format } => {
            print_json(&app.submit_deck(&person, &name, &cards, competition, format.as_deref())?)
        }
        Command::Vote { deck_id, person } => print_json(&app.vote_deck(deck_id, &person)?),
        Command::Comment { deck_id, person, body } => {
            print_json(&app.add_comment(deck_id, &person, &body)?)
        }
        Command::Logs => print_json(&app.log_matches()?),
        Command::LogMatch { id } => print_json(&app.log_match_detail(id)?),
        Command::LogStats => print_json(&app.log_stats()?),
        Command::LogPlayer { name } => print_json(&app.log_player(&name)?),
        Command::AnalyzeLog { path } => {
            let raw = read_text(&path)?;
            print_json(&parse_mtgo_log(&raw));
        }
        Command::ImportLog { path, source } => {
            let raw = if path == "-" {
                let mut s = String::new();
                use std::io::Read;
                std::io::stdin().read_to_string(&mut s)?;
                s
            } else {
                read_text(Path::new(&path))?
            };
            let src = source.unwrap_or_else(|| format!("cli:import-log:{path}"));
            print_json(&app.import_log_text(&raw, &src)?);
        }
        Command::Bot { verb, args } => print_json(&app.bot_command(&verb, &args)?),
        Command::Search { q } => print_json(&app.search(&q)?),
        Command::Formats => print_json(&app.formats()?),
        Command::Format { id } => print_json(&app.format_detail(&id)?),
        Command::Scoreboard => print_json(&app.scoreboard()?),
        Command::Matches { season, competition } => {
            print_json(&app.matches(season, competition)?)
        }
        Command::Match { id } => print_json(&app.match_detail(id)?),
        Command::Export { file } => {
            let doc = app.export_state()?;
            if file.as_os_str() == "-" {
                print_json(&doc);
            } else {
                write_export(&file, &doc)?;
                print_json(&json!({"exported": true, "file": file.display().to_string(), "bytes": doc.to_string().len()}));
            }
        }
        Command::Import { file, source } => {
            let raw = read_text(&file)?;
            let src = source.unwrap_or_else(|| format!("cli:import:{}", file.display()));
            print_json(&app.import_snapshot(&raw, &src)?);
        }
        Command::Admin { action } => match action {
            AdminCommand::Ban { season, card, actor } => {
                print_json(&app.admin_ban(&season, &card, actor.as_deref().unwrap_or("cli-admin"))?)
            }
            AdminCommand::RetireDeck { deck_id, actor } => {
                print_json(&app.admin_retire_deck(deck_id, actor.as_deref().unwrap_or("cli-admin"))?)
            }
            AdminCommand::DeleteComment { comment_id, actor } => {
                print_json(&app.admin_delete_comment(comment_id, actor.as_deref().unwrap_or("cli-admin"))?)
            }
            AdminCommand::Actions => print_json(&app.admin_actions()?),
        },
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

fn write_export(path: &Path, doc: &Value) -> Result<()> {
    let text = serde_json::to_string_pretty(doc)?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(path, text).with_context(|| format!("write {}", path.display()))?;
    Ok(())
}

// ------------------------------------------------------------------- HTTP

fn build_router(state: Shared) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/api/status", get(api_status))
        .route("/api/seasons", get(api_seasons))
        .route("/api/seasons/{id}", get(api_season))
        .route("/api/seasons/{id}/legal", get(api_season_legal))
        .route("/api/legal/{card}", get(api_legal))
        .route("/api/history/{card}", get(api_history))
        .route("/api/rotation", get(api_rotation))
        .route("/api/rotation/changes", get(api_rotation_changes))
        .route("/api/leagues", get(api_leagues))
        .route("/api/leagues/{id}", get(api_league))
        .route("/api/leaderboard", get(api_leaderboard))
        .route("/api/trophies", get(api_trophies))
        .route("/api/scoreboard", get(api_scoreboard))
        .route("/api/matches", get(api_matches))
        .route("/api/match/{id}", get(api_match))
        .route("/api/metagame", get(api_metagame))
        .route("/api/archetypes", get(api_archetypes))
        .route("/api/archetypes/{id}", get(api_archetype))
        .route("/api/matchups", get(api_matchups))
        .route("/api/people", get(api_people))
        .route("/api/person/{name}", get(api_person))
        .route("/api/person/{name}/achievements", get(api_person_achievements))
        .route("/api/achievements", get(api_achievements))
        .route("/api/decks", get(api_decks).post(api_submit_deck))
        .route("/api/decks/{id}", get(api_deck))
        .route("/api/decks/{id}/vote", post(api_vote))
        .route("/api/decks/{id}/comments", get(api_comments).post(api_add_comment))
        .route("/api/logs/matches", get(api_log_matches))
        .route("/api/logs/matches/{id}", get(api_log_match))
        .route("/api/logs/stats", get(api_log_stats))
        .route("/api/logs/players/{name}", get(api_log_player))
        .route("/api/logs/import", post(api_log_import))
        .route("/api/bot/verbs", get(api_bot_verbs))
        .route("/api/bot/command", post(api_bot_command))
        .route("/api/search", get(api_search))
        .route("/api/formats", get(api_formats))
        .route("/api/formats/{id}", get(api_format))
        .route("/api/admin/actions", get(api_admin_actions))
        .route("/api/admin/ban", post(api_admin_ban))
        .route("/api/admin/retire-deck", post(api_admin_retire))
        .route("/api/admin/delete-comment", post(api_admin_delete_comment))
        .route("/api/export", get(api_export))
        .route("/api/import", post(api_import))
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
        "bad_request" | "bad_query" | "unknown_verb" => StatusCode::BAD_REQUEST,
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
    (code, Json(json!({"error": error, "code": code.as_u16(), "detail": detail}))).into_response()
}

fn lock_app(state: &Shared) -> Result<std::sync::MutexGuard<'_, App>> {
    state.lock().map_err(|_| anyhow!("lock_poisoned"))
}

fn parse_body(body: &str) -> Result<Value> {
    serde_json::from_str::<Value>(body).map_err(|e| anyhow!("bad_request: invalid JSON body: {e}"))
}

fn q_int(query: &HashMap<String, String>, key: &str) -> Result<Option<i64>> {
    match query.get(key) {
        None => Ok(None),
        Some(v) if v.trim().is_empty() => Ok(None),
        Some(v) => v
            .parse::<i64>()
            .map(Some)
            .map_err(|_| anyhow!("bad_request: {key} must be an integer")),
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

async fn api_seasons(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.seasons_summary()))
}

async fn api_season(State(state): State<Shared>, AxPath(id): AxPath<String>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.season_detail(&id)))
}

async fn api_season_legal(State(state): State<Shared>, AxPath(id): AxPath<String>) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        let doc = app.season_detail(&id)?;
        Ok(doc["legal"].clone())
    }))
}

async fn api_legal(
    State(state): State<Shared>,
    AxPath(card): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        let season = query
            .get("season")
            .cloned()
            .unwrap_or_else(|| "current".to_string());
        app.card_status(&season, &card)
    }))
}

async fn api_history(State(state): State<Shared>, AxPath(card): AxPath<String>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.card_history(&card)))
}

async fn api_rotation(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response(lock_app(&state).and_then(|app| app.rotation(query.get("date").map(|s| s.as_str()))))
}

async fn api_rotation_changes(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response(lock_app(&state).and_then(|app| app.rotation_changes(query.get("season").map(|s| s.as_str()))))
}

async fn api_leagues(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.competitions()))
}

async fn api_league(State(state): State<Shared>, AxPath(id): AxPath<String>) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        let id: i64 = id.parse().map_err(|_| anyhow!("competition_not_found: {id}"))?;
        app.competition_detail(id)
    }))
}

async fn api_leaderboard(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        let season = q_int(&query, "season")?;
        let competition = q_int(&query, "competition")?;
        app.leaderboard(season, competition)
    }))
}

async fn api_trophies(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        let season = q_int(&query, "season")?;
        let competition = q_int(&query, "competition")?;
        app.trophies(season, competition, query.get("person").map(|s| s.as_str()))
    }))
}

async fn api_scoreboard(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.scoreboard()))
}

async fn api_matches(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        let season = q_int(&query, "season")?;
        let competition = q_int(&query, "competition")?;
        app.matches(season, competition)
    }))
}

async fn api_match(State(state): State<Shared>, AxPath(id): AxPath<String>) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        let id: i64 = id.parse().map_err(|_| anyhow!("match_not_found: {id}"))?;
        app.match_detail(id)
    }))
}

async fn api_metagame(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        let season = q_int(&query, "season")?;
        app.metagame(season)
    }))
}

async fn api_archetypes(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.archetypes()))
}

async fn api_archetype(State(state): State<Shared>, AxPath(id): AxPath<String>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.archetype_detail(&id)))
}

async fn api_matchups(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        let season = q_int(&query, "season")?;
        app.matchups(season)
    }))
}

async fn api_people(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.people()))
}

async fn api_person(State(state): State<Shared>, AxPath(name): AxPath<String>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.person_detail(&name)))
}

async fn api_person_achievements(
    State(state): State<Shared>,
    AxPath(name): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        let season = q_int(&query, "season")?;
        let list = app.person_achievements(&name, season)?;
        Ok(json!({"person": name, "season": season, "count": list.len(), "achievements": list}))
    }))
}

async fn api_achievements(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        let season = q_int(&query, "season")?;
        app.achievements(season)
    }))
}

async fn api_decks(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.list_decks()))
}

async fn api_submit_deck(State(state): State<Shared>, body: String) -> Response {
    api_response(lock_app(&state).and_then(|mut app| {
        let doc = parse_body(&body)?;
        let person = doc["person"].as_str().ok_or_else(|| anyhow!("bad_request: person is required"))?;
        let name = doc["name"].as_str().ok_or_else(|| anyhow!("bad_request: name is required"))?;
        let cards: Vec<String> = doc["cards"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default();
        let competition_id = doc.get("competition_id").and_then(|v| v.as_i64());
        let format = doc.get("format").and_then(|v| v.as_str());
        app.submit_deck(person, name, &cards, competition_id, format)
    }))
}

async fn api_deck(State(state): State<Shared>, AxPath(id): AxPath<String>) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        let id: i64 = id.parse().map_err(|_| anyhow!("deck_not_found: {id}"))?;
        app.deck_detail(id)
    }))
}

async fn api_vote(
    State(state): State<Shared>,
    AxPath(id): AxPath<String>,
    body: String,
) -> Response {
    api_response(lock_app(&state).and_then(|mut app| {
        let id: i64 = id.parse().map_err(|_| anyhow!("deck_not_found: {id}"))?;
        let doc = parse_body(&body)?;
        let person = doc["person"].as_str().ok_or_else(|| anyhow!("bad_request: person is required"))?;
        app.vote_deck(id, person)
    }))
}

async fn api_comments(State(state): State<Shared>, AxPath(id): AxPath<String>) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        let id: i64 = id.parse().map_err(|_| anyhow!("deck_not_found: {id}"))?;
        let _ = app.deck_detail(id)?;
        let comments = app.comments(id)?;
        Ok(json!({"deck_id": id, "count": comments.len(), "comments": comments}))
    }))
}

async fn api_add_comment(
    State(state): State<Shared>,
    AxPath(id): AxPath<String>,
    body: String,
) -> Response {
    api_response(lock_app(&state).and_then(|mut app| {
        let id: i64 = id.parse().map_err(|_| anyhow!("deck_not_found: {id}"))?;
        let doc = parse_body(&body)?;
        let person = doc["person"].as_str().ok_or_else(|| anyhow!("bad_request: person is required"))?;
        let body = doc["body"].as_str().ok_or_else(|| anyhow!("bad_request: body is required"))?;
        app.add_comment(id, person, body)
    }))
}

async fn api_log_matches(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.log_matches()))
}

async fn api_log_match(State(state): State<Shared>, AxPath(id): AxPath<String>) -> Response {
    api_response(lock_app(&state).and_then(|app| {
        let id: i64 = id.parse().map_err(|_| anyhow!("log_match_not_found: {id}"))?;
        app.log_match_detail(id)
    }))
}

async fn api_log_stats(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.log_stats()))
}

async fn api_log_player(State(state): State<Shared>, AxPath(name): AxPath<String>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.log_player(&name)))
}

async fn api_log_import(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    body: String,
) -> Response {
    api_response(lock_app(&state).and_then(|mut app| {
        let trimmed = body.trim_start();
        let (text, default_source) = if trimmed.starts_with('{') {
            let doc: Value = serde_json::from_str(&body)
                .map_err(|e| anyhow!("bad_request: invalid JSON body: {e}"))?;
            if let Some(log) = doc.get("log").and_then(|v| v.as_str()) {
                (log.to_string(), "http:log".to_string())
            } else if let Some(path) = doc.get("path").and_then(|v| v.as_str()) {
                (fs::read_to_string(path).with_context(|| format!("read {path}"))?, format!("http:path:{path}"))
            } else {
                return Err(anyhow!("bad_request: provide raw log text, log or path"));
            }
        } else {
            (body, "http:log".to_string())
        };
        let source = query.get("source").cloned().unwrap_or(default_source);
        app.import_log_text(&text, &source)
    }))
}

async fn api_bot_verbs(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| Ok(app.bot_verbs())))
}

async fn api_bot_command(State(state): State<Shared>, body: String) -> Response {
    api_response(lock_app(&state).and_then(|mut app| {
        let doc = parse_body(&body)?;
        let verb = doc["verb"]
            .as_str()
            .or_else(|| doc["command"].as_str().and_then(|c| c.split_whitespace().next()))
            .ok_or_else(|| anyhow!("bad_request: verb is required"))?
            .to_string();
        let args: Vec<String> = if let Some(arr) = doc.get("args").and_then(|v| v.as_array()) {
            arr.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect()
        } else if let Some(s) = doc.get("args").and_then(|v| v.as_str()) {
            s.split_whitespace().map(|s| s.to_string()).collect()
        } else if let Some(s) = doc.get("text").and_then(|v| v.as_str()) {
            s.split_whitespace().skip(1).map(|s| s.to_string()).collect()
        } else if let Some(cmd) = doc.get("command").and_then(|v| v.as_str()) {
            cmd.split_whitespace().skip(1).map(|s| s.to_string()).collect()
        } else {
            Vec::new()
        };
        app.bot_command(&verb, &args)
    }))
}

async fn api_search(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    match query.get("q") {
        Some(q) => api_response(lock_app(&state).and_then(|app| app.search(q))),
        None => status_response(StatusCode::BAD_REQUEST, "bad_query", "q is required"),
    }
}

async fn api_formats(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.formats()))
}

async fn api_format(State(state): State<Shared>, AxPath(id): AxPath<String>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.format_detail(&id)))
}

async fn api_admin_actions(State(state): State<Shared>) -> Response {
    api_response(lock_app(&state).and_then(|app| app.admin_actions()))
}

fn check_admin(headers: &HeaderMap, app: &App) -> Result<String> {
    let token = headers
        .get("x-admin-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if token.is_empty() || token != app.admin_token {
        return Err(anyhow!("unauthorized: valid x-admin-token header required"));
    }
    Ok(headers
        .get("x-actor")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("http-admin")
        .to_string())
}

async fn api_admin_ban(
    State(state): State<Shared>,
    headers: HeaderMap,
    body: String,
) -> Response {
    api_response(lock_app(&state).and_then(|mut app| {
        let actor = check_admin(&headers, &app)?;
        let doc = parse_body(&body)?;
        let season = doc["season"]
            .as_str()
            .map(|s| s.to_string())
            .or_else(|| doc["season"].as_i64().map(|v| v.to_string()))
            .or_else(|| doc["season_id"].as_i64().map(|v| v.to_string()))
            .ok_or_else(|| anyhow!("bad_request: season is required"))?;
        let card = doc["card"].as_str().ok_or_else(|| anyhow!("bad_request: card is required"))?;
        app.admin_ban(&season, card, &actor)
    }))
}

async fn api_admin_retire(
    State(state): State<Shared>,
    headers: HeaderMap,
    body: String,
) -> Response {
    api_response(lock_app(&state).and_then(|mut app| {
        let actor = check_admin(&headers, &app)?;
        let doc = parse_body(&body)?;
        let id = doc["deck_id"]
            .as_i64()
            .or_else(|| doc["id"].as_i64())
            .ok_or_else(|| anyhow!("bad_request: deck_id is required"))?;
        app.admin_retire_deck(id, &actor)
    }))
}

async fn api_admin_delete_comment(
    State(state): State<Shared>,
    headers: HeaderMap,
    body: String,
) -> Response {
    api_response(lock_app(&state).and_then(|mut app| {
        let actor = check_admin(&headers, &app)?;
        let doc = parse_body(&body)?;
        let id = doc["comment_id"]
            .as_i64()
            .or_else(|| doc["id"].as_i64())
            .ok_or_else(|| anyhow!("bad_request: comment_id is required"))?;
        app.admin_delete_comment(id, &actor)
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
        let source = query.get("source").cloned().unwrap_or_else(|| "http:import".to_string());
        app.import_snapshot(&body, &source)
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

async fn ui_root(State(state): State<Shared>, Query(query): Query<HashMap<String, String>>) -> Response {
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
