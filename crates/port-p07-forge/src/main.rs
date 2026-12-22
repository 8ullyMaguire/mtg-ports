//! P07 — clean-room Forge game-mode parity port.
//!
//! Single lightweight Rust binary with `serve` (HTTP + WebSocket + embedded UI)
//! and `--headless` CLI operations. No JVM, no Java source or data copied;
//! every card/mode record comes from embedded clean-room fixtures or an
//! explicit user import. All state lives in SQLite under `--data-dir`.

mod fixtures;
mod modes;
mod rules;
mod store;
mod ui;

use anyhow::{anyhow, Result};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use futures_util::{SinkExt, StreamExt};
use port_core::{health_payload, resolve_data_dir};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;

use store::{ApiError, ApiResult, PORT_ID};

type Db = Arc<Mutex<Connection>>;

#[derive(Clone)]
struct AppState {
    db: Db,
    tx: broadcast::Sender<Value>,
    data_dir: PathBuf,
}

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

#[derive(ClapParser)]
#[command(
    name = "port-p07-forge",
    version,
    about = "Local clean-room Forge game-mode parity port (Rust rules core, no JVM)"
)]
struct Cli {
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    #[arg(long, global = true)]
    headless: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    Serve {
        #[arg(long, default_value = "127.0.0.1:18107")]
        addr: String,
    },
    Cards {
        #[command(subcommand)]
        cmd: CardsCmd,
    },
    Profile {
        #[command(subcommand)]
        cmd: ProfileCmd,
    },
    Shop {
        #[command(subcommand)]
        cmd: ShopCmd,
    },
    Quest {
        #[command(subcommand)]
        cmd: QuestCmd,
    },
    DuelList,
    Duel {
        scenario: String,
        #[arg(long)]
        seed: Option<u64>,
    },
    Puzzle {
        #[command(subcommand)]
        cmd: PuzzleCmd,
    },
    Tutorial {
        #[command(subcommand)]
        cmd: TutorialCmd,
    },
    Gauntlet {
        #[command(subcommand)]
        cmd: GauntletCmd,
    },
    Planar {
        #[command(subcommand)]
        cmd: PlanarCmd,
    },
    Variant {
        #[command(subcommand)]
        cmd: VariantCmd,
    },
    Ai {
        #[command(subcommand)]
        cmd: AiCmd,
    },
    Deck {
        #[command(subcommand)]
        cmd: DeckCmd,
    },
    Limited {
        #[command(subcommand)]
        cmd: LimitedCmd,
    },
    Replay {
        #[command(subcommand)]
        cmd: ReplayCmd,
    },
    Net {
        #[command(subcommand)]
        cmd: NetCmd,
    },
}

#[derive(Subcommand)]
enum CardsCmd {
    List {
        #[arg(long)]
        q: Option<String>,
        #[arg(long)]
        color: Option<String>,
        #[arg(long = "type")]
        card_type: Option<String>,
        #[arg(long)]
        rarity: Option<String>,
        #[arg(long)]
        limit: Option<usize>,
    },
    Get {
        key: String,
    },
    Import {
        file: PathBuf,
    },
}

#[derive(Subcommand)]
enum ProfileCmd {
    Show,
    Export {
        #[arg(long)]
        output: PathBuf,
    },
    Import {
        #[arg(long)]
        file: PathBuf,
    },
}

#[derive(Subcommand)]
enum ShopCmd {
    List,
    Buy { kind: String },
    Open { kind: String },
}

#[derive(Subcommand)]
enum QuestCmd {
    Status,
    CompleteEvent {
        event: String,
        #[arg(long, default_value = "win")]
        result: String,
    },
}

#[derive(Subcommand)]
enum PuzzleCmd {
    List,
    Show { id: String },
    Check {
        id: String,
        #[arg(long)]
        actions: String,
    },
}

#[derive(Subcommand)]
enum TutorialCmd {
    List,
    Show { id: String },
    Start { id: String },
    Step {
        id: String,
        #[arg(long)]
        action: String,
    },
}

#[derive(Subcommand)]
enum GauntletCmd {
    List,
    Show { id: String },
    Start {
        id: String,
        #[arg(long)]
        seed: Option<u64>,
    },
    PlayRound {
        run: String,
        #[arg(long, default_value = "win")]
        result: String,
    },
    Status { run: String },
    Trophies,
}

#[derive(Subcommand)]
enum PlanarCmd {
    List,
    Show { campaign: String },
    Start {
        campaign: String,
        #[arg(long)]
        seed: Option<u64>,
    },
    Status { run: String },
    Conquer {
        run: String,
        #[arg(long, default_value = "win")]
        result: String,
    },
    Move {
        run: String,
        #[arg(long)]
        to: String,
    },
}

#[derive(Subcommand)]
enum VariantCmd {
    List,
    Show { id: String },
    Start {
        id: String,
        #[arg(long, default_value = "Alice,Bob")]
        players: String,
        #[arg(long)]
        avatar: Option<String>,
        #[arg(long)]
        commander: Option<String>,
        #[arg(long)]
        seed: Option<u64>,
    },
    Status { game: String },
}

