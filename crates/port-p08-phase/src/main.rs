//! P08 — lightweight standalone phase (phase-rs/phase) engine/server/client
//! parity surface. One binary: `serve` (HTTP + WebSocket + embedded UI) and
//! `--headless` CLI verbs over embedded phase compatibility fixtures and
//! SQLite under `--data-dir`. No Java/Node/Python runtime and no network.

#![recursion_limit = "256"]
// Parity helper surface shared with fixtures/tests; not every helper is called from main.
#![allow(dead_code)]
mod codec;
mod engine;
mod fixtures;
mod wire;

use anyhow::{anyhow, Context, Result};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use futures_util::stream::SplitSink;
use futures_util::{SinkExt, StreamExt};
use port_core::{health_payload, open_db, record_provenance, resolve_data_dir, sha256_hex};
use rusqlite::{params, Connection, OptionalExtension};
use rust_embed::RustEmbed;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::broadcast;

const PORT_ID: &str = "p08-phase";
const MIGRATION: (&str, &str) = ("0001_init", include_str!("../migrations/0001_init.sql"));
const DEFAULT_ADDR: &str = "127.0.0.1:18008";
const PROTOCOL_VERSION: u32 = 159;
const LOBBY_PROTOCOL_VERSION: u32 = 16;
const BUILD_COMMIT: &str = "7b2e7ba";
const SERVER_VERSION: &str = "0.148.0-parity";
const MAX_WS_JSON_BYTES: usize = 4 * 1024 * 1024;

static COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(RustEmbed)]
#[folder = "assets/"]
struct CrateAssets;

type Db = Arc<Mutex<Connection>>;

#[derive(Clone)]
struct AppState {
    db: Db,
    tx: broadcast::Sender<Value>,
    data_dir: PathBuf,
    mode: String,
    single_user: bool,
    public_url: Option<String>,
    allowed_origin: Option<String>,
}

// ---------------------------------------------------------------------------
// CLI definitions
// ---------------------------------------------------------------------------

#[derive(ClapParser)]
#[command(
    name = "port-p08-phase",
    version,
    about = "Standalone phase.rs parity surface (fixture-backed engine/server/client)"
)]
struct Cli {
    /// Data directory for SQLite, provenance and exports.
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    /// Accepted for headless automation; all non-serve commands are headless.
    #[arg(long, global = true)]
    headless: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Run the HTTP + WebSocket server and embedded UI.
    Serve {
        #[arg(long, default_value = DEFAULT_ADDR)]
        addr: String,
        /// phase-server style `--port` alias (combined with --bind).
        #[arg(short, long)]
        port: Option<u16>,
        /// phase-server style `--bind` alias.
        #[arg(long)]
        bind: Option<String>,
        /// Full | LobbyOnly | SingleUser.
        #[arg(long, default_value = "full")]
        mode: String,
        #[arg(long)]
        lobby_only: bool,
        #[arg(long)]
        single_user: bool,
        #[arg(long)]
        allowed_origin: Option<String>,
        #[arg(long)]
        no_data_download: bool,
        #[arg(long)]
        cors_origin: Option<String>,
        #[arg(long)]
        public_url: Option<String>,
        #[arg(long)]
        exit_on_stdin_close: bool,
    },
    /// Verify/list embedded phase compatibility fixtures.
    Compat {
        #[command(subcommand)]
        cmd: CompatCmd,
    },
    /// Card registry and phase card export validation/import.
    Cards {
        #[command(subcommand)]
        cmd: CardsCmd,
    },
    /// Parser/AST support probes over the compact pinned probe fixture.
    Probe {
        #[command(subcommand)]
        cmd: ProbeCmd,
    },
    /// Coverage report surface (partial probe fixture, no full-corpus claim).
    #[command(alias = "coverage-report")]
    Coverage {
        #[command(subcommand)]
        cmd: CoverageCmd,
    },
    /// State codec: exact JSON hashes, FULL/DELTA frames.
    Codec {
        #[command(subcommand)]
        cmd: CodecCmd,
    },
    /// Headless game/lobby verbs (server parity).
    Game {
        #[command(subcommand)]
        cmd: GameCmd,
    },
    /// Headless client verbs (client parity).
    Client {
        #[command(subcommand)]
        cmd: ClientCmd,
    },
    /// Replay share/get/export/import.
    Replay {
        #[command(subcommand)]
        cmd: ReplayCmd,
    },
    /// phase `deck-check` compatible request/response batch.
    #[command(name = "deck-check")]
    DeckCheck {
        export: PathBuf,
        requests: PathBuf,
    },
    /// Summarize parser gaps from the probe fixture (or a supplied probe JSON).
    #[command(name = "parser-gap-analyzer")]
    ParserGapAnalyzer { file: Option<PathBuf> },
}

#[derive(Subcommand)]
enum CompatCmd {
    Verify,
    List,
}

#[derive(Subcommand)]
enum CardsCmd {
    #[command(alias = "card-data-validate")]
    Validate { file: PathBuf },
    Import {
        file: PathBuf,
        #[arg(long)]
        source: Option<String>,
    },
    Search {
        q: String,
        #[arg(long)]
        json: bool,
    },
    Get { name: String },
    List,
}