#[derive(Subcommand)]
enum AiCmd {
    Difficulties,
    ChooseAction {
        #[arg(long)]
        difficulty: String,
        #[arg(long)]
        state: String,
    },
    BuildDeck {
        #[arg(long)]
        colors: String,
        #[arg(long, default_value = "constructed")]
        format: String,
        #[arg(long, default_value_t = 1)]
        seed: u64,
    },
}

#[derive(Subcommand)]
enum DeckCmd {
    List,
    Create {
        name: String,
        #[arg(long, default_value = "constructed")]
        format: String,
    },
    Add {
        deck: String,
        card: String,
        #[arg(long, default_value_t = 1)]
        qty: i64,
    },
    Remove {
        deck: String,
        card: String,
        #[arg(long, default_value_t = 1)]
        qty: i64,
    },
    Show {
        deck: String,
    },
    Stats {
        deck: String,
    },
    Generate {
        name: String,
        #[arg(long)]
        colors: String,
        #[arg(long, default_value = "constructed")]
        format: String,
        #[arg(long, default_value_t = 1)]
        seed: u64,
    },
    Delete {
        deck: String,
    },
}

#[derive(Subcommand)]
enum LimitedCmd {
    Sealed {
        #[arg(long)]
        seed: u64,
        #[arg(long, default_value_t = 6)]
        packs: u32,
        #[arg(long, default_value = "starter")]
        pack_kind: String,
    },
    DraftCreate {
        #[arg(long)]
        seed: u64,
        #[arg(long, default_value_t = 2)]
        seats: u32,
        #[arg(long, default_value_t = 2)]
        packs: u32,
    },
    DraftStatus {
        draft: String,
    },
    DraftPick {
        draft: String,
        #[arg(long, default_value_t = 0)]
        seat: u32,
        #[arg(long)]
        card: String,
    },
}

#[derive(Subcommand)]
enum ReplayCmd {
    List,
    Show {
        replay: String,
    },
    Create {
        #[arg(long)]
        kind: String,
        #[arg(long)]
        session: String,
        #[arg(long)]
        title: Option<String>,
    },
    Export {
        replay: String,
        #[arg(long)]
        output: PathBuf,
        #[arg(long, default_value = "json")]
        format: String,
    },
    GameLog {
        #[arg(long)]
        session: Option<String>,
    },
}

#[derive(Subcommand)]
enum NetCmd {
    RoomCreate {
        name: String,
        #[arg(long)]
        host: String,
    },
    RoomList,
    RoomShow {
        room: String,
    },
    RoomJoin {
        room: String,
        #[arg(long)]
        user: String,
    },
    RoomSend {
        room: String,
        #[arg(long)]
        user: String,
        #[arg(long)]
        message: String,
    },
    RoomAction {
        room: String,
        #[arg(long)]
        user: String,
        #[arg(long)]
        action: String,
    },
}

// ---------------------------------------------------------------------------
// Entry point / CLI dispatch
// ---------------------------------------------------------------------------

fn main() {
    if let Err(err) = run() {
        eprintln!("error: {err:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    let _ = cli.headless;
    let data_dir = resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let conn = store::open_and_seed(&data_dir).map_err(|e| anyhow!("{e}"))?;
    let db: Db = Arc::new(Mutex::new(conn));
    let command = cli
        .command
        .unwrap_or(Command::Serve {
            addr: "127.0.0.1:18107".into(),
        });
    match command {
        Command::Serve { addr } => {
            let (tx, _) = broadcast::channel(512);
            let state = AppState {
                db,
                tx,
                data_dir: data_dir.clone(),
            };
            let app = router(state);
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(async move {
                let listener = tokio::net::TcpListener::bind(&addr).await?;
                eprintln!("port-p07-forge listening on http://{addr}");
                axum::serve(listener, app).await?;
                Ok::<(), anyhow::Error>(())
            })?;
        }
        other => {
            let conn = db.lock().unwrap();
            let value = dispatch(&conn, &data_dir, other).map_err(|e| anyhow!("{e}"))?;
            print_json(&value);
        }
    }
    Ok(())
}

fn print_json(value: &Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(value).unwrap_or_else(|_| "null".into())
    );
}

fn read_json_arg(input: &str) -> ApiResult<Value> {
    let trimmed = input.trim_start();
    let text = if !trimmed.starts_with('{') && !trimmed.starts_with('[') && Path::new(input).exists() {
        std::fs::read_to_string(input).map_err(|e| ApiError::bad(format!("read {input}: {e}")))?
    } else {
        input.to_string()
    };
    serde_json::from_str(&text).map_err(|e| ApiError::bad(format!("invalid JSON: {e}")))
}

fn dispatch(conn: &Connection, data_dir: &Path, cmd: Command) -> ApiResult<Value> {
    match cmd {
        Command::Serve { .. } => Err(ApiError::bad("serve is handled before dispatch")),
        Command::Cards { cmd } => match cmd {
            CardsCmd::List {
                q,
                color,
                card_type,
                rarity,
                limit,
            } => store::cards_search(
                conn,
                q.as_deref(),
                color.as_deref(),
                card_type.as_deref(),
                rarity.as_deref(),
                limit,
            ),
            CardsCmd::Get { key } => store::card_get(conn, &key),
            CardsCmd::Import { file } => store::cards_import(conn, data_dir, &file),
        },
        Command::Profile { cmd } => match cmd {
            ProfileCmd::Show => store::profile_show(conn),
            ProfileCmd::Export { output } => store::profile_export(conn, data_dir, &output),
            ProfileCmd::Import { file } => store::profile_import(conn, data_dir, &file),
        },
        Command::Shop { cmd } => match cmd {
            ShopCmd::List => store::shop_list(conn),
            ShopCmd::Buy { kind } => store::shop_buy(conn, &kind),
            ShopCmd::Open { kind } => store::shop_open(conn, &kind),
        },
        Command::Quest { cmd } => match cmd {
            QuestCmd::Status => store::quest_status(conn),
            QuestCmd::CompleteEvent { event, result } => {
                store::quest_complete_event(conn, &event, &result)
            }
        },
        Command::DuelList => {
            let scenarios = fixtures::scenarios();
            let list: Vec<Value> = scenarios
                .get("scenarios")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .map(|s| {
                            json!({
                                "id": s.get("id"),
                                "title": s.get("title"),
                                "gold_reward": s.get("gold_reward"),
                                "actions": s.get("actions").and_then(|x| x.as_array()).map(|x| x.len()),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            Ok(json!({"scenarios": list, "count": list.len()}))
        }
        Command::Duel { scenario, seed } => modes::duel_run(conn, &scenario, seed),
        Command::Puzzle { cmd } => match cmd {
            PuzzleCmd::List => modes::puzzle_list(conn),
            PuzzleCmd::Show { id } => modes::puzzle_show(conn, &id),
            PuzzleCmd::Check { id, actions } => {
                let value = read_json_arg(&actions)?;
                let actions = if value.is_object() && value.get("actions").is_some() {
                    value.get("actions").cloned().unwrap_or(json!([]))
                } else {
                    value
                };
                modes::puzzle_check(conn, &id, &actions)
            }
        },
        Command::Tutorial { cmd } => match cmd {
            TutorialCmd::List => modes::tutorial_list(conn),
            TutorialCmd::Show { id } => modes::tutorial_show(conn, &id),
            TutorialCmd::Start { id } => modes::tutorial_start(conn, &id),
            TutorialCmd::Step { id, action } => {
                let value = read_json_arg(&action)?;
                modes::tutorial_step(conn, &id, &value)
            }
        },
        Command::Gauntlet { cmd } => match cmd {
            GauntletCmd::List => modes::gauntlet_list(),
            GauntletCmd::Show { id } => modes::gauntlet_show(&id),
            GauntletCmd::Start { id, seed } => modes::gauntlet_start(conn, &id, seed),
            GauntletCmd::PlayRound { run, result } => {
                modes::gauntlet_play_round(conn, &run, &result)
            }
            GauntletCmd::Status { run } => modes::gauntlet_status(conn, &run),
            GauntletCmd::Trophies => modes::trophies_list(conn),
        },
        Command::Planar { cmd } => match cmd {
            PlanarCmd::List => modes::planar_list(),
            PlanarCmd::Show { campaign } => modes::planar_show(&campaign),
            PlanarCmd::Start { campaign, seed } => modes::planar_start(conn, &campaign, seed),
            PlanarCmd::Status { run } => modes::planar_status(conn, &run),
            PlanarCmd::Conquer { run, result } => modes::planar_conquer(conn, &run, &result),
            PlanarCmd::Move { run, to } => modes::planar_move(conn, &run, &to),
        },
        Command::Variant { cmd } => match cmd {
            VariantCmd::List => modes::variant_list(),
            VariantCmd::Show { id } => modes::variant_show(&id),
            VariantCmd::Start {
                id,
                players,
                avatar,
                commander,
                seed,
            } => modes::variant_start(
                conn,
                &id,
                &players,
                avatar.as_deref(),
                commander.as_deref(),
                seed,
            ),
            VariantCmd::Status { game } => modes::variant_status(conn, &game),
        },
        Command::Ai { cmd } => match cmd {
            AiCmd::Difficulties => modes::ai_difficulties(),
            AiCmd::ChooseAction { difficulty, state } => {
                let state = read_json_arg(&state)?;
                modes::ai_choose(&difficulty, &state)
            }
            AiCmd::BuildDeck {
                colors,
                format,
                seed,
            } => modes::ai_build_deck(conn, &colors, &format, seed),
        },
        Command::Deck { cmd } => match cmd {
            DeckCmd::List => modes::deck_list(conn),
            DeckCmd::Create { name, format } => modes::deck_create(conn, &name, &format),
            DeckCmd::Add { deck, card, qty } => modes::deck_add(conn, &deck, &card, qty),
            DeckCmd::Remove { deck, card, qty } => modes::deck_remove(conn, &deck, &card, qty),
            DeckCmd::Show { deck } => modes::deck_show(conn, &deck),
            DeckCmd::Stats { deck } => modes::deck_stats(conn, &deck),
            DeckCmd::Generate {
                name,
                colors,
                format,
                seed,
            } => modes::deck_generate(conn, &name, &colors, &format, seed),
            DeckCmd::Delete { deck } => modes::deck_delete(conn, &deck),
        },
        Command::Limited { cmd } => match cmd {
            LimitedCmd::Sealed {
                seed,
                packs,
                pack_kind,
            } => modes::limited_sealed(conn, seed, packs, &pack_kind),
            LimitedCmd::DraftCreate { seed, seats, packs } => {
                modes::draft_create(conn, seed, seats, packs)
            }
            LimitedCmd::DraftStatus { draft } => modes::draft_status(conn, &draft),
            LimitedCmd::DraftPick { draft, seat, card } => {
                modes::draft_pick(conn, &draft, seat, &card)
            }
        },
        Command::Replay { cmd } => match cmd {
            ReplayCmd::List => modes::replay_list(conn),
            ReplayCmd::Show { replay } => modes::replay_show(conn, &replay),
            ReplayCmd::Create {
                kind,
                session,
                title,
            } => modes::replay_create(
                conn,
                &kind,
                title.as_deref().unwrap_or(&format!("{kind} replay")),
                &session,
            ),
            ReplayCmd::Export {
                replay,
                output,
                format,
            } => modes::replay_export(conn, data_dir, &replay, &output, &format),
            ReplayCmd::GameLog { session } => modes::game_log_list(conn, session.as_deref()),
        },
        Command::Net { cmd } => match cmd {
            NetCmd::RoomCreate { name, host } => modes::net_room_create(conn, &name, &host),
            NetCmd::RoomList => modes::net_room_list(conn),
            NetCmd::RoomShow { room } => modes::net_room_show(conn, &room),
            NetCmd::RoomJoin { room, user } => modes::net_room_join(conn, &room, &user),
            NetCmd::RoomSend {
                room,
                user,
                message,
            } => modes::net_room_send(conn, &room, &user, "chat", &message),
            NetCmd::RoomAction {
                room,
                user,
                action,
            } => {
                let action = read_json_arg(&action)?;
                modes::net_room_action(conn, &room, &user, &action)
            }
        },
    }
}

// ---------------------------------------------------------------------------
// Helpers for HTTP handlers
// ---------------------------------------------------------------------------

fn api_response(result: ApiResult<Value>) -> Response {
    match result {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err(err) => err.into_response(),
    }
}

fn req_str(body: &Value, key: &str) -> ApiResult<String> {
    body.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| ApiError::bad(format!("missing string field {key}")))
}

fn opt_str(body: &Value, key: &str) -> Option<String> {
    body.get(key).and_then(|v| v.as_str()).map(|s| s.to_string())
}

fn opt_u64(body: &Value, key: &str) -> Option<u64> {
    body.get(key).and_then(|v| v.as_u64())
}

fn opt_i64(body: &Value, key: &str) -> Option<i64> {
    body.get(key).and_then(|v| v.as_i64())
}

// ---------------------------------------------------------------------------
// HTTP handlers
// ---------------------------------------------------------------------------

async fn healthz(State(state): State<AppState>) -> Json<Value> {
    let conn = state.db.lock().unwrap();
    let cards: i64 = conn
        .query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))
        .unwrap_or(0);
    let runs: i64 = conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM duel_runs) + (SELECT COUNT(*) FROM gauntlet_runs) + (SELECT COUNT(*) FROM planar_runs) + (SELECT COUNT(*) FROM variant_games) + (SELECT COUNT(*) FROM decks) + (SELECT COUNT(*) FROM drafts)",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);
    Json(health_payload(
        PORT_ID,
        json!({
            "cards": cards,
            "game_runs": runs,
            "fixtures": 11,
            "rules_core": "rust-rules-core",
            "java_runtime": false,
            "ui_assets": port_ui::asset_count(),
            "websocket": "/ws",
        }),
    ))
}

async fn http_cards_search(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let limit = q.get("limit").and_then(|v| v.parse::<usize>().ok());
    api_response(store::cards_search(
        &conn,
        q.get("q").map(|s| s.as_str()),
        q.get("color").map(|s| s.as_str()),
        q.get("type").map(|s| s.as_str()),
        q.get("rarity").map(|s| s.as_str()),
        limit,
    ))
}

async fn http_cards_import(
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let result = req_str(&body, "file").and_then(|file| {
        store::cards_import(&conn, &state.data_dir, Path::new(&file))
    });
    api_response(result)
}

async fn http_card_get(State(state): State<AppState>, AxPath(key): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    match store::card_get_raw(&conn, &key) {
        Ok(raw) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))],
            raw,
        )
            .into_response(),
        Err(err) => err.into_response(),
    }
}