#[derive(Subcommand)]
enum ProbeCmd {
    List,
    Card { name: String },
    Matrix {
        /// Optional file with one card name per line.
        #[arg(long)]
        cards: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum CoverageCmd {
    Report {
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum CodecCmd {
    Hash { file: PathBuf },
    Full {
        file: PathBuf,
        #[arg(long, default_value_t = 0)]
        revision: u64,
    },
    Delta {
        base: PathBuf,
        next: PathBuf,
        #[arg(long)]
        base_revision: u64,
        #[arg(long)]
        revision: u64,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    Apply {
        base: PathBuf,
        frame: PathBuf,
        #[arg(long)]
        base_revision: u64,
    },
}

#[derive(Subcommand)]
enum GameCmd {
    New {
        #[arg(long, default_value_t = 42)]
        seed: u64,
        #[arg(long)]
        name: Option<String>,
    },
    Join {
        code: String,
        #[arg(long)]
        name: Option<String>,
    },
    List,
    Show {
        code: String,
        #[arg(long, default_value_t = 0)]
        viewer: u32,
        #[arg(long)]
        token: Option<String>,
    },
    Action {
        code: String,
        #[arg(long)]
        seat: u32,
        #[arg(long)]
        token: String,
        /// Action JSON, or `pass` for PassPriority.
        action: String,
    },
    Export {
        code: String,
        #[arg(long)]
        token: String,
        #[arg(long)]
        file: Option<PathBuf>,
    },
    Import {
        file: PathBuf,
        #[arg(long)]
        code: Option<String>,
    },
    ReplayShare {
        code: String,
    },
}

#[derive(Subcommand)]
enum ClientCmd {
    New {
        #[arg(long, default_value_t = 42)]
        seed: u64,
    },
    Join { code: String },
    State {
        code: String,
        #[arg(long, default_value_t = 0)]
        viewer: u32,
    },
    Action {
        code: String,
        #[arg(long)]
        seat: u32,
        #[arg(long)]
        token: String,
        action: String,
    },
    Export {
        code: String,
        #[arg(long)]
        token: String,
        #[arg(long)]
        file: Option<PathBuf>,
    },
    Import {
        file: PathBuf,
        #[arg(long)]
        code: Option<String>,
    },
    Replay { code: String },
    Search { q: String },
    Probe { name: String },
}

#[derive(Subcommand)]
enum ReplayCmd {
    List,
    Get { token: String },
    Export {
        token: String,
        file: PathBuf,
    },
    Import {
        file: PathBuf,
    },
}

// ---------------------------------------------------------------------------
// Errors and API helpers
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct AppError {
    status: StatusCode,
    code: &'static str,
    message: String,
    reason: Option<String>,
}

type ApiResult<T> = Result<T, AppError>;

fn bad(message: impl Into<String>) -> AppError {
    AppError {
        status: StatusCode::BAD_REQUEST,
        code: "bad_request",
        message: message.into(),
        reason: None,
    }
}

fn unauthorized(message: impl Into<String>) -> AppError {
    AppError {
        status: StatusCode::UNAUTHORIZED,
        code: "unauthorized",
        message: message.into(),
        reason: None,
    }
}

fn forbidden(message: impl Into<String>) -> AppError {
    AppError {
        status: StatusCode::FORBIDDEN,
        code: "forbidden",
        message: message.into(),
        reason: None,
    }
}

fn not_found(message: impl Into<String>) -> AppError {
    AppError {
        status: StatusCode::NOT_FOUND,
        code: "not_found",
        message: message.into(),
        reason: None,
    }
}

fn conflict(message: impl Into<String>) -> AppError {
    AppError {
        status: StatusCode::CONFLICT,
        code: "conflict",
        message: message.into(),
        reason: None,
    }
}

fn internal(message: impl Into<String>) -> AppError {
    AppError {
        status: StatusCode::INTERNAL_SERVER_ERROR,
        code: "internal_error",
        message: message.into(),
        reason: None,
    }
}

impl From<rusqlite::Error> for AppError {
    fn from(err: rusqlite::Error) -> Self {
        internal(err.to_string())
    }
}

impl From<serde_json::Error> for AppError {
    fn from(err: serde_json::Error) -> Self {
        bad(err.to_string())
    }
}

impl From<anyhow::Error> for AppError {
    fn from(err: anyhow::Error) -> Self {
        internal(err.to_string())
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let status = self.status;
        let mut body = json!({
            "error": self.code,
            "message": self.message,
            "status": status.as_u16(),
        });
        if let Some(reason) = self.reason {
            body["reason"] = json!(reason);
        }
        (status, Json(body)).into_response()
    }
}

fn api_anyhow<T>(result: ApiResult<T>) -> Result<T> {
    result.map_err(|e| anyhow!("{}: {}", e.code, e.message))
}

fn api_response(result: ApiResult<Value>) -> Response {
    match result {
        Ok(value) => Json(value).into_response(),
        Err(err) => err.into_response(),
    }
}

// ---------------------------------------------------------------------------
// Small deterministic helpers
// ---------------------------------------------------------------------------

fn now_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

fn new_token(prefix: &str) -> String {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let seed = format!("{prefix}:{n}:{}:{}", std::process::id(), now_nanos());
    sha256_hex(seed.as_bytes())[..32].to_string()
}

fn new_game_code(conn: &Connection) -> String {
    for _ in 0..32 {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let seed = format!("game:{n}:{}:{}", std::process::id(), now_nanos());
        let code = sha256_hex(seed.as_bytes())[..6].to_uppercase();
        let exists: Option<String> = conn
            .query_row("SELECT code FROM games WHERE code = ?1", [&code], |r| r.get(0))
            .ok();
        if exists.is_none() {
            return code;
        }
    }
    format!("P08{:03}", COUNTER.fetch_add(1, Ordering::Relaxed) % 1000)
}

// ---------------------------------------------------------------------------
// DB operations
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct GameRow {
    code: String,
    mode: String,
    revision: u64,
    state: Value,
    host_token: String,
    started: bool,
}

fn load_game(conn: &Connection, code: &str) -> ApiResult<GameRow> {
    let row = conn
        .query_row(
            "SELECT code, mode, revision, state_json, host_token, started FROM games WHERE code = ?1",
            [code],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, i64>(5)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| not_found(format!("game {code} not found")))?;
    let state: Value = serde_json::from_str(&row.3)
        .map_err(|err| internal(format!("stored game state is invalid: {err}")))?;
    Ok(GameRow {
        code: row.0,
        mode: row.1,
        revision: row.2.max(0) as u64,
        state,
        host_token: row.4,
        started: row.5 != 0,
    })
}

fn verify_player(conn: &Connection, code: &str, seat: u32, token: &str) -> ApiResult<()> {
    let stored: Option<String> = conn
        .query_row(
            "SELECT token FROM players WHERE code = ?1 AND seat = ?2",
            params![code, seat],
            |row| row.get(0),
        )
        .optional()?;
    match stored {
        Some(t) if t == token => Ok(()),
        Some(_) => Err(unauthorized("player token does not match seat")),
        None => Err(unauthorized("player seat has not joined this game")),
    }
}

fn player_names(state: &Value) -> Vec<String> {
    (0..2)
        .map(|seat| engine::player_name(state, seat))
        .collect()
}

fn create_game_db(conn: &Connection, seed: u64, mode: &str, name: &str) -> ApiResult<Value> {
    let code = new_game_code(conn);
    let token = new_token("host");
    let state = engine::new_game(seed, Some([name.to_string(), "player-1".to_string()]))
        .map_err(|e| bad(e.to_string()))?;
    let state_json = serde_json::to_string(&state)?;
    conn.execute(
        "INSERT INTO games(code, mode, revision, seed, state_json, host_token, started)
         VALUES (?1, ?2, 0, ?3, ?4, ?5, 0)",
        params![code, mode, seed as i64, state_json, token],
    )?;
    conn.execute(
        "INSERT INTO players(code, seat, name, token) VALUES (?1, 0, ?2, ?3)",
        params![code, name, token],
    )?;
    let view = engine::filter_state_for_viewer(&state, 0);
    Ok(json!({
        "game_code": code,
        "code": code,
        "mode": mode,
        "player_id": 0,
        "seat": 0,
        "player_token": token,
        "revision": 0,
        "state": view,
        "legal_actions": engine::legal_actions(&state, 0),
        "state_hash": engine::state_digest(&view),
        "player_names": player_names(&state),
    }))
}

fn join_game_db(conn: &Connection, code: &str, name: Option<&str>) -> ApiResult<Value> {
    let row = load_game(conn, code)?;
    if row.mode == "LobbyOnly" {
        return Err(conflict("LobbyOnly server does not run game state"));
    }
    let existing: Option<String> = conn
        .query_row(
            "SELECT token FROM players WHERE code = ?1 AND seat = 1",
            [code],
            |r| r.get(0),
        )
        .optional()?;
    if existing.is_some() {
        return Err(conflict("game already has two seats"));
    }
    let token = new_token("seat1");
    let seat_name = name.unwrap_or("player-1");
    let mut state = row.state;
    state["players"][1]["name"] = json!(seat_name);
    let state_json = serde_json::to_string(&state)?;
    conn.execute(
        "UPDATE games SET state_json = ?1, started = 1, updated_at = datetime('now') WHERE code = ?2",
        params![state_json, code],
    )?;
    conn.execute(
        "INSERT INTO players(code, seat, name, token) VALUES (?1, 1, ?2, ?3)",
        params![code, seat_name, token],
    )?;
    let view = engine::filter_state_for_viewer(&state, 1);
    Ok(json!({
        "game_code": code,
        "player_id": 1,
        "seat": 1,
        "player_token": token,
        "revision": row.revision,
        "state": view,
        "legal_actions": engine::legal_actions(&state, 1),
        "state_hash": engine::state_digest(&view),
        "player_names": player_names(&state),
    }))
}

fn game_state_response(
    conn: &Connection,
    code: &str,
    viewer: u32,
    token: Option<&str>,
) -> ApiResult<Value> {
    let row = load_game(conn, code)?;
    if let Some(token) = token {
        verify_player(conn, code, viewer, token)?;
    }
    let view = engine::filter_state_for_viewer(&row.state, viewer);
    Ok(json!({
        "game_code": row.code,
        "mode": row.mode,
        "revision": row.revision,
        "started": row.started,
        "your_player": viewer,
        "state": view,
        "legal_actions": engine::legal_actions(&row.state, viewer),
        "state_hash": engine::state_digest(&view),
        "full_state_hash": engine::state_digest(&row.state),
        "player_names": player_names(&row.state),
    }))
}

fn action_game_db(
    conn: &Connection,
    code: &str,
    seat: u32,
    token: &str,
    action: &Value,
    tx: Option<&broadcast::Sender<Value>>,
) -> ApiResult<Value> {
    let row = load_game(conn, code)?;
    if row.mode == "LobbyOnly" {
        return Err(conflict("LobbyOnly server does not run game state"));
    }
    verify_player(conn, code, seat, token)?;
    let mut state = row.state;
    let events = engine::apply_action(&mut state, seat, action).map_err(|rejection| AppError {
        status: StatusCode::BAD_REQUEST,
        code: "action_rejected",
        message: rejection.message.clone(),
        reason: Some(rejection.code.to_string()),
    })?;
    let revision = row.revision + 1;
    let state_json = serde_json::to_string(&state)?;
    let full_hash = engine::state_digest(&state);
    let view = engine::filter_state_for_viewer(&state, seat);
    let result = json!({
        "revision": revision,
        "state_hash": engine::state_digest(&view),
        "full_state_hash": full_hash,
        "events": events,
    });
    let db_tx = conn.unchecked_transaction()?;
    db_tx.execute(
        "UPDATE games SET revision = ?1, state_json = ?2, updated_at = datetime('now') WHERE code = ?3",
        params![revision as i64, state_json, code],
    )?;
    db_tx.execute(
        "INSERT INTO actions(code, seat, revision, action_json, result_json)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![code, seat, revision as i64, action.to_string(), result.to_string()],
    )?;
    db_tx.commit()?;
    if let Some(tx) = tx {
        let _ = tx.send(json!({"type": "game_changed", "game_code": code, "revision": revision}));
    }
    Ok(json!({
        "game_code": code,
        "revision": revision,
        "seat": seat,
        "state": view,
        "legal_actions": engine::legal_actions(&state, seat),
        "state_hash": engine::state_digest(&view),
        "full_state_hash": full_hash,
        "events": events,
    }))
}

fn list_games_json(conn: &Connection) -> ApiResult<Value> {
    let mut stmt = conn.prepare(
        "SELECT g.code, g.mode, g.revision, g.started, g.created_at, g.updated_at,
                (SELECT COUNT(*) FROM players p WHERE p.code = g.code)
         FROM games g ORDER BY g.created_at, g.code",
    )?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, i64>(6)?,
            ))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let games: Vec<Value> = rows
        .into_iter()
        .map(|(code, mode, revision, started, created_at, updated_at, players)| {
            json!({
                "game_code": code,
                "code": code,
                "mode": mode,
                "revision": revision,
                "started": started != 0,
                "current_players": players,
                "max_players": 2,
                "created_at": created_at,
                "updated_at": updated_at,
            })
        })
        .collect();
    Ok(json!({"count": games.len(), "games": games}))
}

fn export_game_db(conn: &Connection, code: &str, token: &str) -> ApiResult<Value> {
    let row = load_game(conn, code)?;
    if token != row.host_token {
        return Err(unauthorized("only the host token can export authoritative state"));
    }
    Ok(json!({
        "format": "phase-authoritative-state-v1",
        "game_code": row.code,
        "mode": row.mode,
        "revision": row.revision,
        "state": row.state,
        "state_hash": engine::state_digest(&row.state),
        "phase_source_pin": fixtures::PHASE_SOURCE_PIN,
    }))
}

fn validate_state_shape(state: &Value) -> ApiResult<()> {
    if !state.is_object() {
        return Err(bad("imported state must be a JSON object"));
    }
    let turn = state.get("turn_number").and_then(Value::as_u64);
    let players = state.get("players").and_then(Value::as_array);
    let objects = state.get("objects").and_then(Value::as_object);
    let waiting = state
        .get("waiting_for")
        .and_then(|w| w.get("type"))
        .and_then(Value::as_str);
    if turn.is_none() || players.map(|p| p.len()).unwrap_or(0) < 2 || objects.is_none() || waiting.is_none() {
        return Err(bad(
            "imported state needs turn_number, two players, objects and waiting_for.type",
        ));
    }
    Ok(())
}

fn import_game_db(conn: &Connection, body: &Value, code_override: Option<&str>) -> ApiResult<Value> {
    let state = if let Some(state) = body.get("state") {
        state.clone()
    } else {
        body.clone()
    };
    validate_state_shape(&state)?;
    let revision = body
        .get("revision")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let actual_hash = engine::state_digest(&state);
    if let Some(expected) = body.get("state_hash").and_then(Value::as_str) {
        if expected != actual_hash {
            return Err(bad(format!(
                "imported state_hash mismatch: expected {expected}, computed {actual_hash}"
            )));
        }
    }
    let code = code_override
        .map(str::to_string)
        .or_else(|| body.get("game_code").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_else(|| new_game_code(conn));
    let state_json = serde_json::to_string(&state)?;
    let seed = state.get("rng_seed").and_then(Value::as_u64).unwrap_or(0) as i64;
    let existing = load_game(conn, &code).ok();
    if existing.is_some() {
        conn.execute(
            "UPDATE games SET revision = ?1, state_json = ?2, updated_at = datetime('now') WHERE code = ?3",
            params![revision as i64, state_json, code],
        )?;
    } else {
        let host_token = new_token("host");
        let name = engine::player_name(&state, 0);
        conn.execute(
            "INSERT INTO games(code, mode, revision, seed, state_json, host_token, started)
             VALUES (?1, 'Full', ?2, ?3, ?4, ?5, 1)",
            params![code, revision as i64, seed, state_json, host_token],
        )?;
        conn.execute(
            "INSERT OR REPLACE INTO players(code, seat, name, token) VALUES (?1, 0, ?2, ?3)",
            params![code, name, host_token],
        )?;
    }
    Ok(json!({
        "game_code": code,
        "revision": revision,
        "state_hash": actual_hash,
        "imported": true,
    }))
}

fn share_replay_db(conn: &Connection, code: &str) -> ApiResult<Value> {
    let row = load_game(conn, code)?;
    let mut stmt = conn.prepare(
        "SELECT revision, seat, action_json, result_json FROM actions
         WHERE code = ?1 ORDER BY revision, id",
    )?;
    let rows = stmt
        .query_map([code], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut frames = Vec::new();
    for (revision, seat, action_json, result_json) in rows {
        frames.push(json!({
            "revision": revision,
            "seat": seat,
            "action": serde_json::from_str::<Value>(&action_json)?,
            "result": serde_json::from_str::<Value>(&result_json)?,
        }));
    }
    let token = new_token("replay");
    let frames_obj = json!({
        "actions": frames,
        "final_state_hash": engine::state_digest(&row.state),
        "final_revision": row.revision,
        "mode": row.mode,
        "phase_source_pin": fixtures::PHASE_SOURCE_PIN,
    });
    let frames_json = frames_obj.to_string();
    let frames_hash = sha256_hex(frames_json.as_bytes());
    conn.execute(
        "INSERT INTO replays(token, code, revision, frames_json) VALUES (?1, ?2, ?3, ?4)",
        params![token, code, row.revision as i64, frames_json],
    )?;
    Ok(json!({
        "token": token,
        "game_code": code,
        "revision": row.revision,
        "frames": frames_obj["actions"].as_array().map(|a| a.len()).unwrap_or(0),
        "frames_hash": frames_hash,
    }))
}

fn get_replay_db(conn: &Connection, token: &str) -> ApiResult<Value> {
    let row = conn
        .query_row(
            "SELECT token, code, revision, frames_json, created_at FROM replays WHERE token = ?1",
            [token],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| not_found(format!("replay {token} not found")))?;
    let frames: Value = serde_json::from_str(&row.3)?;
    Ok(json!({
        "token": row.0,
        "game_code": row.1,
        "revision": row.2,
        "frames_count": frames.get("actions").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0),
        "frames": frames.get("actions").cloned().unwrap_or_else(|| json!([])),
        "final_state_hash": frames.get("final_state_hash").cloned().unwrap_or(Value::Null),
        "created_at": row.4,
    }))
}

fn list_replays_db(conn: &Connection) -> ApiResult<Value> {
    let mut stmt = conn.prepare(
        "SELECT token, code, revision, created_at FROM replays ORDER BY created_at, token",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let replays: Vec<Value> = rows
        .into_iter()
        .map(|(token, code, revision, created_at)| {
            json!({"token": token, "game_code": code, "revision": revision, "created_at": created_at})
        })
        .collect();
    Ok(json!({"count": replays.len(), "replays": replays}))
}

fn import_replay_db(conn: &Connection, body: &Value) -> ApiResult<Value> {
    let token = body
        .get("token")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| new_token("replay"));
    let game_code = body
        .get("game_code")
        .and_then(Value::as_str)
        .ok_or_else(|| bad("replay import needs game_code"))?;
    let revision = body.get("revision").and_then(Value::as_u64).unwrap_or(0);
    let frames = body
        .get("frames")
        .cloned()
        .unwrap_or_else(|| json!({"actions": [], "final_state_hash": Value::Null}));
    if !frames.is_object() && !frames.is_array() {
        return Err(bad("replay frames must be an object or array"));
    }
    let frames_obj = if frames.is_object() {
        frames
    } else {
        json!({"actions": frames, "final_state_hash": Value::Null})
    };
    conn.execute(
        "INSERT OR REPLACE INTO replays(token, code, revision, frames_json) VALUES (?1, ?2, ?3, ?4)",
        params![token, game_code, revision as i64, frames_obj.to_string()],
    )?;
    Ok(json!({
        "token": token,
        "game_code": game_code,
        "revision": revision,
        "frames": frames_obj["actions"].as_array().map(|a| a.len()).unwrap_or(0),
        "imported": true,
    }))
}

fn cards_list_db(conn: &Connection, q: Option<&str>) -> ApiResult<Value> {
    let pattern = format!("%{}%", q.unwrap_or("").to_lowercase());
    let mut stmt = conn.prepare(
        "SELECT name_key, name, data_json, source, snapshot_sha256 FROM cards
         WHERE name_key LIKE ?1 OR lower(name) LIKE ?1 ORDER BY name_key",
    )?;
    let rows = stmt
        .query_map([&pattern], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut cards = Vec::new();
    for (key, name, data_json, source, snapshot_sha256) in rows {
        let face: Value = serde_json::from_str(&data_json)?;
        cards.push(json!({
            "key": key,
            "name": name,
            "mana_cost": face.get("mana_cost").cloned().unwrap_or(Value::Null),
            "card_type": face.get("card_type").cloned().unwrap_or(Value::Null),
            "oracle_text": face.get("oracle_text").cloned().unwrap_or(Value::Null),
            "source": source,
            "snapshot_sha256": snapshot_sha256,
        }));
    }
    Ok(json!({"count": cards.len(), "cards": cards}))
}

fn card_get_db(conn: &Connection, name: &str) -> ApiResult<Value> {
    let key = name.to_lowercase();
    let row = conn
        .query_row(
            "SELECT name, data_json, source, snapshot_sha256 FROM cards
             WHERE name_key = ?1 OR lower(name) = ?1",
            [&key],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| not_found(format!("card {name} not found")))?;
    let mut face: Value = serde_json::from_str(&row.1)?;
    if let Some(obj) = face.as_object_mut() {
        obj.insert("source".into(), json!(row.2));
        obj.insert("snapshot_sha256".into(), json!(row.3));
    }
    Ok(face)
}

fn entry_gap_labels(entry: &Value) -> Vec<String> {
    fn walk(details: &Value, out: &mut Vec<String>) {
        let Some(arr) = details.as_array() else { return };
        for d in arr {
            let supported = d.get("supported").and_then(Value::as_bool).unwrap_or(true);
            if !supported {
                let category = d.get("category").and_then(Value::as_str).unwrap_or("gap");
                let label = d.get("label").and_then(Value::as_str).unwrap_or("unknown");
                out.push(format!("{category}:{label}"));
            }
            if let Some(children) = d.get("children") {
                walk(children, out);
            }
        }
    }
    let mut labels = Vec::new();
    if let Some(details) = entry.get("parse_details") {
        walk(details, &mut labels);
    }
    if let Some(gaps) = entry.get("gap_details").and_then(Value::as_array) {
        for gap in gaps {
            if let Some(handler) = gap.get("handler").and_then(Value::as_str) {
                labels.push(handler.to_string());
            }
        }
    }
    labels.sort();
    labels.dedup();
    labels
}

fn probe_cards_json(conn: &Connection) -> ApiResult<Value> {
    let _ = conn;
    let entries = fixtures::probe_entries()?;
    let metadata = fixtures::probe_fixture()?
        .get("metadata")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let summary = fixtures::probe_summary(&entries);
    let cards: Vec<Value> = entries
        .into_iter()
        .map(|entry| {
            let labels = entry_gap_labels(&entry);
            let mut obj = entry;
            if let Some(m) = obj.as_object_mut() {
                m.insert("gap_labels".into(), json!(labels));
            }
            obj
        })
        .collect();
    Ok(json!({
        "metadata": metadata,
        "summary": summary,
        "cards": cards,
    }))
}

fn probe_card_json(conn: &Connection, name: &str) -> ApiResult<Value> {
    let _ = conn;
    let entry = fixtures::probe_card(name)?
        .ok_or_else(|| not_found(format!("probe card {name} not found")))?;
    let labels = entry_gap_labels(&entry);
    let mut entry = entry;
    if let Some(m) = entry.as_object_mut() {
        m.insert("gap_labels".into(), json!(labels));
    }
    Ok(entry)
}

fn probe_matrix_json(names: Option<Vec<String>>) -> ApiResult<Value> {
    let entries = fixtures::probe_entries()?;
    let selected: Vec<String> = names.unwrap_or_else(|| {
        entries
            .iter()
            .filter_map(|e| e.get("card_name").and_then(Value::as_str).map(str::to_string))
            .collect()
    });
    let mut results = Vec::new();
    let mut supported_count = 0usize;
    for name in selected {
        match fixtures::probe_card(&name)? {
            Some(entry) => {
                let supported = entry.get("supported").and_then(Value::as_bool).unwrap_or(false);
                if supported {
                    supported_count += 1;
                }
                results.push(json!({
                    "card_name": entry.get("card_name").cloned().unwrap_or(json!(name)),
                    "found": true,
                    "supported": supported,
                    "gap_count": entry.get("gap_count").cloned().unwrap_or(json!(0)),
                    "gap_labels": entry_gap_labels(&entry),
                }));
            }
            None => results.push(json!({
                "card_name": name,
                "found": false,
                "supported": false,
                "gap_count": 0,
                "gap_labels": [],
            })),
        }
    }
    let total = results.len();
    Ok(json!({
        "source_pin": fixtures::PHASE_SOURCE_PIN,
        "card_data_hash": "12cfd6b9ff07182c",
        "probe_fixture": "coverage-probe-24.json",
        "note": "24-card representative probe extraction; full phase corpus parity is blocked (P08-13)",
        "total": total,
        "supported": supported_count,
        "unsupported": total - supported_count,
        "results": results,
    }))
}

fn coverage_report_json(conn: &Connection) -> ApiResult<Value> {
    let _ = conn;
    let fixture = fixtures::probe_fixture()?;
    let metadata = fixture.get("metadata").cloned().unwrap_or_else(|| json!({}));
    let entries = fixtures::probe_entries()?;
    Ok(json!({
        "partial": true,
        "full_corpus_claim": false,
        "phase_source_pin": fixtures::PHASE_SOURCE_PIN,
        "phase_version": fixtures::PHASE_VERSION,
        "metadata": metadata,
        "probe_summary": fixtures::probe_summary(&entries),
        "blocked": [
            "P08-02 pinned card-data snapshot 101,934,633 bytes is not embedded",
            "P08-13 full corpus coverage-data.json 69,219,182 bytes is not embedded"
        ],
    }))
}

fn deck_check_json(export_path: &Path, requests_path: &Path) -> ApiResult<Value> {
    let bytes = fs::read(export_path)
        .with_context(|| format!("read {}", export_path.display()))
        .map_err(|e| bad(e.to_string()))?;
    let requests_raw = fs::read_to_string(requests_path)
        .with_context(|| format!("read {}", requests_path.display()))
        .map_err(|e| bad(e.to_string()))?;
    let requests: Value = serde_json::from_str(&requests_raw)?;
    let requests = requests
        .as_array()
        .ok_or_else(|| bad("deck-check requests must be a JSON array"))?;
    Ok(Value::Array(deck_check_requests(&bytes, requests)?))
}

fn deck_check_requests(bytes: &[u8], requests: &[Value]) -> ApiResult<Vec<Value>> {
    let cards = fixtures::validate_card_export_bytes(bytes).map_err(|e| bad(e.to_string()))?;
    let mut by_name = HashMap::new();
    for (_, face) in cards {
        let name = face
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase();
        by_name.insert(name, face);
    }
    let mut results = Vec::new();
    for request in requests {
        let main_deck: Vec<String> = request
            .get("main_deck")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let sideboard: Vec<String> = request
            .get("sideboard")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let selected_format = request
            .get("selected_format")
            .and_then(Value::as_str)
            .map(str::to_string);
        let mut missing = Vec::new();
        let mut issues = Vec::new();
        for name in main_deck.iter().chain(sideboard.iter()) {
            let key = name.to_lowercase();
            match by_name.get(&key) {
                None => {
                    if !missing.contains(name) {
                        missing.push(name.clone());
                    }
                }
                Some(face) => {
                    if let Some(format) = &selected_format {
                        let legality = face
                            .get("legalities")
                            .and_then(|l| l.get(format.to_lowercase()))
                            .and_then(Value::as_str);
                        if legality == Some("not_legal") || legality == Some("banned") {
                            issues.push(json!({
                                "card": name,
                                "issue": "not legal in selected format",
                                "format": format,
                                "legality": legality,
                            }));
                        }
                    }
                }
            }
        }
        let valid = missing.is_empty() && issues.is_empty();
        results.push(json!({
            "main_deck_size": main_deck.len(),
            "sideboard_size": sideboard.len(),
            "selected_format": selected_format,
            "valid": valid,
            "missing": missing,
            "issues": issues,
        }));
    }
    Ok(results)
}

// ---------------------------------------------------------------------------
// HTTP handlers
// ---------------------------------------------------------------------------

fn server_hello_json(state: &AppState, selected_state_codec: Option<&str>) -> Value {
    let mut hello = json!({
        "type": "ServerHello",
        "data": {
            "server_version": SERVER_VERSION,
            "build_commit": BUILD_COMMIT,
            "protocol_version": PROTOCOL_VERSION,
            "mode": if state.mode == "LobbyOnly" { "LobbyOnly" } else { "Full" },
            "lobby_protocol_version": LOBBY_PROTOCOL_VERSION,
            "wire_formats": ["GzipEnvelopeV1"],
            "state_codecs": ["StateCodecV1"],
            "heartbeat": {"ping_interval_ms": 30000, "silence_budget_ms": 90000},
            "command_correlation": "CommandIdV1",
        }
    });
    if let Some(uri) = &state.public_url {
        hello["data"]["public_url"] = json!(uri);
    }
    if let Some(codec) = selected_state_codec {
        hello["data"]["selected_state_codec"] = json!(codec);
    }
    hello
}

async fn http_healthz(State(state): State<AppState>) -> Json<Value> {
    let games: i64 = state
        .db
        .lock()
        .unwrap()
        .query_row("SELECT COUNT(*) FROM games", [], |r| r.get(0))
        .unwrap_or(0);
    Json(health_payload(
        PORT_ID,
        json!({
            "mode": state.mode,
            "single_user": state.single_user,
            "protocol_version": PROTOCOL_VERSION,
            "lobby_protocol_version": LOBBY_PROTOCOL_VERSION,
            "fixtures": 16,
            "games": games,
            "card_data": "embedded-3-card-fixture; full-snapshot-blocked-P08-02",
            "state_codec": "full-delta-v1",
        }),
    ))
}

async fn http_health() -> &'static str {
    "ok"
}

async fn http_info(State(state): State<AppState>) -> Json<Value> {
    Json(json!({
        "mode": if state.mode == "LobbyOnly" { "LobbyOnly" } else { "Full" },
        "protocol_version": PROTOCOL_VERSION,
        "lobby_protocol_version": LOBBY_PROTOCOL_VERSION,
        "server_version": SERVER_VERSION,
        "build_commit": BUILD_COMMIT,
        "public_url": state.public_url,
        "single_user": state.single_user,
    }))
}

async fn http_metrics() -> Response {
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        "p08_phase_up 1\np08_phase_protocol_version 159\n",
    )
        .into_response()
}

async fn http_fixture_list() -> Response {
    api_response(
        fixtures::fixture_list_json()
            .map_err(|e| internal(e.to_string())),
    )
}

async fn http_fixture_get(AxPath(path): AxPath<String>) -> Response {
    match fixtures::embedded(&path) {
        Some(bytes) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/json")],
            bytes.to_vec(),
        )
            .into_response(),
        None => not_found(format!("fixture {path} not found")).into_response(),
    }
}

async fn http_lobby(State(state): State<AppState>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(list_games_json(&conn))
}

async fn http_create_game(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = state.db.lock().unwrap();
    let seed = body.get("seed").and_then(Value::as_u64).unwrap_or(42);
    let name = body
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("player-0");
    api_response(create_game_db(&conn, seed, &state.mode, name))
}

async fn http_join_game(
    State(state): State<AppState>,
    AxPath(code): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let name = body.get("name").and_then(Value::as_str);
    let result = join_game_db(&conn, &code, name);
    if result.is_ok() {
        let _ = state
            .tx
            .send(json!({"type": "game_changed", "game_code": code, "revision": 1}));
    }
    api_response(result)
}

async fn http_game_state(
    State(state): State<AppState>,
    AxPath(code): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let viewer = query
        .get("viewer")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0);
    let token = query.get("token").map(String::as_str);
    api_response(game_state_response(&conn, &code, viewer, token))
}

async fn http_game_action(
    State(state): State<AppState>,
    AxPath(code): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let seat = body.get("seat").and_then(Value::as_u64);
    let token = body.get("token").and_then(Value::as_str);
    let action = body
        .get("action")
        .cloned()
        .or_else(|| (body.get("type").is_some()).then(|| body.clone()));
    let (Some(seat), Some(token), Some(action)) = (seat, token, action) else {
        return bad("action body needs seat, token and action").into_response();
    };
    let conn = state.db.lock().unwrap();
    api_response(action_game_db(
        &conn,
        &code,
        seat as u32,
        token,
        &action,
        Some(&state.tx),
    ))
}

async fn http_game_export(
    State(state): State<AppState>,
    AxPath(code): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let Some(token) = query.get("token") else {
        return unauthorized("host token required").into_response();
    };
    api_response(export_game_db(&conn, &code, token))
}

async fn http_game_import(
    State(state): State<AppState>,
    AxPath(code): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(import_game_db(&conn, &body, Some(&code)))
}

async fn http_game_replay(
    State(state): State<AppState>,
    AxPath(code): AxPath<String>,
    Json(_body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(share_replay_db(&conn, &code))
}

async fn http_replays(State(state): State<AppState>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(list_replays_db(&conn))
}

async fn http_replay_get(State(state): State<AppState>, AxPath(token): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(get_replay_db(&conn, &token))
}

async fn http_replay_import(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(import_replay_db(&conn, &body))
}

async fn http_cards(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(cards_list_db(&conn, query.get("q").map(String::as_str)))
}

async fn http_card_get(State(state): State<AppState>, AxPath(name): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(card_get_db(&conn, &name))
}

async fn http_cards_import(State(state): State<AppState>, body: String) -> Response {
    let conn = state.db.lock().unwrap();
    let source = "http-import";
    match fixtures::import_cards_bytes(&conn, body.as_bytes(), source) {
        Ok((count, sha, _)) => {
            let _ = record_provenance(&state.data_dir, source, &sha, body.as_bytes().len());
            Json(json!({
                "imported": count,
                "sha256": sha,
                "bytes": body.as_bytes().len(),
                "source": source,
            }))
            .into_response()
        }
        Err(err) => bad(err.to_string()).into_response(),
    }
}

async fn http_probe_cards(State(state): State<AppState>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(probe_cards_json(&conn))
}

async fn http_coverage_report(State(state): State<AppState>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(coverage_report_json(&conn))
}

async fn http_deck_check(Json(body): Json<Value>) -> Response {
    let Some(export) = body.get("export") else {
        return bad("deck-check needs export card JSON").into_response();
    };
    let bytes = match export {
        Value::String(text) => text.as_bytes().to_vec(),
        other => match serde_json::to_vec(other) {
            Ok(bytes) => bytes,
            Err(err) => return bad(err.to_string()).into_response(),
        },
    };
    let Some(requests) = body.get("requests").and_then(Value::as_array) else {
        return bad("deck-check needs a requests array").into_response();
    };
    match deck_check_requests(&bytes, requests) {
        Ok(results) => Json(Value::Array(results)).into_response(),
        Err(err) => err.into_response(),
    }
}

async fn http_probe_card(
    State(state): State<AppState>,
    AxPath(name): AxPath<String>,
) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(probe_card_json(&conn, &name))
}

async fn http_probe_run(
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let names = body.get("cards").and_then(Value::as_array).map(|a| {
        a.iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect::<Vec<_>>()
    });
    let result = probe_matrix_json(names);
    let _ = &conn;
    api_response(result)
}

async fn http_codec_hash(Json(body): Json<Value>) -> Response {
    let state = body.get("state").cloned().unwrap_or(body);
    let hash = codec::state_hash_value(&state);
    Json(json!({"state_hash": hash})).into_response()
}

async fn http_codec_delta(Json(body): Json<Value>) -> Response {
    let Some(base_value) = body.get("base") else {
        return bad("codec delta needs base").into_response();
    };
    let Some(next_value) = body.get("next") else {
        return bad("codec delta needs next").into_response();
    };
    let base_revision = body
        .get("base_revision")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let revision = body.get("revision").and_then(Value::as_u64).unwrap_or(1);
    let base = codec::WireState::from_value(base_value).with_revision(base_revision);
    let next = codec::WireState::from_value(next_value).with_revision(revision);
    let force = body.get("force").and_then(Value::as_str);
    match codec::make_frame(Some((&base, base_revision)), &next, revision, force) {
        Ok(frame) => Json(frame).into_response(),
        Err(err) => bad(err.to_string()).into_response(),
    }
}

async fn http_codec_apply(Json(body): Json<Value>) -> Result<Json<Value>, AppError> {
    let base = body
        .get("base")
        .ok_or_else(|| bad("codec apply needs base"))?;
    let base_revision = body
        .get("base_revision")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let frame = body
        .get("frame")
        .ok_or_else(|| bad("codec apply needs frame"))?;
    let (state, revision, state_hash) =
        codec::apply_frame(base, base_revision, frame).map_err(|e| bad(e.to_string()))?;
    Ok(Json(json!({
        "state": state,
        "revision": revision,
        "state_hash": state_hash,
    })))
}

async fn http_ui() -> Response {
    ui_response("/")
}

async fn http_ui_asset(AxPath(path): AxPath<String>) -> Response {
    ui_response(&path)
}

fn mime_for(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "application/javascript; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn ui_response(path: &str) -> Response {
    let normalized = path.trim_start_matches('/');
    let normalized = if normalized.is_empty() {
        "index.html"
    } else {
        normalized
    };
    if let Some(asset) = CrateAssets::get(normalized) {
        let mut response = (StatusCode::OK, asset.data.to_vec()).into_response();
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_str(mime_for(normalized))
                .unwrap_or(HeaderValue::from_static("application/octet-stream")),
        );
        return response;
    }
    if let Some((mime, bytes)) = port_ui::get(normalized) {
        let mut response = (StatusCode::OK, bytes).into_response();
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_str(&mime)
                .unwrap_or(HeaderValue::from_static("application/octet-stream")),
        );
        return response;
    }
    not_found(format!("no route or asset for /{normalized}")).into_response()
}

fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(http_healthz))
        .route("/health", get(http_health))
        .route("/info", get(http_info))
        .route("/metrics", get(http_metrics))
        .route("/ws", get(ws_handler))
        .route("/", get(http_ui))
        .route("/api/lobby", get(http_lobby))
        .route("/api/fixtures", get(http_fixture_list))
        .route("/api/fixtures/{*path}", get(http_fixture_get))
        .route("/api/games", get(http_lobby).post(http_create_game))
        .route("/api/games/{code}", get(http_game_state))
        .route("/api/games/{code}/join", post(http_join_game))
        .route("/api/games/{code}/action", post(http_game_action))
        .route("/api/games/{code}/export", get(http_game_export))
        .route("/api/games/{code}/import", post(http_game_import))
        .route("/api/games/{code}/replay", post(http_game_replay))
        .route("/api/replays", get(http_replays).post(http_replay_import))
        .route("/api/replays/{token}", get(http_replay_get))
        .route("/api/cards", get(http_cards))
        .route("/api/cards/import", post(http_cards_import))
        .route("/api/cards/{name}", get(http_card_get))
        .route("/api/probe/cards", get(http_probe_cards))
        .route("/api/probe/cards/{name}", get(http_probe_card))
        .route("/api/probe/run", post(http_probe_run))
        .route("/api/coverage/report", get(http_coverage_report))
        .route("/api/deck-check", post(http_deck_check))
        .route("/api/codec/hash", post(http_codec_hash))
        .route("/api/codec/delta", post(http_codec_delta))
        .route("/api/codec/apply", post(http_codec_apply))
        .route("/{*path}", get(http_ui_asset))
        .with_state(state)
}