async fn http_profile(State(state): State<AppState>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(store::profile_show(&conn))
}

async fn http_profile_export(
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let result = req_str(&body, "path").and_then(|path| {
        store::profile_export(&conn, &state.data_dir, Path::new(&path))
    });
    api_response(result)
}

async fn http_profile_import(
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let result = req_str(&body, "file").and_then(|file| {
        store::profile_import(&conn, &state.data_dir, Path::new(&file))
    });
    api_response(result)
}

async fn http_shop(State(state): State<AppState>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(store::shop_list(&conn))
}

async fn http_shop_buy(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(req_str(&body, "kind").and_then(|kind| store::shop_buy(&conn, &kind)))
}

async fn http_shop_open(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(req_str(&body, "kind").and_then(|kind| store::shop_open(&conn, &kind)))
}

async fn http_quest(State(state): State<AppState>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(store::quest_status(&conn))
}

async fn http_quest_complete(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let result = opt_str(&body, "result").unwrap_or_else(|| "win".into());
    api_response(store::quest_complete_event(&conn, &id, &result))
}

async fn http_puzzles(State(state): State<AppState>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(modes::puzzle_list(&conn))
}

async fn http_puzzle_show(State(state): State<AppState>, AxPath(id): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(modes::puzzle_show(&conn, &id))
}

async fn http_puzzle_check(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let actions = body.get("actions").cloned().unwrap_or(Value::Null);
    api_response(modes::puzzle_check(&conn, &id, &actions))
}

async fn http_tutorials(State(state): State<AppState>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(modes::tutorial_list(&conn))
}

async fn http_tutorial_show(State(state): State<AppState>, AxPath(id): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(modes::tutorial_show(&conn, &id))
}

async fn http_tutorial_start(State(state): State<AppState>, AxPath(id): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(modes::tutorial_start(&conn, &id))
}

async fn http_tutorial_step(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let action = body.get("action").cloned().unwrap_or(body);
    api_response(modes::tutorial_step(&conn, &id, &action))
}

async fn http_gauntlets() -> Response {
    api_response(modes::gauntlet_list())
}

async fn http_gauntlet_show(AxPath(id): AxPath<String>) -> Response {
    api_response(modes::gauntlet_show(&id))
}

async fn http_gauntlet_start(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(modes::gauntlet_start(&conn, &id, opt_u64(&body, "seed")))
}

async fn http_gauntlet_status(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(modes::gauntlet_status(&conn, &id))
}

async fn http_gauntlet_play(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let result = opt_str(&body, "result").unwrap_or_else(|| "win".into());
    api_response(modes::gauntlet_play_round(&conn, &id, &result))
}

async fn http_trophies(State(state): State<AppState>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(modes::trophies_list(&conn))
}

async fn http_planar_campaigns() -> Response {
    api_response(modes::planar_list())
}

async fn http_planar_campaign_show(AxPath(id): AxPath<String>) -> Response {
    api_response(modes::planar_show(&id))
}

async fn http_planar_start(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(modes::planar_start(&conn, &id, opt_u64(&body, "seed")))
}

async fn http_planar_status(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(modes::planar_status(&conn, &id))
}

async fn http_planar_conquer(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let result = opt_str(&body, "result").unwrap_or_else(|| "win".into());
    api_response(modes::planar_conquer(&conn, &id, &result))
}

async fn http_planar_move(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(req_str(&body, "to").and_then(|to| modes::planar_move(&conn, &id, &to)))
}

async fn http_variants() -> Response {
    api_response(modes::variant_list())
}

async fn http_variant_show(AxPath(id): AxPath<String>) -> Response {
    api_response(modes::variant_show(&id))
}

async fn http_variant_start(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let players = opt_str(&body, "players").unwrap_or_else(|| "Alice,Bob".into());
    let avatar = opt_str(&body, "avatar");
    let commander = opt_str(&body, "commander");
    api_response(modes::variant_start(
        &conn,
        &id,
        &players,
        avatar.as_deref(),
        commander.as_deref(),
        opt_u64(&body, "seed"),
    ))
}

async fn http_variant_game(State(state): State<AppState>, AxPath(id): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(modes::variant_status(&conn, &id))
}

async fn http_ai_difficulties() -> Response {
    api_response(modes::ai_difficulties())
}

async fn http_ai_choose(Json(body): Json<Value>) -> Response {
    let result = req_str(&body, "difficulty").and_then(|difficulty| {
        let state = body.get("state").cloned().unwrap_or(json!({}));
        modes::ai_choose(&difficulty, &state)
    });
    api_response(result)
}

async fn http_ai_build_deck(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = state.db.lock().unwrap();
    let result = req_str(&body, "colors").and_then(|colors| {
        let format = opt_str(&body, "format").unwrap_or_else(|| "constructed".into());
        modes::ai_build_deck(&conn, &colors, &format, opt_u64(&body, "seed").unwrap_or(1))
    });
    api_response(result)
}