// ---------------------------------------------------------------------------
// WebSocket protocol
// ---------------------------------------------------------------------------

async fn ws_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if let Some(allowed) = &state.allowed_origin {
        if let Some(origin) = headers.get("origin").and_then(|v| v.to_str().ok()) {
            if origin != allowed {
                return forbidden("websocket Origin is not allowed").into_response();
            }
        }
    }
    ws.on_upgrade(move |socket| handle_ws(socket, state))
}

async fn ws_send(
    sender: &mut SplitSink<WebSocket, Message>,
    value: &Value,
    use_envelope: bool,
) -> bool {
    let json = value.to_string();
    let frame = wire::encode_json_message(&json, use_envelope);
    let message = match frame {
        wire::WireFrame::Text(text) => Message::Text(text.into()),
        wire::WireFrame::Binary(bytes) => Message::Binary(bytes.into()),
    };
    sender.send(message).await.is_ok()
}

fn ws_error(code: &str, message: impl Into<String>) -> Value {
    json!({"type": "Error", "data": {"code": code, "message": message.into()}})
}

fn ws_action_rejected(rejection: &engine::ActionRejection) -> Value {
    json!({
        "type": "ActionRejected",
        "data": {"rejection": rejection.to_json()}
    })
}

fn ws_game_started(view: &Value, seat: u32) -> Value {
    json!({
        "type": "GameStarted",
        "data": {
            "state_revision": view["revision"],
            "state": view["state"],
            "your_player": seat,
            "opponent_name": view["player_names"][1 - seat as usize],
            "player_names": view["player_names"],
            "legal_actions": view["legal_actions"],
            "auto_pass_recommended": false,
            "state_hash": view["state_hash"],
        }
    })
}