async fn http_decks(State(state): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Response {
    let _ = q;
    let conn = state.db.lock().unwrap();
    api_response(modes::deck_list(&conn))
}

async fn http_deck_create(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = state.db.lock().unwrap();
    let result = req_str(&body, "name").and_then(|name| {
        let format = opt_str(&body, "format").unwrap_or_else(|| "constructed".into());
        modes::deck_create(&conn, &name, &format)
    });
    api_response(result)
}

async fn http_deck_show(State(state): State<AppState>, AxPath(id): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(modes::deck_show(&conn, &id))
}

async fn http_deck_delete(State(state): State<AppState>, AxPath(id): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(modes::deck_delete(&conn, &id))
}

async fn http_deck_add(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let result = (|| -> ApiResult<Value> {
        let card = req_str(&body, "card")?;
        let qty = opt_i64(&body, "qty").unwrap_or(1);
        modes::deck_add(&conn, &id, &card, qty)
    })();
    api_response(result)
}

async fn http_deck_remove(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let result = (|| -> ApiResult<Value> {
        let card = req_str(&body, "card")?;
        let qty = opt_i64(&body, "qty").unwrap_or(1);
        modes::deck_remove(&conn, &id, &card, qty)
    })();
    api_response(result)
}

async fn http_deck_stats(State(state): State<AppState>, AxPath(id): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(modes::deck_stats(&conn, &id))
}

async fn http_deck_generate(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = state.db.lock().unwrap();
    let result = (|| -> ApiResult<Value> {
        let name = opt_str(&body, "name").unwrap_or_else(|| "Generated Deck".into());
        let colors = req_str(&body, "colors")?;
        let format = opt_str(&body, "format").unwrap_or_else(|| "constructed".into());
        let seed = opt_u64(&body, "seed").unwrap_or(1);
        modes::deck_generate(&conn, &name, &colors, &format, seed)
    })();
    api_response(result)
}

async fn http_limited_sealed(
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let result = (|| -> ApiResult<Value> {
        let seed = opt_u64(&body, "seed").unwrap_or(1);
        let packs = opt_u64(&body, "packs").unwrap_or(6) as u32;
        let pack_kind = opt_str(&body, "pack_kind").unwrap_or_else(|| "starter".into());
        modes::limited_sealed(&conn, seed, packs, &pack_kind)
    })();
    api_response(result)
}

async fn http_draft_create(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = state.db.lock().unwrap();
    let seed = opt_u64(&body, "seed").unwrap_or(1);
    let seats = opt_u64(&body, "seats").unwrap_or(2) as u32;
    let packs = opt_u64(&body, "packs").unwrap_or(2) as u32;
    api_response(modes::draft_create(&conn, seed, seats, packs))
}

async fn http_draft_status(State(state): State<AppState>, AxPath(id): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(modes::draft_status(&conn, &id))
}

async fn http_draft_pick(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let result = (|| -> ApiResult<Value> {
        let seat = opt_u64(&body, "seat").unwrap_or(0) as u32;
        let card = opt_str(&body, "card").unwrap_or_else(|| "auto".into());
        modes::draft_pick(&conn, &id, seat, &card)
    })();
    api_response(result)
}

async fn http_duels() -> Response {
    let scenarios = fixtures::scenarios();
    let list: Vec<Value> = scenarios
        .get("scenarios")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|s| {
            json!({
                "id": s.get("id"),
                "title": s.get("title"),
                "gold_reward": s.get("gold_reward"),
                "players": s.get("players").and_then(|p| p.as_array()).map(|a| a.len()),
                "actions": s.get("actions").and_then(|a| a.as_array()).map(|a| a.len()),
            })
        })
        .collect();
    api_response(Ok(json!({"scenarios": list, "count": list.len()})))
}

async fn http_duel_run(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = state.db.lock().unwrap();
    let result = req_str(&body, "scenario")
        .and_then(|scenario| modes::duel_run(&conn, &scenario, opt_u64(&body, "seed")));
    api_response(result)
}

async fn http_replays(State(state): State<AppState>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(modes::replay_list(&conn))
}

async fn http_replay_create(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = state.db.lock().unwrap();
    let result = (|| -> ApiResult<Value> {
        let kind = req_str(&body, "kind")?;
        let session = req_str(&body, "session")?;
        let title = opt_str(&body, "title").unwrap_or_else(|| format!("{kind} replay"));
        modes::replay_create(&conn, &kind, &title, &session)
    })();
    api_response(result)
}

async fn http_replay_show(State(state): State<AppState>, AxPath(id): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(modes::replay_show(&conn, &id))
}

async fn http_replay_download(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
) -> Response {
    let conn = state.db.lock().unwrap();
    match modes::replay_show(&conn, &id) {
        Ok(value) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, HeaderValue::from_static("application/json")),
                (
                    header::CONTENT_DISPOSITION,
                    HeaderValue::from_str(&format!("attachment; filename=\"{id}.json\""))
                        .unwrap_or(HeaderValue::from_static("attachment")),
                ),
            ],
            value.to_string(),
        )
            .into_response(),
        Err(err) => err.into_response(),
    }
}

async fn http_replay_export_file(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let result = req_str(&body, "path").and_then(|path| {
        let format = opt_str(&body, "format").unwrap_or_else(|| "json".into());
        modes::replay_export(&conn, &state.data_dir, &id, Path::new(&path), &format)
    });
    api_response(result)
}