fn ws_state_update(view: &Value, seat: u32) -> Value {
    json!({
        "type": "StateUpdate",
        "data": {
            "state_revision": view["revision"],
            "state": view["state"],
            "your_player": seat,
            "legal_actions": view["legal_actions"],
            "auto_pass_recommended": false,
            "state_hash": view["state_hash"],
        }
    })
}

async fn handle_ws(socket: WebSocket, state: AppState) {
    let (mut sender, mut receiver) = socket.split();
    let mut events = state.tx.subscribe();
    let mut hello_seen = false;
    let mut use_envelope = false;
    let mut game_code: Option<String> = None;
    let mut seat: Option<u32> = None;
    let mut token: Option<String> = None;

    if !ws_send(&mut sender, &server_hello_json(&state, None), false).await {
        return;
    }
    loop {
        tokio::select! {
            incoming = receiver.next() => {
                let Some(Ok(message)) = incoming else { break; };
                let payload = match message {
                    Message::Text(text) => Ok(text.to_string()),
                    Message::Binary(bytes) => wire::decode_envelope(&bytes, MAX_WS_JSON_BYTES),
                    Message::Ping(payload) => {
                        let _ = sender.send(Message::Pong(payload)).await;
                        continue;
                    }
                    Message::Pong(_) => continue,
                    Message::Close(_) => break,
                };
                let text = match payload {
                    Ok(text) => text,
                    Err(err) => {
                        if !ws_send(&mut sender, &ws_error("BadEnvelope", err.to_string()), use_envelope).await { break; }
                        continue;
                    }
                };
                let message: Value = match serde_json::from_str(&text) {
                    Ok(value) => value,
                    Err(err) => {
                        if !ws_send(&mut sender, &ws_error("BadJson", err.to_string()), use_envelope).await { break; }
                        continue;
                    }
                };
                let kind = message.get("type").and_then(Value::as_str).unwrap_or("");
                let data = message.get("data").cloned().unwrap_or(Value::Null);
                match kind {
                    "ClientHello" => {
                        let protocol = data.get("protocol_version").and_then(Value::as_u64).unwrap_or(0);
                        if protocol != PROTOCOL_VERSION as u64 {
                            let _ = ws_send(&mut sender, &ws_error(
                                "UnsupportedProtocol",
                                format!("unsupported protocol_version {protocol}; expected {PROTOCOL_VERSION}"),
                            ), false).await;
                            break;
                        }
                        let wire_ok = data
                            .get("wire_formats")
                            .and_then(Value::as_array)
                            .map(|a| a.iter().any(|v| v.as_str() == Some("GzipEnvelopeV1")))
                            .unwrap_or(false);
                        use_envelope = wire_ok;
                        let codec_ok = data
                            .get("state_codecs")
                            .and_then(Value::as_array)
                            .map(|a| a.iter().any(|v| v.as_str() == Some("StateCodecV1")))
                            .unwrap_or(false);
                        hello_seen = true;
                        if !ws_send(
                            &mut sender,
                            &server_hello_json(&state, codec_ok.then_some("StateCodecV1")),
                            false,
                        ).await { break; }
                    }
                    "Ping" => {
                        let ts = data.get("timestamp").and_then(Value::as_u64).unwrap_or(0);
                        if !ws_send(&mut sender, &json!({"type": "Pong", "data": {"timestamp": ts}}), use_envelope).await { break; }
                    }
                    "SubscribeLobby" | "LobbySubscribe" => {
                        let lobby = {
                            let conn = state.db.lock().unwrap();
                            list_games_json(&conn).unwrap_or_else(|_| json!({"games": []}))
                        };
                        if !ws_send(&mut sender, &json!({"type": "LobbyUpdate", "data": {"games": lobby["games"]}}), use_envelope).await { break; }
                    }
                    "CreateGame" | "CreateGameWithSettings" => {
                        if !hello_seen {
                            if !ws_send(&mut sender, &ws_error("ClientHelloRequired", "send ClientHello first"), use_envelope).await { break; }
                            continue;
                        }
                        if state.mode == "LobbyOnly" {
                            if !ws_send(&mut sender, &ws_error("LobbyOnly", "LobbyOnly server does not run game state"), use_envelope).await { break; }
                            continue;
                        }
                        let seed = data.get("seed").and_then(Value::as_u64).unwrap_or(42);
                        let name = data.get("name").and_then(Value::as_str).unwrap_or("player-0");
                        let result = {
                            let conn = state.db.lock().unwrap();
                            create_game_db(&conn, seed, &state.mode, name)
                        };
                        match result {
                            Ok(created) => {
                                let code = created["game_code"].as_str().unwrap_or("").to_string();
                                let player_token = created["player_token"].as_str().unwrap_or("").to_string();
                                game_code = Some(code.clone());
                                seat = Some(0);
                                token = Some(player_token.clone());
                                if !ws_send(&mut sender, &json!({
                                    "type": "GameCreated",
                                    "data": {"game_code": code, "player_token": player_token}
                                }), use_envelope).await { break; }
                                let view = {
                                    let conn = state.db.lock().unwrap();
                                    game_state_response(&conn, &code, 0, Some(&player_token))
                                };
                                if let Ok(view) = view {
                                    if !ws_send(&mut sender, &ws_game_started(&view, 0), use_envelope).await { break; }
                                }
                            }
                            Err(err) => {
                                if !ws_send(&mut sender, &ws_error(err.code, err.message), use_envelope).await { break; }
                            }
                        }
                    }
                    "JoinGame" | "JoinGameWithPassword" => {
                        if !hello_seen {
                            if !ws_send(&mut sender, &ws_error("ClientHelloRequired", "send ClientHello first"), use_envelope).await { break; }
                            continue;
                        }
                        if state.mode == "LobbyOnly" {
                            if !ws_send(&mut sender, &ws_error("LobbyOnly", "LobbyOnly server does not run game state"), use_envelope).await { break; }
                            continue;
                        }
                        let code = data.get("game_code").and_then(Value::as_str).unwrap_or("").to_string();
                        let name = data.get("name").and_then(Value::as_str);
                        let result = {
                            let conn = state.db.lock().unwrap();
                            join_game_db(&conn, &code, name)
                        };
                        match result {
                            Ok(joined) => {
                                let player_token = joined["player_token"].as_str().unwrap_or("").to_string();
                                game_code = Some(code.clone());
                                seat = Some(1);
                                token = Some(player_token);
                                let _ = state.tx.send(json!({"type": "game_changed", "game_code": code, "revision": joined["revision"]}));
                                if !ws_send(&mut sender, &ws_game_started(&joined, 1), use_envelope).await { break; }
                            }
                            Err(err) => {
                                if !ws_send(&mut sender, &ws_error(err.code, err.message), use_envelope).await { break; }
                            }
                        }
                    }
                    "Action" => {
                        let (Some(code), Some(seat_value), Some(tok)) = (game_code.clone(), seat, token.clone()) else {
                            if !ws_send(&mut sender, &ws_error("NotInGame", "create or join a game first"), use_envelope).await { break; }
                            continue;
                        };
                        let action = data.get("action").cloned().unwrap_or(data);
                        let result = {
                            let conn = state.db.lock().unwrap();
                            action_game_db(&conn, &code, seat_value, &tok, &action, Some(&state.tx))
                        };
                        if let Err(err) = result {
                            let reply = if err.code == "action_rejected" {
                                let rejection = engine::ActionRejection {
                                    code: "ActionNotAllowed",
                                    disposition: "unavailable",
                                    message: err.message.clone(),
                                };
                                // Preserve the specific reason code string in the rejection code field.
                                let mut rejection_value = rejection.to_json();
                                if let Some(reason) = &err.reason {
                                    rejection_value["code"] = json!(reason);
                                    rejection_value["disposition"] = match reason.as_str() {
                                        "NotYourPriority" | "ActionNotAllowed" => json!("unavailable"),
                                        "InvalidAction" => json!("invalid"),
                                        _ => json!("invalid"),
                                    };
                                }
                                json!({"type": "ActionRejected", "data": {"rejection": rejection_value}})
                            } else {
                                ws_error(err.code, err.message)
                            };
                            if !ws_send(&mut sender, &reply, use_envelope).await { break; }
                        }
                    }
                    "ResyncState" => {
                        if let (Some(code), Some(seat_value), Some(tok)) = (game_code.clone(), seat, token.clone()) {
                            let view = {
                                let conn = state.db.lock().unwrap();
                                game_state_response(&conn, &code, seat_value, Some(&tok))
                            };
                            if let Ok(view) = view {
                                if !ws_send(&mut sender, &ws_state_update(&view, seat_value), use_envelope).await { break; }
                            }
                        } else if !ws_send(&mut sender, &ws_error("NotInGame", "create or join a game first"), use_envelope).await { break; }
                    }
                    "Emote" => {
                        let emote = data.get("emote").and_then(Value::as_str).unwrap_or("");
                        if !ws_send(&mut sender, &json!({"type": "Emote", "data": {"emote": emote}}), use_envelope).await { break; }
                    }
                    other => {
                        if !ws_send(&mut sender, &ws_error("UnknownMessage", format!("unknown message type {other}")), use_envelope).await { break; }
                    }
                }
            }
            event = events.recv() => {
                let Ok(event) = event else { continue; };
                if event.get("type").and_then(Value::as_str) != Some("game_changed") {
                    continue;
                }
                if event.get("game_code").and_then(Value::as_str) != game_code.as_deref() {
                    continue;
                }
                let (Some(code), Some(seat_value), Some(tok)) = (game_code.clone(), seat, token.clone()) else { continue; };
                let view = {
                    let conn = state.db.lock().unwrap();
                    game_state_response(&conn, &code, seat_value, Some(&tok))
                };
                if let Ok(view) = view {
                    if !ws_send(&mut sender, &ws_state_update(&view, seat_value), use_envelope).await { break; }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// CLI command dispatch and serve entrypoint
// ---------------------------------------------------------------------------

fn print_json(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| "null".into())
}

fn parse_action_arg(text: &str) -> Result<Value> {
    let trimmed = text.trim();
    if trimmed.eq_ignore_ascii_case("pass") {
        return Ok(json!({"type": "PassPriority"}));
    }
    serde_json::from_str(trimmed).with_context(|| format!("invalid action JSON: {trimmed}"))
}

fn read_json_file(path: &Path) -> Result<Value> {
    let text = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("parse JSON {}", path.display()))
}

fn write_json_file(path: &Path, value: &Value) -> Result<usize> {
    let text = format!("{}\n", serde_json::to_string_pretty(value)?);
    fs::write(path, &text).with_context(|| format!("write {}", path.display()))?;
    Ok(text.len())
}

fn run_cli_command(conn: &Connection, data_dir: &Path, command: Command) -> Result<String> {
    match command {
        Command::Serve { .. } => unreachable!("serve handled separately"),
        Command::Compat { cmd } => match cmd {
            CompatCmd::List => Ok(print_json(&fixtures::fixture_list_json()?)),
            CompatCmd::Verify => {
                let infos = fixtures::verify_manifest()?;
                let mut out = String::new();
                for info in &infos {
                    out.push_str(&format!(
                        "ok {} sha256={} bytes={}\n",
                        info.path, info.sha256, info.bytes
                    ));
                }
                out.push_str(&format!(
                    "verified {} fixtures manifest_sha256={}",
                    infos.len(),
                    fixtures::manifest_sha256()
                ));
                Ok(out)
            }
        },
        Command::Cards { cmd } => match cmd {
            CardsCmd::Validate { file } => {
                let bytes = fs::read(&file).with_context(|| format!("read {}", file.display()))?;
                let cards = fixtures::validate_card_export_bytes(&bytes)
                    .map_err(|e| anyhow!("FAIL: {} could not be parsed: {e}", file.display()))?;
                Ok(format!("OK: {} cards parsed from {}", cards.len(), file.display()))
            }
            CardsCmd::Import { file, source } => {
                let bytes = fs::read(&file).with_context(|| format!("read {}", file.display()))?;
                let source_name = source.unwrap_or_else(|| "cli-import".to_string());
                let (count, sha, _) = fixtures::import_cards_bytes(conn, &bytes, &source_name)?;
                record_provenance(data_dir, &source_name, &sha, bytes.len())?;
                Ok(print_json(&json!({
                    "imported": count,
                    "sha256": sha,
                    "bytes": bytes.len(),
                    "source": source_name,
                })))
            }
            CardsCmd::Search { q, json: _ } => Ok(print_json(&api_anyhow(cards_list_db(conn, Some(&q)))?)),
            CardsCmd::Get { name } => Ok(print_json(&api_anyhow(card_get_db(conn, &name))?)),
            CardsCmd::List => Ok(print_json(&api_anyhow(cards_list_db(conn, None))?)),
        },
        Command::Probe { cmd } => match cmd {
            ProbeCmd::List => Ok(print_json(&api_anyhow(probe_cards_json(conn))?)),
            ProbeCmd::Card { name } => Ok(print_json(&api_anyhow(probe_card_json(conn, &name))?)),
            ProbeCmd::Matrix { cards, json: _ } => {
                let names = if let Some(file) = cards {
                    let text = fs::read_to_string(&file)
                        .with_context(|| format!("read {}", file.display()))?;
                    Some(
                        text.lines()
                            .map(str::trim)
                            .filter(|line| !line.is_empty() && !line.starts_with('#'))
                            .map(str::to_string)
                            .collect::<Vec<_>>(),
                    )
                } else {
                    None
                };
                Ok(print_json(&api_anyhow(probe_matrix_json(names))?))
            }
        },
        Command::Coverage { cmd } => match cmd {
            CoverageCmd::Report { json: _ } => {
                Ok(print_json(&api_anyhow(coverage_report_json(conn))?))
            }
        },
        Command::Codec { cmd } => match cmd {
            CodecCmd::Hash { file } => {
                let text = fs::read_to_string(&file)
                    .with_context(|| format!("read {}", file.display()))?;
                let state = codec::WireState::from_text(&text)?;
                Ok(print_json(&json!({
                    "state_hash": state.state_hash(),
                    "bytes": state.bytes().len(),
                })))
            }
            CodecCmd::Full { file, revision } => {
                let text = fs::read_to_string(&file)
                    .with_context(|| format!("read {}", file.display()))?;
                let state = codec::WireState::from_text(&text)?.with_revision(revision);
                let frame = codec::make_frame(None, &state, revision, Some("full"))?;
                Ok(print_json(&frame))
            }
            CodecCmd::Delta {
                base,
                next,
                base_revision,
                revision,
                out,
            } => {
                let base_text = fs::read_to_string(&base)
                    .with_context(|| format!("read {}", base.display()))?;
                let next_text = fs::read_to_string(&next)
                    .with_context(|| format!("read {}", next.display()))?;
                let base_state =
                    codec::WireState::from_text(&base_text)?.with_revision(base_revision);
                let next_state = codec::WireState::from_text(&next_text)?.with_revision(revision);
                let frame = codec::make_frame(
                    Some((&base_state, base_revision)),
                    &next_state,
                    revision,
                    None,
                )?;
                if let Some(path) = out {
                    write_json_file(&path, &frame)?;
                    return Ok(print_json(&json!({
                        "kind": frame["kind"],
                        "written": path.display().to_string(),
                        "bytes": serde_json::to_vec(&frame)?.len(),
                    })));
                }
                Ok(print_json(&frame))
            }
            CodecCmd::Apply {
                base,
                frame,
                base_revision,
            } => {
                let base_value = read_json_file(&base)?;
                let frame_value = read_json_file(&frame)?;
                let (state, revision, state_hash) =
                    codec::apply_frame(&base_value, base_revision, &frame_value)?;
                Ok(print_json(&json!({
                    "state": state,
                    "revision": revision,
                    "state_hash": state_hash,
                })))
            }
        },
        Command::Game { cmd } => run_game_cmd(conn, data_dir, cmd, false),
        Command::Client { cmd } => match cmd {
            ClientCmd::New { seed } => run_game_cmd(
                conn,
                data_dir,
                GameCmd::New { seed, name: None },
                true,
            ),
            ClientCmd::Join { code } => run_game_cmd(
                conn,
                data_dir,
                GameCmd::Join { code, name: None },
                true,
            ),
            ClientCmd::State { code, viewer } => run_game_cmd(
                conn,
                data_dir,
                GameCmd::Show {
                    code,
                    viewer,
                    token: None,
                },
                true,
            ),
            ClientCmd::Action {
                code,
                seat,
                token,
                action,
            } => run_game_cmd(
                conn,
                data_dir,
                GameCmd::Action {
                    code,
                    seat,
                    token,
                    action,
                },
                true,
            ),
            ClientCmd::Export { code, token, file } => run_game_cmd(
                conn,
                data_dir,
                GameCmd::Export { code, token, file },
                true,
            ),
            ClientCmd::Import { file, code } => {
                run_game_cmd(conn, data_dir, GameCmd::Import { file, code }, true)
            }
            ClientCmd::Replay { code } => run_game_cmd(
                conn,
                data_dir,
                GameCmd::ReplayShare { code },
                true,
            ),
            ClientCmd::Search { q } => {
                Ok(print_json(&api_anyhow(cards_list_db(conn, Some(&q)))?))
            }
            ClientCmd::Probe { name } => Ok(print_json(&api_anyhow(probe_card_json(conn, &name))?)),
        },
        Command::Replay { cmd } => match cmd {
            ReplayCmd::List => Ok(print_json(&api_anyhow(list_replays_db(conn))?)),
            ReplayCmd::Get { token } => Ok(print_json(&api_anyhow(get_replay_db(conn, &token))?)),
            ReplayCmd::Export { token, file } => {
                let replay = api_anyhow(get_replay_db(conn, &token))?;
                let bytes = write_json_file(&file, &replay)?;
                Ok(print_json(&json!({
                    "exported": file.display().to_string(),
                    "token": token,
                    "bytes": bytes,
                })))
            }
            ReplayCmd::Import { file } => {
                let body = read_json_file(&file)?;
                Ok(print_json(&api_anyhow(import_replay_db(conn, &body))?))
            }
        },
        Command::DeckCheck { export, requests } => {
            Ok(print_json(&api_anyhow(deck_check_json(&export, &requests))?))
        }
        Command::ParserGapAnalyzer { file } => {
            let entries = if let Some(file) = file {
                let value = read_json_file(&file)?;
                value
                    .get("cards")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_else(|| value.as_array().cloned().unwrap_or_default())
            } else {
                fixtures::probe_entries()?
            };
            let mut gaps = Vec::new();
            for entry in &entries {
                let gap_count = entry.get("gap_count").and_then(Value::as_u64).unwrap_or(0);
                if gap_count > 0 {
                    gaps.push(json!({
                        "card_name": entry.get("card_name"),
                        "gap_count": gap_count,
                        "gap_labels": entry_gap_labels(entry),
                    }));
                }
            }
            Ok(print_json(&json!({
                "scanned": entries.len(),
                "entries_with_gaps": gaps.len(),
                "gaps": gaps,
                "partial": true,
            })))
        }
    }
}

fn run_game_cmd(
    conn: &Connection,
    data_dir: &Path,
    cmd: GameCmd,
    _client: bool,
) -> Result<String> {
    match cmd {
        GameCmd::New { seed, name } => {
            let name = name.unwrap_or_else(|| "player-0".to_string());
            Ok(print_json(&api_anyhow(create_game_db(
                conn, seed, "Full", &name,
            ))?))
        }
        GameCmd::Join { code, name } => Ok(print_json(&api_anyhow(join_game_db(
            conn,
            &code,
            name.as_deref(),
        ))?)),
        GameCmd::List => Ok(print_json(&api_anyhow(list_games_json(conn))?)),
        GameCmd::Show {
            code,
            viewer,
            token,
        } => Ok(print_json(&api_anyhow(game_state_response(
            conn,
            &code,
            viewer,
            token.as_deref(),
        ))?)),
        GameCmd::Action {
            code,
            seat,
            token,
            action,
        } => {
            let action = parse_action_arg(&action)?;
            Ok(print_json(&api_anyhow(action_game_db(
                conn, &code, seat, &token, &action, None,
            ))?))
        }
        GameCmd::Export { code, token, file } => {
            let exported = api_anyhow(export_game_db(conn, &code, &token))?;
            if let Some(path) = file {
                let bytes = write_json_file(&path, &exported)?;
                Ok(print_json(&json!({
                    "exported": path.display().to_string(),
                    "game_code": code,
                    "revision": exported["revision"],
                    "state_hash": exported["state_hash"],
                    "bytes": bytes,
                })))
            } else {
                Ok(print_json(&exported))
            }
        }
        GameCmd::Import { file, code } => {
            let body = read_json_file(&file)?;
            let _ = data_dir;
            Ok(print_json(&api_anyhow(import_game_db(
                conn,
                &body,
                code.as_deref(),
            ))?))
        }
        GameCmd::ReplayShare { code } => Ok(print_json(&api_anyhow(share_replay_db(conn, &code))?)),
    }
}

fn resolve_serve_addr(
    addr: String,
    port: Option<u16>,
    bind: Option<String>,
) -> String {
    if port.is_none() && bind.is_none() {
        return addr;
    }
    let port = port.unwrap_or_else(|| addr.rsplit(':').next().and_then(|p| p.parse().ok()).unwrap_or(18008));
    let bind = bind.unwrap_or_else(|| {
        let host = addr.rsplit_once(':').map(|(h, _)| h.to_string()).unwrap_or_else(|| "127.0.0.1".into());
        host
    });
    format!("{bind}:{port}")
}

fn normalize_mode(mode: &str, lobby_only: bool, single_user: bool) -> Result<(String, bool)> {
    if lobby_only {
        return Ok(("LobbyOnly".to_string(), false));
    }
    if single_user {
        return Ok(("Full".to_string(), true));
    }
    let lower = mode.to_lowercase();
    match lower.as_str() {
        "full" => Ok(("Full".to_string(), false)),
        "lobbyonly" | "lobby-only" | "lobby_only" => Ok(("LobbyOnly".to_string(), false)),
        "singleuser" | "single-user" | "single_user" => Ok(("Full".to_string(), true)),
        other => Err(anyhow!(
            "unknown mode {other}; expected full|lobby-only|single-user"
        )),
    }
}

fn run_server(
    db: Db,
    data_dir: PathBuf,
    addr: String,
    mode: String,
    single_user: bool,
    allowed_origin: Option<String>,
    public_url: Option<String>,
) -> Result<()> {
    let (tx, _) = broadcast::channel(512);
    let state = AppState {
        db,
        tx,
        data_dir,
        mode,
        single_user,
        public_url,
        allowed_origin,
    };
    let app = router(state);
    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(async move {
        let listener = tokio::net::TcpListener::bind(&addr)
            .await
            .with_context(|| format!("bind {addr}"))?;
        eprintln!("port-p08-phase listening on http://{addr}");
        axum::serve(listener, app).await?;
        Ok::<(), anyhow::Error>(())
    })
}

fn main() {
    if let Err(err) = run() {
        eprintln!("error: {err:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    let data_dir = resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let conn = open_db(&data_dir, &[MIGRATION])?;
    fixtures::seed_embedded(&conn, &data_dir)?;
    let db: Db = Arc::new(Mutex::new(conn));
    let command = cli.command.unwrap_or(Command::Serve {
        addr: DEFAULT_ADDR.to_string(),
        port: None,
        bind: None,
        mode: "full".to_string(),
        lobby_only: false,
        single_user: false,
        allowed_origin: None,
        no_data_download: false,
        cors_origin: None,
        public_url: None,
        exit_on_stdin_close: false,
    });
    match command {
        Command::Serve {
            addr,
            port,
            bind,
            mode,
            lobby_only,
            single_user,
            allowed_origin,
            no_data_download: _,
            cors_origin: _,
            public_url,
            exit_on_stdin_close: _,
        } => {
            let (mode, single_user) = normalize_mode(&mode, lobby_only, single_user)?;
            let addr = resolve_serve_addr(addr, port, bind);
            run_server(db, data_dir, addr, mode, single_user, allowed_origin, public_url)
        }
        other => {
            let conn = db.lock().unwrap();
            let out = run_cli_command(&conn, &data_dir, other)?;
            println!("{out}");
            Ok(())
        }
    }
}

// ---------------------------------------------------------------------------
// Unit tests for DB surfaces and helpers
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn seeded(dir: &Path) -> Connection {
        let conn = open_db(dir, &[MIGRATION]).unwrap();
        fixtures::seed_embedded(&conn, dir).unwrap();
        conn
    }

    #[test]
    fn game_db_create_join_action_export_import_roundtrip() {
        let dir = tempdir().unwrap();
        let conn = seeded(dir.path());
        let created = create_game_db(&conn, 42, "Full", "alice").unwrap();
        let code = created["game_code"].as_str().unwrap().to_string();
        let host_token = created["player_token"].as_str().unwrap().to_string();
        let joined = join_game_db(&conn, &code, Some("bob")).unwrap();
        assert_eq!(joined["seat"], 1);
        let seat1_token = joined["player_token"].as_str().unwrap().to_string();
        assert!(join_game_db(&conn, &code, Some("carol")).is_err());

        // Seat 1 cannot act while seat 0 has priority.
        let err = action_game_db(
            &conn,
            &code,
            1,
            &seat1_token,
            &json!({"type": "PassPriority"}),
            None,
        )
        .unwrap_err();
        assert_eq!(err.code, "action_rejected");
        assert_eq!(err.reason.as_deref(), Some("NotYourPriority"));

        // Seat 0 acts, revision increments, action is persisted.
        let played = action_game_db(
            &conn,
            &code,
            0,
            &host_token,
            &json!({"type": "PassPriority"}),
            None,
        )
        .unwrap();
        assert_eq!(played["revision"], 1);
        assert_eq!(played["legal_actions"].as_array().unwrap().len(), 0);
        let view0 = game_state_response(&conn, &code, 0, None).unwrap();
        assert_eq!(view0["revision"], 1);
        assert!(view0["state"]["players"][0]["hand"].as_array().unwrap().len() > 0);
        assert_eq!(view0["state"]["players"][1]["hand"].as_array().unwrap().len(), 0);
        let view1 = game_state_response(&conn, &code, 1, None).unwrap();
        assert!(view1["state"]["players"][1]["hand"].as_array().unwrap().len() > 0);
        assert_eq!(view1["state"]["players"][0]["hand"].as_array().unwrap().len(), 0);

        // Export -> import under a new code preserves state hash.
        let exported = export_game_db(&conn, &code, &host_token).unwrap();
        assert_eq!(exported["format"], "phase-authoritative-state-v1");
        let imported = import_game_db(&conn, &exported, Some("COPY01")).unwrap();
        assert_eq!(imported["game_code"], "COPY01");
        assert_eq!(imported["state_hash"], exported["state_hash"]);
        let restored = load_game(&conn, "COPY01").unwrap();
        assert_eq!(restored.revision, 1);
        assert_eq!(engine::state_digest(&restored.state), exported["state_hash"]);
        // Tampered hash is refused.
        let mut tampered = exported.clone();
        tampered["state_hash"] = json!("00".repeat(32));
        assert!(import_game_db(&conn, &tampered, Some("COPY02")).is_err());
    }

    #[test]
    fn replay_share_export_and_sqlite_restore_persist() {
        let dir = tempdir().unwrap();
        let conn = seeded(dir.path());
        let created = create_game_db(&conn, 7, "Full", "alice").unwrap();
        let code = created["game_code"].as_str().unwrap().to_string();
        let token = created["player_token"].as_str().unwrap().to_string();
        action_game_db(&conn, &code, 0, &token, &json!({"type": "PassPriority"}), None).unwrap();
        let shared = share_replay_db(&conn, &code).unwrap();
        let replay_token = shared["token"].as_str().unwrap().to_string();
        assert_eq!(shared["frames"], 1);
        let fetched = get_replay_db(&conn, &replay_token).unwrap();
        assert_eq!(fetched["frames_count"], 1);
        assert_eq!(fetched["frames"][0]["action"]["type"], "PassPriority");
        let export_file = dir.path().join("replay.json");
        write_json_file(&export_file, &fetched).unwrap();
        let body = read_json_file(&export_file).unwrap();
        let imported = import_replay_db(&conn, &body).unwrap();
        assert!(imported["imported"].as_bool().unwrap());

        // Reopen a fresh connection against the same data dir.
        drop(conn);
        let conn2 = seeded(dir.path());
        let restored = load_game(&conn2, &code).unwrap();
        assert_eq!(restored.revision, 1);
        assert!(get_replay_db(&conn2, &replay_token).is_ok());
        let count: i64 = conn2
            .query_row("SELECT COUNT(*) FROM actions WHERE code = ?1", [&code], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn cards_import_deck_check_and_lobbyonly_mode_guards() {
        let dir = tempdir().unwrap();
        let conn = seeded(dir.path());
        let (count, sha, _) =
            fixtures::import_cards_bytes(&conn, fixtures::CARD_EXPORT.as_bytes(), "unit").unwrap();
        assert_eq!(count, 3);
        assert_eq!(sha, sha256_hex(fixtures::CARD_EXPORT.as_bytes()));
        let list = cards_list_db(&conn, Some("bolt")).unwrap();
        assert_eq!(list["count"], 1);
        assert_eq!(list["cards"][0]["name"], "Lightning Bolt");
        assert_eq!(card_get_db(&conn, "Grizzly Bears").unwrap()["name"], "Grizzly Bears");

        let export = dir.path().join("export.json");
        fs::write(&export, fixtures::CARD_EXPORT).unwrap();
        let requests = dir.path().join("requests.json");
        fs::write(
            &requests,
            r#"[{"main_deck":["Lightning Bolt","Forest"],"selected_format":"standard","summary_only":false},
                {"main_deck":["Unknown Card"],"selected_format":"standard"}]"#,
        )
        .unwrap();
        let result = deck_check_json(&export, &requests).unwrap();
        assert_eq!(result[0]["valid"], true);
        assert_eq!(result[1]["valid"], false);
        assert_eq!(result[1]["missing"][0], "Unknown Card");

        let lobby = create_game_db(&conn, 1, "LobbyOnly", "alice").unwrap();
        let code = lobby["game_code"].as_str().unwrap();
        assert!(join_game_db(&conn, code, None).is_err());
        let token = lobby["player_token"].as_str().unwrap();
        assert!(action_game_db(&conn, code, 0, token, &json!({"type":"PassPriority"}), None).is_err());
    }

    #[test]
    fn deck_check_http_helper_and_coverage_report_are_bounded() {
        let requests = vec![
            json!({"main_deck": ["Lightning Bolt", "Forest"], "selected_format": "standard"}),
            json!({"main_deck": ["Unknown Card"], "selected_format": "standard"}),
        ];
        let results = deck_check_requests(fixtures::CARD_EXPORT.as_bytes(), &requests).unwrap();
        assert_eq!(results[0]["valid"], true);
        assert_eq!(results[1]["valid"], false);
        assert_eq!(results[1]["missing"][0], "Unknown Card");
        let dir = tempdir().unwrap();
        let conn = seeded(dir.path());
        let covered = coverage_report_json(&conn).unwrap();
        assert_eq!(covered["partial"], true);
        assert_eq!(covered["full_corpus_claim"], false);
        assert_eq!(covered["probe_summary"]["total"], 24);
        assert_eq!(covered["probe_summary"]["supported"], 23);
        let bad_export = deck_check_requests(b"{}", &requests);
        assert!(bad_export.is_err());
    }

    #[test]
    fn probe_matrix_and_coverage_report_are_honest_and_bounded() {
        let dir = tempdir().unwrap();
        let conn = seeded(dir.path());
        let matrix = probe_matrix_json(None).unwrap();
        assert_eq!(matrix["total"], 24);
        assert_eq!(matrix["supported"], 23);
        assert_eq!(matrix["unsupported"], 1);
        let ajani = matrix["results"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["card_name"] == "Ajani Goldmane")
            .unwrap();
        assert_eq!(ajani["supported"], false);
        assert!(!ajani["gap_labels"].as_array().unwrap().is_empty());
        let coverage = coverage_report_json(&conn).unwrap();
        assert_eq!(coverage["partial"], true);
        assert_eq!(coverage["full_corpus_claim"], false);
        assert!(coverage["blocked"][0].as_str().unwrap().contains("P08-02"));
        let limited = probe_matrix_json(Some(vec![
            "Lightning Bolt".into(),
            "Unknown Card".into(),
        ]))
        .unwrap();
        assert_eq!(limited["total"], 2);
        assert_eq!(limited["supported"], 1);
        assert_eq!(limited["results"][1]["found"], false);
    }
}