async fn http_game_log(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(modes::game_log_list(&conn, q.get("session").map(|s| s.as_str())))
}

async fn http_net_rooms(State(state): State<AppState>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(modes::net_room_list(&conn))
}

async fn http_net_room_create(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = state.db.lock().unwrap();
    let result = (|| -> ApiResult<Value> {
        let name = req_str(&body, "name")?;
        let host = req_str(&body, "host")?;
        modes::net_room_create(&conn, &name, &host)
    })();
    api_response(result)
}

async fn http_net_room_show(State(state): State<AppState>, AxPath(id): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(modes::net_room_show(&conn, &id))
}

async fn http_net_room_join(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(req_str(&body, "user").and_then(|user| modes::net_room_join(&conn, &id, &user)))
}

async fn http_net_messages(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(modes::net_room_messages(&conn, &id))
}

async fn http_net_send(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let result = (|| -> ApiResult<Value> {
        let user = req_str(&body, "user")?;
        let message = req_str(&body, "message")?;
        let kind = opt_str(&body, "kind").unwrap_or_else(|| "chat".into());
        modes::net_room_send(&conn, &id, &user, &kind, &message)
    })();
    api_response(result)
}

async fn http_net_action(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let result = (|| -> ApiResult<Value> {
        let user = req_str(&body, "user")?;
        let action = body.get("action").cloned().unwrap_or(Value::Null);
        modes::net_room_action(&conn, &id, &user, &action)
    })();
    api_response(result)
}

// ---------------------------------------------------------------------------
// WebSocket net rooms
// ---------------------------------------------------------------------------

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let user = query.get("user").cloned().unwrap_or_else(|| "guest".into());
    let room = query.get("room").cloned();
    ws.on_upgrade(move |socket| handle_ws(socket, state, user, room))
}

async fn handle_ws(
    socket: WebSocket,
    state: AppState,
    user: String,
    room: Option<String>,
) {
    let mut rx = state.tx.subscribe();
    let (mut sender, mut receiver) = socket.split();
    let hello = json!({
        "type": "hello",
        "port": PORT_ID,
        "user": user,
        "room": room,
        "websocket": "/ws",
    });
    let _ = sender.send(Message::Text(hello.to_string().into())).await;
    loop {
        tokio::select! {
            incoming = receiver.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        let value: Value = serde_json::from_str(text.as_str()).unwrap_or(Value::Null);
                        let action = value.get("action").and_then(|v| v.as_str()).unwrap_or("");
                        let reply = match action {
                            "ping" => json!({"type": "pong"}),
                            "chat" => {
                                let room_id = value.get("room").and_then(|v| v.as_str()).map(|s| s.to_string()).or_else(|| room.clone());
                                let msg = value.get("message").and_then(|v| v.as_str()).unwrap_or("").to_string();
                                let ws_user = value.get("user").and_then(|v| v.as_str()).map(|s| s.to_string()).unwrap_or_else(|| user.clone());
                                match room_id {
                                    Some(rid) => {
                                        let result = {
                                            let conn = state.db.lock().unwrap();
                                            modes::net_room_send(&conn, &rid, &ws_user, "chat", &msg)
                                        };
                                        match result {
                                            Ok(chat) => {
                                                let event = json!({"type": "chat", "room": rid, "user": ws_user, "message": msg, "chat": chat});
                                                let _ = state.tx.send(event);
                                                json!({"type": "ack", "action": "chat", "chat": chat})
                                            }
                                            Err(err) => json!({"type": "error", "error": err.code, "message": err.message}),
                                        }
                                    }
                                    None => json!({"type": "error", "error": "bad_request", "message": "room is required"}),
                                }
                            }
                            "action" => {
                                let room_id = value.get("room").and_then(|v| v.as_str()).map(|s| s.to_string()).or_else(|| room.clone());
                                let ws_user = value.get("user").and_then(|v| v.as_str()).map(|s| s.to_string()).unwrap_or_else(|| user.clone());
                                let action_value = value.get("action_value").cloned().unwrap_or(json!({"op": "end_turn"}));
                                match room_id {
                                    Some(rid) => {
                                        let result = {
                                            let conn = state.db.lock().unwrap();
                                            modes::net_room_action(&conn, &rid, &ws_user, &action_value)
                                        };
                                        match result {
                                            Ok(state_value) => {
                                                let event = json!({"type": "action", "room": rid, "user": ws_user, "action": action_value, "state": state_value});
                                                let _ = state.tx.send(event);
                                                json!({"type": "ack", "action": "action", "state": state_value})
                                            }
                                            Err(err) => json!({"type": "error", "error": err.code, "message": err.message}),
                                        }
                                    }
                                    None => json!({"type": "error", "error": "bad_request", "message": "room is required"}),
                                }
                            }
                            other => json!({"type": "error", "error": "bad_request", "message": format!("unknown websocket action {other}")}),
                        };
                        if sender.send(Message::Text(reply.to_string().into())).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        let _ = sender.send(Message::Pong(payload)).await;
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Err(_)) => break,
                    _ => {}
                }
            }
            event = rx.recv() => {
                match event {
                    Ok(value) => {
                        if sender.send(Message::Text(value.to_string().into())).await.is_err() {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Router / embedded UI
// ---------------------------------------------------------------------------

fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/ws", get(ws_handler))
        .route("/", get(http_ui))
        .route("/api/cards", get(http_cards_search))
        .route("/api/cards/import", post(http_cards_import))
        .route("/api/cards/{key}", get(http_card_get))
        .route("/api/profile", get(http_profile))
        .route("/api/profile/export", post(http_profile_export))
        .route("/api/profile/import", post(http_profile_import))
        .route("/api/shop", get(http_shop))
        .route("/api/shop/buy", post(http_shop_buy))
        .route("/api/shop/open", post(http_shop_open))
        .route("/api/quest", get(http_quest))
        .route("/api/quest/events/{id}/complete", post(http_quest_complete))
        .route("/api/puzzles", get(http_puzzles))
        .route("/api/puzzles/{id}", get(http_puzzle_show))
        .route("/api/puzzles/{id}/check", post(http_puzzle_check))
        .route("/api/tutorials", get(http_tutorials))
        .route("/api/tutorials/{id}", get(http_tutorial_show))
        .route("/api/tutorials/{id}/start", post(http_tutorial_start))
        .route("/api/tutorials/{id}/step", post(http_tutorial_step))
        .route("/api/gauntlets", get(http_gauntlets))
        .route("/api/gauntlets/{id}", get(http_gauntlet_show))
        .route("/api/gauntlets/{id}/start", post(http_gauntlet_start))
        .route("/api/gauntlet-runs/{id}", get(http_gauntlet_status))
        .route("/api/gauntlet-runs/{id}/play", post(http_gauntlet_play))
        .route("/api/trophies", get(http_trophies))
        .route("/api/planar/campaigns", get(http_planar_campaigns))
        .route("/api/planar/campaigns/{id}", get(http_planar_campaign_show))
        .route("/api/planar/campaigns/{id}/start", post(http_planar_start))
        .route("/api/planar-runs/{id}", get(http_planar_status))
        .route("/api/planar-runs/{id}/conquer", post(http_planar_conquer))
        .route("/api/planar-runs/{id}/move", post(http_planar_move))
        .route("/api/variants", get(http_variants))
        .route("/api/variants/{id}", get(http_variant_show))
        .route("/api/variants/{id}/start", post(http_variant_start))
        .route("/api/variant-games/{id}", get(http_variant_game))
        .route("/api/ai/difficulties", get(http_ai_difficulties))
        .route("/api/ai/choose", post(http_ai_choose))
        .route("/api/ai/build-deck", post(http_ai_build_deck))
        .route("/api/decks", get(http_decks).post(http_deck_create))
        .route("/api/decks/generate", post(http_deck_generate))
        .route("/api/decks/{id}", get(http_deck_show).delete(http_deck_delete))
        .route("/api/decks/{id}/cards", post(http_deck_add))
        .route("/api/decks/{id}/cards/remove", post(http_deck_remove))
        .route("/api/decks/{id}/stats", get(http_deck_stats))
        .route("/api/limited/sealed", post(http_limited_sealed))
        .route("/api/drafts", post(http_draft_create))
        .route("/api/drafts/{id}", get(http_draft_status))
        .route("/api/drafts/{id}/pick", post(http_draft_pick))
        .route("/api/duels", get(http_duels))
        .route("/api/duels/run", post(http_duel_run))
        .route("/api/replays", get(http_replays).post(http_replay_create))
        .route("/api/replays/{id}", get(http_replay_show))
        .route(
            "/api/replays/{id}/export",
            get(http_replay_download).post(http_replay_export_file),
        )
        .route("/api/game-log", get(http_game_log))
        .route(
            "/api/net/rooms",
            get(http_net_rooms).post(http_net_room_create),
        )
        .route("/api/net/rooms/{id}", get(http_net_room_show))
        .route("/api/net/rooms/{id}/join", post(http_net_room_join))
        .route("/api/net/rooms/{id}/messages", get(http_net_messages).post(http_net_send))
        .route("/api/net/rooms/{id}/action", post(http_net_action))
        .route("/{*path}", get(fallback_ui))
        .with_state(state)
}

async fn http_ui() -> Response {
    ui_response("")
}

async fn fallback_ui(AxPath(path): AxPath<String>) -> Response {
    if path == "api" || path.starts_with("api/") {
        return ApiError::not_found(format!("route /{path} not found")).into_response();
    }
    ui_response(&path)
}

fn ui_response(path: &str) -> Response {
    let normalized = path.trim_start_matches('/');
    if let Some((mime, bytes)) = port_ui::get(normalized) {
        let mut response = (StatusCode::OK, bytes).into_response();
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_str(&mime).unwrap_or(HeaderValue::from_static("application/octet-stream")),
        );
        return response;
    }
    let mut response = (StatusCode::OK, ui::INDEX_HTML).into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    response
}

#[cfg(test)]
mod tests;
