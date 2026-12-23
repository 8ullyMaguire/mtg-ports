//! P06 — clean-room Cockatrice client + Servatrice server port.
//!
//! One binary with `serve` (HTTP + WebSocket + embedded UI) and `client`
//! (headless CLI verbs). All state lives in SQLite under `--data-dir`; card
//! records come from user files or the committed clean-room fixture only.

use anyhow::Result;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use futures_util::{SinkExt, StreamExt};
use port_core::{health_payload, open_db, record_provenance, resolve_data_dir, sha256_hex};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::broadcast;

const PORT_ID: &str = "p06-cockatrice";
const MIGRATION: (&str, &str) = ("0001_init", include_str!("../migrations/0001_init.sql"));
const FIXTURE_CARDS: &str = include_str!("../fixtures/cards.jsonl");
const SEAT_COLORS: [&str; 8] = [
    "#c0392b", "#2980b9", "#27ae60", "#8e44ad", "#d35400", "#16a085", "#7f8c8d", "#b7950b",
];

type Db = Arc<Mutex<Connection>>;

#[derive(Clone)]
struct AppState {
    db: Db,
    tx: broadcast::Sender<Value>,
}

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

#[derive(ClapParser)]
#[command(
    name = "port-p06-cockatrice",
    version,
    about = "Local clean-room Cockatrice client + Servatrice server port"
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
        #[arg(long, default_value = "127.0.0.1:18106")]
        addr: String,
    },
    Client {
        #[command(subcommand)]
        cmd: ClientCmd,
    },
}

#[derive(Subcommand)]
enum ClientCmd {
    Register {
        user: String,
        password: String,
        #[arg(long)]
        role: Option<String>,
    },
    Login {
        user: String,
        password: String,
        #[arg(long)]
        ip: Option<String>,
    },
    Logout {
        #[arg(long)]
        user: Option<String>,
        #[arg(long)]
        token: Option<String>,
    },
    RoomCreate {
        name: String,
        #[arg(long)]
        owner: String,
        #[arg(long, default_value = "public")]
        visibility: String,
        #[arg(long)]
        password: Option<String>,
        #[arg(long, default_value = "all")]
        spectator_policy: String,
        #[arg(long)]
        motd: Option<String>,
    },
    RoomList {
        #[arg(long)]
        actor: Option<String>,
    },
    RoomInfo {
        room: String,
        #[arg(long)]
        actor: Option<String>,
    },
    Join {
        room: String,
        user: String,
        #[arg(long, default_value = "player")]
        role: String,
        #[arg(long)]
        password: Option<String>,
        #[arg(long)]
        seat: Option<u32>,
        #[arg(long)]
        ip: Option<String>,
    },
    Leave {
        room: String,
        user: String,
    },
    SeatAssign {
        room: String,
        seat: u32,
        user: String,
        #[arg(long)]
        color: Option<String>,
    },
    SeatLife {
        room: String,
        seat: u32,
        #[arg(long)]
        delta: Option<i64>,
        #[arg(long)]
        set: Option<i64>,
    },
    SeatCounter {
        room: String,
        seat: u32,
        name: String,
        #[arg(long)]
        delta: i64,
    },
    SeatColor {
        room: String,
        seat: u32,
        color: String,
    },
    PermanentCreate {
        room: String,
        #[arg(long)]
        user: String,
        name: Option<String>,
        #[arg(long)]
        card_id: Option<String>,
        #[arg(long)]
        token: bool,
        #[arg(long)]
        power: Option<String>,
        #[arg(long)]
        toughness: Option<String>,
        #[arg(long)]
        pt: Option<String>,
        #[arg(long)]
        annotation: Option<String>,
        #[arg(long)]
        controller: Option<String>,
    },
    PermanentUpdate {
        id: String,
        #[arg(long)]
        actor: Option<String>,
        #[arg(long)]
        power: Option<String>,
        #[arg(long)]
        toughness: Option<String>,
        #[arg(long)]
        pt: Option<String>,
        #[arg(long)]
        annotation: Option<String>,
        #[arg(long)]
        tapped: Option<bool>,
    },
    PermanentCounter {
        id: String,
        name: String,
        #[arg(long)]
        delta: i64,
        #[arg(long)]
        actor: Option<String>,
    },
    Attach {
        card: String,
        target: String,
        #[arg(long)]
        actor: Option<String>,
    },
    Detach {
        card: String,
        #[arg(long)]
        actor: Option<String>,
    },
    Dice {
        room: String,
        #[arg(long)]
        user: String,
        #[arg(long, default_value_t = 6)]
        sides: u32,
        #[arg(long, default_value_t = 1)]
        count: u32,
    },
    Coin {
        room: String,
        #[arg(long)]
        user: String,
        #[arg(long, default_value_t = 1)]
        count: u32,
    },
    SideboardAdd {
        room: String,
        user: String,
        card: String,
        #[arg(long, default_value_t = 1)]
        qty: i64,
    },
    SideboardRemove {
        room: String,
        user: String,
        card: String,
        #[arg(long)]
        qty: Option<i64>,
    },
    SideboardList {
        room: String,
        user: String,
    },
    Start {
        room: String,
        #[arg(long)]
        actor: String,
    },
    Concede {
        room: String,
        user: String,
    },
    Restart {
        room: String,
        #[arg(long)]
        actor: String,
    },
    Undo {
        room: String,
        #[arg(long)]
        actor: Option<String>,
    },
    Redo {
        room: String,
        #[arg(long)]
        actor: Option<String>,
    },
    ChatSend {
        room: String,
        user: String,
        message: String,
    },
    ChatHistory {
        room: String,
        #[arg(long)]
        user: Option<String>,
    },
    Presence {
        #[arg(long)]
        actor: Option<String>,
        #[arg(long)]
        room: Option<String>,
    },
    BuddyAdd {
        user: String,
        buddy: String,
    },
    BuddyRemove {
        user: String,
        buddy: String,
    },
    BuddyList {
        user: String,
    },
    IgnoreAdd {
        user: String,
        ignored: String,
    },
    IgnoreRemove {
        user: String,
        ignored: String,
    },
    IgnoreList {
        user: String,
    },
    Notifications {
        user: String,
    },
    MotdGet {
        #[arg(long)]
        room: Option<String>,
    },
    MotdSet {
        actor: String,
        text: String,
    },
    RoleSet {
        actor: String,
        user: String,
        role: String,
    },
    BanAdd {
        actor: String,
        #[arg(long)]
        user: Option<String>,
        #[arg(long)]
        ip: Option<String>,
        #[arg(long)]
        reason: Option<String>,
        #[arg(long)]
        expires_at: Option<i64>,
        #[arg(long)]
        expires_in: Option<i64>,
    },
    BanRemove {
        actor: String,
        id: i64,
    },
    BanList {
        actor: String,
    },
    SpectatorAllow {
        room: String,
        #[arg(long)]
        actor: String,
        user: String,
    },
    LogExport {
        room: String,
        file: PathBuf,
    },
    ReplayShare {
        room: String,
        #[arg(long)]
        actor: Option<String>,
    },
    ReplayGet {
        token: String,
    },
    Audit {
        actor: String,
    },
    ImportCards {
        file: PathBuf,
    },
    Cards {
        #[arg(long)]
        q: Option<String>,
    },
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
    seed_cards(&conn, &data_dir)?;
    let db: Db = Arc::new(Mutex::new(conn));
    match cli
        .command
        .unwrap_or(Command::Serve { addr: "127.0.0.1:18106".into() })
    {
        Command::Serve { addr } => {
            let (tx, _) = broadcast::channel(512);
            let state = AppState { db: db.clone(), tx };
            let app = router(state);
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(async move {
                let listener = tokio::net::TcpListener::bind(&addr).await?;
                eprintln!("port-p06-cockatrice listening on http://{addr}");
                axum::serve(listener, app).await?;
                Ok::<(), anyhow::Error>(())
            })?;
        }
        Command::Client { cmd } => {
            let value = run_client(&db, cmd)?;
            print_json(&value);
        }
    }
    Ok(())
}

fn print_json(value: &Value) {
    println!("{}", serde_json::to_string_pretty(value).unwrap_or_else(|_| "null".into()));
}

fn run_client(db: &Db, cmd: ClientCmd) -> Result<Value> {
    let conn = db.lock().unwrap();
    let value = match cmd {
        ClientCmd::Register { user, password, role } => {
            api_anyhow(register(&conn, &json!({"user": user, "password": password, "role": role})))?
        }
        ClientCmd::Login { user, password, ip } => {
            api_anyhow(login(&conn, &json!({"user": user, "password": password, "ip": ip})))?
        }
        ClientCmd::Logout { user, token } => {
            api_anyhow(logout(&conn, &json!({"user": user, "token": token})))?
        }
        ClientCmd::RoomCreate {
            name,
            owner,
            visibility,
            password,
            spectator_policy,
            motd,
        } => api_anyhow(create_room(
            &conn,
            &json!({
                "name": name, "owner": owner, "visibility": visibility,
                "password": password, "spectator_policy": spectator_policy, "motd": motd
            }),
        ))?,
        ClientCmd::RoomList { actor } => api_anyhow(list_rooms(&conn, actor.as_deref()))?,
        ClientCmd::RoomInfo { room, actor } => {
            api_anyhow(get_room(&conn, &room, actor.as_deref()))?
        }
        ClientCmd::Join { room, user, role, password, seat, ip } => api_anyhow(join_room(
            &conn,
            &room,
            &json!({"user": user, "role": role, "password": password, "seat": seat, "ip": ip}),
        ))?,
        ClientCmd::Leave { room, user } => {
            api_anyhow(leave_room(&conn, &room, &json!({"user": user})))?
        }
        ClientCmd::SeatAssign { room, seat, user, color } => api_anyhow(assign_seat(
            &conn,
            &room,
            &json!({"seat": seat, "user": user, "color": color}),
        ))?,
        ClientCmd::SeatLife { room, seat, delta, set } => api_anyhow(seat_life(
            &conn,
            &room,
            &json!({"seat": seat, "delta": delta, "life": set}),
        ))?,
        ClientCmd::SeatCounter { room, seat, name, delta } => api_anyhow(seat_counter(
            &conn,
            &room,
            &json!({"seat": seat, "name": name, "delta": delta}),
        ))?,
        ClientCmd::SeatColor { room, seat, color } => api_anyhow(seat_color(
            &conn,
            &room,
            &json!({"seat": seat, "color": color}),
        ))?,
        ClientCmd::PermanentCreate {
            room,
            user,
            name,
            card_id,
            token,
            power,
            toughness,
            pt,
            annotation,
            controller,
        } => api_anyhow(create_permanent(
            &conn,
            &room,
            &json!({
                "user": user, "name": name, "card_id": card_id, "token": token,
                "power": power, "toughness": toughness, "pt": pt,
                "annotation": annotation, "controller": controller
            }),
        ))?,
        ClientCmd::PermanentUpdate {
            id,
            actor,
            power,
            toughness,
            pt,
            annotation,
            tapped,
        } => {
            let mut body = json!({"actor": actor.unwrap_or_default()});
            if let Some(v) = power {
                body["power"] = json!(v);
            }
            if let Some(v) = toughness {
                body["toughness"] = json!(v);
            }
            if let Some(v) = pt {
                body["pt"] = json!(v);
            }
            if let Some(v) = annotation {
                body["annotation"] = json!(v);
            }
            if let Some(v) = tapped {
                body["tapped"] = json!(v);
            }
            api_anyhow(update_permanent(&conn, &id, &body))?
        }
        ClientCmd::PermanentCounter { id, name, delta, actor } => api_anyhow(permanent_counter(
            &conn,
            &id,
            &json!({"name": name, "delta": delta, "actor": actor}),
        ))?,
        ClientCmd::Attach { card, target, actor } => api_anyhow(attach_card(
            &conn,
            &card,
            &json!({"target": target, "actor": actor}),
        ))?,
        ClientCmd::Detach { card, actor } => {
            api_anyhow(detach_card(&conn, &card, &json!({"actor": actor})))?
        }
        ClientCmd::Dice { room, user, sides, count } => api_anyhow(roll_dice(
            &conn,
            &room,
            &json!({"user": user, "sides": sides, "count": count}),
        ))?,
        ClientCmd::Coin { room, user, count } => {
            api_anyhow(flip_coin(&conn, &room, &json!({"user": user, "count": count})))?
        }
        ClientCmd::SideboardAdd { room, user, card, qty } => api_anyhow(sideboard_change(
            &conn,
            &room,
            &json!({"user": user, "card": card, "qty": qty}),
        ))?,
        ClientCmd::SideboardRemove { room, user, card, qty } => api_anyhow(sideboard_remove(
            &conn,
            &room,
            &json!({"user": user, "card": card, "qty": qty}),
        ))?,
        ClientCmd::SideboardList { room, user } => {
            api_anyhow(sideboard_list(&conn, &room, &user))?
        }
        ClientCmd::Start { room, actor } => {
            api_anyhow(start_game(&conn, &room, &json!({"actor": actor})))?
        }
        ClientCmd::Concede { room, user } => {
            api_anyhow(concede_game(&conn, &room, &json!({"user": user})))?
        }
        ClientCmd::Restart { room, actor } => {
            api_anyhow(restart_game(&conn, &room, &json!({"actor": actor})))?
        }
        ClientCmd::Undo { room, actor } => {
            api_anyhow(undo_action(&conn, &room, &json!({"actor": actor})))?
        }
        ClientCmd::Redo { room, actor } => {
            api_anyhow(redo_action(&conn, &room, &json!({"actor": actor})))?
        }
        ClientCmd::ChatSend { room, user, message } => api_anyhow(send_chat(
            &conn,
            &room,
            &json!({"user": user, "message": message}),
        ))?,
        ClientCmd::ChatHistory { room, user } => {
            api_anyhow(chat_history(&conn, &room, user.as_deref()))?
        }
        ClientCmd::Presence { actor, room } => {
            api_anyhow(presence_view(&conn, room.as_deref(), actor.as_deref()))?
        }
        ClientCmd::BuddyAdd { user, buddy } => {
            api_anyhow(buddy_add(&conn, &json!({"user": user, "buddy": buddy})))?
        }
        ClientCmd::BuddyRemove { user, buddy } => {
            api_anyhow(buddy_remove(&conn, &json!({"user": user, "buddy": buddy})))?
        }
        ClientCmd::BuddyList { user } => api_anyhow(buddy_list(&conn, &user))?,
        ClientCmd::IgnoreAdd { user, ignored } => {
            api_anyhow(ignore_add(&conn, &json!({"user": user, "ignored": ignored})))?
        }
        ClientCmd::IgnoreRemove { user, ignored } => {
            api_anyhow(ignore_remove(&conn, &json!({"user": user, "ignored": ignored})))?
        }
        ClientCmd::IgnoreList { user } => api_anyhow(ignore_list(&conn, &user))?,
        ClientCmd::Notifications { user } => api_anyhow(notifications_list(&conn, &user))?,
        ClientCmd::MotdGet { room } => api_anyhow(motd_get(&conn, room.as_deref()))?,
        ClientCmd::MotdSet { actor, text } => {
            api_anyhow(motd_set(&conn, &json!({"actor": actor, "text": text})))?
        }
        ClientCmd::RoleSet { actor, user, role } => api_anyhow(set_user_role(
            &conn,
            &json!({"actor": actor, "user": user, "role": role}),
        ))?,
        ClientCmd::BanAdd {
            actor,
            user,
            ip,
            reason,
            expires_at,
            expires_in,
        } => api_anyhow(ban_add(
            &conn,
            &json!({
                "actor": actor, "user": user, "ip": ip, "reason": reason,
                "expires_at": expires_at, "expires_in": expires_in
            }),
        ))?,
        ClientCmd::BanRemove { actor, id } => {
            api_anyhow(ban_remove(&conn, &json!({"actor": actor, "id": id})))?
        }
        ClientCmd::BanList { actor } => api_anyhow(ban_list(&conn, &actor))?,
        ClientCmd::SpectatorAllow { room, actor, user } => api_anyhow(allow_spectator(
            &conn,
            &room,
            &json!({"actor": actor, "user": user}),
        ))?,
        ClientCmd::LogExport { room, file } => {
            let events = api_anyhow(room_events(&conn, &room))?;
            let mut out = String::new();
            for event in &events {
                out.push_str(&event.to_string());
                out.push('\n');
            }
            std::fs::write(&file, out)?;
            json!({"room": room, "exported": events.len(), "file": file.display().to_string()})
        }
        ClientCmd::ReplayShare { room, actor } => {
            api_anyhow(replay_share(&conn, &room, &json!({"actor": actor})))?
        }
        ClientCmd::ReplayGet { token } => api_anyhow(replay_get(&conn, &token))?,
        ClientCmd::Audit { actor } => api_anyhow(audit_list(&conn, &actor))?,
        ClientCmd::ImportCards { file } => {
            let text = std::fs::read_to_string(&file)?;
            let count = api_anyhow(import_cards_jsonl(&conn, &text))?;
            json!({"imported": count, "file": file.display().to_string()})
        }
        ClientCmd::Cards { q } => api_anyhow(search_cards(&conn, q.as_deref()))?,
    };
    Ok(value)
}

// ---------------------------------------------------------------------------
// Errors and shared helpers
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct AppError {
    status: StatusCode,
    code: &'static str,
    message: String,
}

type ApiResult<T> = Result<T, AppError>;

fn bad(message: impl Into<String>) -> AppError {
    AppError { status: StatusCode::BAD_REQUEST, code: "bad_request", message: message.into() }
}
fn unauthorized(message: impl Into<String>) -> AppError {
    AppError { status: StatusCode::UNAUTHORIZED, code: "unauthorized", message: message.into() }
}
fn forbidden(message: impl Into<String>) -> AppError {
    AppError { status: StatusCode::FORBIDDEN, code: "forbidden", message: message.into() }
}
fn not_found(message: impl Into<String>) -> AppError {
    AppError { status: StatusCode::NOT_FOUND, code: "not_found", message: message.into() }
}
fn conflict(message: impl Into<String>) -> AppError {
    AppError { status: StatusCode::CONFLICT, code: "conflict", message: message.into() }
}

impl From<rusqlite::Error> for AppError {
    fn from(err: rusqlite::Error) -> Self {
        AppError {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            code: "db_error",
            message: err.to_string(),
        }
    }
}

impl From<serde_json::Error> for AppError {
    fn from(err: serde_json::Error) -> Self {
        AppError { status: StatusCode::BAD_REQUEST, code: "bad_json", message: err.to_string() }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let status = self.status;
        (
            status,
            Json(json!({
                "error": self.code,
                "message": self.message,
                "status": status.as_u16()
            })),
        )
            .into_response()
    }
}

fn api_anyhow<T>(result: ApiResult<T>) -> Result<T> {
    result.map_err(|e| anyhow::anyhow!("{}: {}", e.code, e.message))
}

fn api_response(result: ApiResult<Value>) -> Response {
    match result {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err(err) => err.into_response(),
    }
}

fn now_epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn hash_password(password: &str) -> String {
    sha256_hex(format!("port-p06-cockatrice:{password}").as_bytes())
}

static TOKEN_COUNTER: AtomicU64 = AtomicU64::new(1);

fn new_token(prefix: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let counter = TOKEN_COUNTER.fetch_add(1, Ordering::Relaxed);
    let digest = sha256_hex(format!("{prefix}:{nanos}:{counter}").as_bytes());
    format!("{prefix}-{}", &digest[..24])
}

fn body_str(body: &Value, key: &str) -> Option<String> {
    body.get(key).and_then(|v| v.as_str()).map(|s| s.to_string())
}

fn require_str(body: &Value, key: &str) -> ApiResult<String> {
    body_str(body, key)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| bad(format!("{key} is required")))
}

fn meta_get(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT value FROM meta WHERE key = ?1", [key], |row| row.get(0)).ok()
}

fn meta_set(conn: &Connection, key: &str, value: &str) -> ApiResult<()> {
    conn.execute(
        "INSERT INTO meta(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

fn next_id(conn: &Connection, prefix: &str) -> ApiResult<String> {
    let key = format!("seq_{prefix}");
    let current: i64 = meta_get(conn, &key).and_then(|v| v.parse().ok()).unwrap_or(0);
    let next = current + 1;
    meta_set(conn, &key, &next.to_string())?;
    Ok(format!("{prefix}-{next}"))
}

fn validate_username(user: &str) -> ApiResult<()> {
    if user.is_empty() || user.len() > 32 {
        return Err(bad("user must be 1..32 characters"));
    }
    if !user.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err(bad("user may only contain ascii letters, digits, '_' and '-'"));
    }
    Ok(())
}

fn user_exists(conn: &Connection, user: &str) -> ApiResult<bool> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM users WHERE name = ?1", [user], |r| r.get(0))?;
    Ok(count > 0)
}

fn require_user_exists(conn: &Connection, user: &str) -> ApiResult<()> {
    if !user_exists(conn, user)? {
        return Err(not_found(format!("user {user} not found")));
    }
    Ok(())
}

fn is_admin(conn: &Connection, user: &str) -> bool {
    conn.query_row("SELECT role FROM users WHERE name = ?1", [user], |r| r.get::<_, String>(0))
        .ok()
        .map(|role| role == "admin")
        .unwrap_or(false)
}

fn require_admin(conn: &Connection, actor: &str) -> ApiResult<()> {
    if !is_admin(conn, actor) {
        return Err(forbidden("admin role required"));
    }
    Ok(())
}

fn audit(conn: &Connection, actor: Option<&str>, action: &str, detail: &str) -> ApiResult<()> {
    conn.execute(
        "INSERT INTO audit_log(actor, action, detail) VALUES (?1, ?2, ?3)",
        params![actor, action, detail],
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Auth, sessions, presence, bans
// ---------------------------------------------------------------------------

fn register(conn: &Connection, body: &Value) -> ApiResult<Value> {
    let user = require_str(body, "user")?;
    validate_username(&user)?;
    let password = require_str(body, "password")?;
    let role = body_str(body, "role").unwrap_or_else(|| "user".into());
    if role != "user" && role != "admin" {
        return Err(bad("only user and admin roles are supported; moderator tier does not exist"));
    }
    if user_exists(conn, &user)? {
        return Err(conflict(format!("user {user} already exists")));
    }
    if role == "admin" {
        let admins: i64 =
            conn.query_row("SELECT COUNT(*) FROM users WHERE role = 'admin'", [], |r| r.get(0))?;
        let actor = body_str(body, "actor").unwrap_or_default();
        if admins > 0 && !is_admin(conn, &actor) {
            return Err(forbidden("admin role requires an existing admin actor"));
        }
    }
    conn.execute(
        "INSERT INTO users(name, password_hash, role) VALUES (?1, ?2, ?3)",
        params![user, hash_password(&password), role],
    )?;
    audit(conn, Some(&user), "register", &format!("role={role}"))?;
    Ok(json!({"user": user, "role": role}))
}

fn notify_buddies_online(conn: &Connection, user: &str) -> ApiResult<()> {
    let watchers: Vec<String> = {
        let mut stmt = conn.prepare("SELECT user FROM buddies WHERE buddy = ?1 ORDER BY user")?;
        let rows = stmt.query_map([user], |row| row.get::<_, String>(0))?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    for watcher in watchers {
        conn.execute(
            "INSERT INTO notifications(user, kind, payload) VALUES (?1, 'buddy_online', ?2)",
            params![watcher, json!({"user": user}).to_string()],
        )?;
    }
    Ok(())
}

fn login(conn: &Connection, body: &Value) -> ApiResult<Value> {
    let user = require_str(body, "user")?;
    let password = require_str(body, "password")?;
    let row: Option<(String, String)> = conn
        .query_row(
            "SELECT password_hash, role FROM users WHERE name = ?1",
            [&user],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((stored_hash, role)) = row else {
        return Err(unauthorized("invalid user or password"));
    };
    if stored_hash != hash_password(&password) {
        return Err(unauthorized("invalid user or password"));
    }
    let ip = body_str(body, "ip");
    ensure_not_banned(conn, Some(&user), ip.as_deref())?;
    let token = new_token("tok");
    conn.execute(
        "INSERT INTO sessions(token, user, kind) VALUES (?1, ?2, 'http')",
        params![token, user],
    )?;
    notify_buddies_online(conn, &user)?;
    audit(conn, Some(&user), "login", "")?;
    Ok(json!({"token": token, "user": user, "role": role, "online": true}))
}

fn logout(conn: &Connection, body: &Value) -> ApiResult<Value> {
    let token = body_str(body, "token");
    let user = body_str(body, "user");
    if token.is_none() && user.is_none() {
        return Err(bad("token or user is required"));
    }
    let removed = if let Some(token) = &token {
        conn.execute("DELETE FROM sessions WHERE token = ?1", [token])?
    } else {
        conn.execute("DELETE FROM sessions WHERE user = ?1", [user.as_deref().unwrap_or("")])?
    };
    if let Some(u) = &user {
        audit(conn, Some(u), "logout", "")?;
    }
    Ok(json!({"logged_out": removed}))
}

fn ban_active(expires_at: Option<i64>, now: i64) -> bool {
    expires_at.map(|e| e > now).unwrap_or(true)
}

fn active_ban(conn: &Connection, user: Option<&str>, ip: Option<&str>) -> ApiResult<Option<Value>> {
    let mut stmt =
        conn.prepare("SELECT id, user, ip, reason, expires_at FROM bans WHERE active = 1")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, Option<i64>>(4)?,
        ))
    })?;
    let now = now_epoch();
    for row in rows {
        let (id, ban_user, ban_ip, reason, expires_at) = row?;
        let user_match = user
            .zip(ban_user.as_deref())
            .map(|(a, b)| a == b)
            .unwrap_or(false);
        let ip_match = ip
            .zip(ban_ip.as_deref())
            .map(|(a, b)| a == b)
            .unwrap_or(false);
        if (user_match || ip_match) && ban_active(expires_at, now) {
            return Ok(Some(json!({
                "id": id,
                "user": ban_user,
                "ip": ban_ip,
                "reason": reason,
                "expires_at": expires_at
            })));
        }
    }
    Ok(None)
}

fn ensure_not_banned(conn: &Connection, user: Option<&str>, ip: Option<&str>) -> ApiResult<()> {
    if let Some(ban) = active_ban(conn, user, ip)? {
        return Err(forbidden(format!("banned: {}", ban)));
    }
    Ok(())
}

fn presence_view(conn: &Connection, room: Option<&str>, actor: Option<&str>) -> ApiResult<Value> {
    let online: Vec<String> = {
        let mut stmt = conn.prepare("SELECT DISTINCT user FROM sessions ORDER BY user")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    let nicks: Vec<String> = {
        let mut stmt = conn.prepare("SELECT name FROM users ORDER BY name")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    let mut out = json!({
        "clients": online,
        "online": online,
        "nicks": nicks,
        "users": nicks
    });
    if let Some(room_id) = room {
        fetch_room(conn, room_id)?;
        let players: Vec<String> = {
            let mut stmt = conn.prepare(
                "SELECT user FROM room_members WHERE room_id = ?1 AND role = 'player' ORDER BY user",
            )?;
            let rows = stmt.query_map([room_id], |r| r.get::<_, String>(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let spectators: Vec<String> = {
            let mut stmt = conn.prepare(
                "SELECT user FROM room_members WHERE room_id = ?1 AND role = 'spectator' ORDER BY user",
            )?;
            let rows = stmt.query_map([room_id], |r| r.get::<_, String>(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let online_set: HashSet<&str> = online.iter().map(|s| s.as_str()).collect();
        let clients: Vec<String> = players
            .iter()
            .chain(spectators.iter())
            .filter(|u| online_set.contains(u.as_str()))
            .cloned()
            .collect();
        out["players"] = json!(players);
        out["spectators"] = json!(spectators);
        out["room_clients"] = json!(clients);
        out["room"] = json!(room_id);
    }
    if let Some(actor) = actor {
        require_user_exists(conn, actor)?;
        let buddies_online: Vec<String> = {
            let mut stmt = conn.prepare(
                "SELECT b.buddy FROM buddies b WHERE b.user = ?1 AND EXISTS (SELECT 1 FROM sessions s WHERE s.user = b.buddy) ORDER BY b.buddy",
            )?;
            let rows = stmt.query_map([actor], |r| r.get::<_, String>(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let unread: i64 = conn.query_row(
            "SELECT COUNT(*) FROM notifications WHERE user = ?1",
            [actor],
            |r| r.get(0),
        )?;
        out["buddies_online"] = json!(buddies_online);
        out["unread_notifications"] = json!(unread);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Rooms, membership, privacy, spectators
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct RoomRow {
    id: String,
    name: String,
    owner: String,
    visibility: String,
    password_hash: Option<String>,
    spectator_policy: String,
    motd: Option<String>,
    started: i64,
    created_at: String,
}

fn fetch_room(conn: &Connection, room_id: &str) -> ApiResult<RoomRow> {
    let room = conn
        .query_row(
            "SELECT id, name, owner, visibility, password_hash, spectator_policy, motd, started, created_at FROM rooms WHERE id = ?1",
            [room_id],
            |r| {
                Ok(RoomRow {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    owner: r.get(2)?,
                    visibility: r.get(3)?,
                    password_hash: r.get(4)?,
                    spectator_policy: r.get(5)?,
                    motd: r.get(6)?,
                    started: r.get(7)?,
                    created_at: r.get(8)?,
                })
            },
        )
        .optional()?;
    room.ok_or_else(|| not_found(format!("room {room_id} not found")))
}

fn member_role(conn: &Connection, room_id: &str, user: &str) -> Option<String> {
    conn.query_row(
        "SELECT role FROM room_members WHERE room_id = ?1 AND user = ?2",
        params![room_id, user],
        |r| r.get::<_, String>(0),
    )
    .ok()
}

fn room_visible(conn: &Connection, room: &RoomRow, actor: Option<&str>) -> bool {
    if room.visibility == "public" {
        return true;
    }
    let Some(actor) = actor else {
        return false;
    };
    room.owner == actor || member_role(conn, &room.id, actor).is_some() || is_admin(conn, actor)
}

fn seat_rows(conn: &Connection, room_id: &str) -> ApiResult<Vec<Value>> {
    let mut stmt = conn.prepare(
        "SELECT seat, user, life, color, counters FROM seats WHERE room_id = ?1 ORDER BY seat",
    )?;
    let rows = stmt.query_map([room_id], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, String>(4)?,
        ))
    })?;
    let mut seats = Vec::new();
    for row in rows {
        let (seat, user, life, color, counters) = row?;
        seats.push(json!({
            "seat": seat,
            "user": user,
            "life": life,
            "color": color,
            "counters": parse_counters(&counters)
        }));
    }
    Ok(seats)
}

fn member_rows(conn: &Connection, room_id: &str) -> ApiResult<Vec<Value>> {
    let mut stmt = conn.prepare(
        "SELECT user, role, seat, conceded FROM room_members WHERE room_id = ?1 ORDER BY joined_at, user",
    )?;
    let rows = stmt.query_map([room_id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<i64>>(2)?,
            r.get::<_, i64>(3)?,
        ))
    })?;
    let mut members = Vec::new();
    for row in rows {
        let (user, role, seat, conceded) = row?;
        members.push(json!({
            "user": user,
            "role": role,
            "seat": seat,
            "conceded": conceded != 0
        }));
    }
    Ok(members)
}

fn room_json(conn: &Connection, room: &RoomRow) -> ApiResult<Value> {
    let seats = seat_rows(conn, &room.id)?;
    let members = member_rows(conn, &room.id)?;
    let global_motd = meta_get(conn, "motd").unwrap_or_default();
    Ok(json!({
        "id": room.id,
        "name": room.name,
        "owner": room.owner,
        "visibility": room.visibility,
        "password_protected": room.password_hash.is_some(),
        "spectator_policy": room.spectator_policy,
        "motd": room.motd,
        "global_motd": global_motd,
        "started": room.started != 0,
        "created_at": room.created_at,
        "seats": seats,
        "members": members
    }))
}

fn create_room(conn: &Connection, body: &Value) -> ApiResult<Value> {
    let name = require_str(body, "name")?;
    let owner = require_str(body, "owner")?;
    require_user_exists(conn, &owner)?;
    let visibility = body_str(body, "visibility").unwrap_or_else(|| "public".into());
    if visibility != "public" && visibility != "private" {
        return Err(bad("visibility must be public or private"));
    }
    let password_hash = if visibility == "private" {
        let password = require_str(body, "password")?;
        Some(hash_password(&password))
    } else {
        None
    };
    let policy = body_str(body, "spectator_policy").unwrap_or_else(|| "all".into());
    if !matches!(policy.as_str(), "all" | "none" | "allowlist") {
        return Err(bad("spectator_policy must be all, none or allowlist"));
    }
    let motd = body_str(body, "motd");
    let id = next_id(conn, "room")?;
    conn.execute(
        "INSERT INTO rooms(id, name, owner, visibility, password_hash, spectator_policy, motd) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![id, name, owner, visibility, password_hash, policy, motd],
    )?;
    audit(conn, Some(&owner), "room_create", &format!("{id} {visibility} {policy}"))?;
    let room = fetch_room(conn, &id)?;
    log_event(conn, &id, "room_create", Some(&owner), &json!({"name": room.name}))?;
    room_json(conn, &room)
}

fn list_rooms(conn: &Connection, actor: Option<&str>) -> ApiResult<Value> {
    let mut stmt = conn.prepare(
        "SELECT id, name, owner, visibility, password_hash, spectator_policy, motd, started, created_at FROM rooms ORDER BY created_at, id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(RoomRow {
            id: r.get(0)?,
            name: r.get(1)?,
            owner: r.get(2)?,
            visibility: r.get(3)?,
            password_hash: r.get(4)?,
            spectator_policy: r.get(5)?,
            motd: r.get(6)?,
            started: r.get(7)?,
            created_at: r.get(8)?,
        })
    })?;
    let mut rooms = Vec::new();
    for row in rows {
        let room = row?;
        if room_visible(conn, &room, actor) {
            rooms.push(room_json(conn, &room)?);
        }
    }
    Ok(json!({"rooms": rooms, "global_motd": meta_get(conn, "motd").unwrap_or_default()}))
}

fn get_room(conn: &Connection, room_id: &str, actor: Option<&str>) -> ApiResult<Value> {
    let room = fetch_room(conn, room_id)?;
    if !room_visible(conn, &room, actor) {
        return Err(forbidden("private room"));
    }
    let mut value = room_json(conn, &room)?;
    value["permanents"] = json!(permanent_rows(conn, room_id)?);
    value["chat"] = json!(chat_history(conn, room_id, actor)?["messages"]);
    Ok(value)
}

fn join_room(conn: &Connection, room_id: &str, body: &Value) -> ApiResult<Value> {
    let user = require_str(body, "user")?;
    require_user_exists(conn, &user)?;
    let ip = body_str(body, "ip");
    ensure_not_banned(conn, Some(&user), ip.as_deref())?;
    let room = fetch_room(conn, room_id)?;
    let role = body_str(body, "role").unwrap_or_else(|| "player".into());
    if role != "player" && role != "spectator" {
        return Err(bad("role must be player or spectator"));
    }
    if let Some(existing) = member_role(conn, room_id, &user) {
        return Ok(json!({
            "room_id": room_id,
            "user": user,
            "role": existing,
            "joined": true,
            "already_member": true,
            "room": room_json(conn, &room)?
        }));
    }
    if let Some(expected) = &room.password_hash {
        let supplied = body_str(body, "password").unwrap_or_default();
        if hash_password(&supplied) != *expected {
            return Err(forbidden("bad room password"));
        }
    }
    let mut seat_out: Option<i64> = None;
    if role == "spectator" {
        match room.spectator_policy.as_str() {
            "none" => return Err(forbidden("spectators are disabled for this room")),
            "allowlist" => {
                let allowed: i64 = conn.query_row(
                    "SELECT COUNT(*) FROM room_spectators_allow WHERE room_id = ?1 AND user = ?2",
                    params![room_id, user],
                    |r| r.get(0),
                )?;
                if allowed == 0 {
                    return Err(forbidden("user is not on the spectator allowlist"));
                }
            }
            _ => {}
        }
        conn.execute(
            "INSERT INTO room_members(room_id, user, role) VALUES (?1, ?2, 'spectator')",
            params![room_id, user],
        )?;
    } else {
        let requested = body.get("seat").and_then(|v| v.as_u64()).map(|v| v as i64);
        let seat = if let Some(seat) = requested {
            if !(1..=8).contains(&seat) {
                return Err(bad("seat must be 1..8"));
            }
            seat
        } else {
            let mut chosen = None;
            for candidate in 1..=8_i64 {
                let occupied: i64 = conn.query_row(
                    "SELECT COUNT(*) FROM seats WHERE room_id = ?1 AND seat = ?2",
                    params![room_id, candidate],
                    |r| r.get(0),
                )?;
                if occupied == 0 {
                    chosen = Some(candidate);
                    break;
                }
            }
            chosen.ok_or_else(|| conflict("room is full"))?
        };
        let occupied: Option<String> = conn
            .query_row(
                "SELECT user FROM seats WHERE room_id = ?1 AND seat = ?2",
                params![room_id, seat],
                |r| r.get(0),
            )
            .optional()?;
        if occupied.is_some() {
            return Err(conflict(format!("seat {seat} is occupied")));
        }
        let color = body_str(body, "color")
            .unwrap_or_else(|| SEAT_COLORS[(seat as usize - 1) % SEAT_COLORS.len()].to_string());
        let life = body.get("life").and_then(|v| v.as_i64()).unwrap_or(20);
        conn.execute(
            "INSERT INTO room_members(room_id, user, role, seat) VALUES (?1, ?2, 'player', ?3)",
            params![room_id, user, seat],
        )?;
        conn.execute(
            "INSERT INTO seats(room_id, seat, user, life, color) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![room_id, seat, user, life, color],
        )?;
        seat_out = Some(seat);
    }
    log_event(
        conn,
        room_id,
        "room_join",
        Some(&user),
        &json!({"role": role, "seat": seat_out}),
    )?;
    audit(conn, Some(&user), "room_join", room_id)?;
    Ok(json!({
        "room_id": room_id,
        "user": user,
        "role": role,
        "seat": seat_out,
        "joined": true,
        "already_member": false,
        "room": room_json(conn, &room)?
    }))
}

fn leave_room(conn: &Connection, room_id: &str, body: &Value) -> ApiResult<Value> {
    let user = require_str(body, "user")?;
    fetch_room(conn, room_id)?;
    let role = member_role(conn, room_id, &user);
    let removed = conn.execute(
        "DELETE FROM room_members WHERE room_id = ?1 AND user = ?2",
        params![room_id, user],
    )?;
    if removed == 0 {
        return Err(not_found(format!("{user} is not in room {room_id}")));
    }
    conn.execute(
        "DELETE FROM seats WHERE room_id = ?1 AND user = ?2",
        params![room_id, user],
    )?;
    log_event(conn, room_id, "room_leave", Some(&user), &json!({"role": role}))?;
    audit(conn, Some(&user), "room_leave", room_id)?;
    Ok(json!({"room_id": room_id, "user": user, "left": true}))
}

fn allow_spectator(conn: &Connection, room_id: &str, body: &Value) -> ApiResult<Value> {
    let actor = require_str(body, "actor")?;
    let user = require_str(body, "user")?;
    require_user_exists(conn, &user)?;
    let room = fetch_room(conn, room_id)?;
    if room.owner != actor && !is_admin(conn, &actor) {
        return Err(forbidden("room owner or admin required"));
    }
    conn.execute(
        "INSERT OR IGNORE INTO room_spectators_allow(room_id, user) VALUES (?1, ?2)",
        params![room_id, user],
    )?;
    audit(conn, Some(&actor), "spectator_allow", &format!("{room_id}:{user}"))?;
    Ok(json!({"room_id": room_id, "user": user, "allowed": true}))
}

// ---------------------------------------------------------------------------
// Seats, life, counters, colours
// ---------------------------------------------------------------------------

fn fetch_seat(conn: &Connection, room_id: &str, seat: i64) -> ApiResult<(String, i64, Option<String>, String)> {
    let row = conn
        .query_row(
            "SELECT user, life, color, counters FROM seats WHERE room_id = ?1 AND seat = ?2",
            params![room_id, seat],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, String>(3)?,
                ))
            },
        )
        .optional()?;
    row.ok_or_else(|| not_found(format!("seat {seat} not found in room {room_id}")))
}

fn seat_json(conn: &Connection, room_id: &str, seat: i64) -> ApiResult<Value> {
    let (user, life, color, counters) = fetch_seat(conn, room_id, seat)?;
    Ok(json!({
        "room_id": room_id,
        "seat": seat,
        "user": user,
        "life": life,
        "color": color,
        "counters": parse_counters(&counters)
    }))
}

fn assign_seat(conn: &Connection, room_id: &str, body: &Value) -> ApiResult<Value> {
    fetch_room(conn, room_id)?;
    let seat = body
        .get("seat")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| bad("seat is required"))? as i64;
    if !(1..=8).contains(&seat) {
        return Err(bad("seat must be 1..8"));
    }
    let user = require_str(body, "user")?;
    require_user_exists(conn, &user)?;
    let role = member_role(conn, room_id, &user)
        .ok_or_else(|| bad("user must join the room before taking a seat"))?;
    if role != "player" {
        return Err(bad("spectators cannot occupy a player seat"));
    }
    let occupied: Option<String> = conn
        .query_row(
            "SELECT user FROM seats WHERE room_id = ?1 AND seat = ?2",
            params![room_id, seat],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(other) = occupied {
        if other != user {
            return Err(conflict(format!("seat {seat} is occupied by {other}")));
        }
    }
    let color = body_str(body, "color")
        .or_else(|| fetch_seat(conn, room_id, seat).ok().and_then(|x| x.2))
        .unwrap_or_else(|| SEAT_COLORS[(seat as usize - 1) % SEAT_COLORS.len()].to_string());
    conn.execute(
        "INSERT INTO seats(room_id, seat, user, life, color) VALUES (?1, ?2, ?3, 20, ?4) ON CONFLICT(room_id, seat) DO UPDATE SET user = excluded.user, color = excluded.color",
        params![room_id, seat, user, color],
    )?;
    conn.execute(
        "UPDATE room_members SET seat = ?3 WHERE room_id = ?1 AND user = ?2",
        params![room_id, user, seat],
    )?;
    log_event(conn, room_id, "seat_assign", Some(&user), &json!({"seat": seat, "color": color}))?;
    audit(conn, Some(&user), "seat_assign", &format!("{room_id}:{seat}"))?;
    seat_json(conn, room_id, seat)
}

fn seat_life(conn: &Connection, room_id: &str, body: &Value) -> ApiResult<Value> {
    fetch_room(conn, room_id)?;
    let seat = body
        .get("seat")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| bad("seat is required"))? as i64;
    let (user, old_life, color, counters) = fetch_seat(conn, room_id, seat)?;
    let new_life = if let Some(value) = body.get("life").and_then(|v| v.as_i64()) {
        value
    } else {
        let delta = body.get("delta").and_then(|v| v.as_i64()).unwrap_or(0);
        old_life + delta
    };
    conn.execute(
        "UPDATE seats SET life = ?3 WHERE room_id = ?1 AND seat = ?2",
        params![room_id, seat, new_life],
    )?;
    push_undo(
        conn,
        room_id,
        &json!({"op": "set_life", "room_id": room_id, "seat": seat, "life": new_life}),
        &json!({"op": "set_life", "room_id": room_id, "seat": seat, "life": old_life}),
    )?;
    log_event(
        conn,
        room_id,
        "life",
        Some(&user),
        &json!({"seat": seat, "life": new_life, "delta": new_life - old_life}),
    )?;
    Ok(json!({
        "room_id": room_id,
        "seat": seat,
        "user": user,
        "life": new_life,
        "color": color,
        "counters": parse_counters(&counters)
    }))
}

fn seat_color(conn: &Connection, room_id: &str, body: &Value) -> ApiResult<Value> {
    fetch_room(conn, room_id)?;
    let seat = body
        .get("seat")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| bad("seat is required"))? as i64;
    let color = require_str(body, "color")?;
    let (user, _, _, _) = fetch_seat(conn, room_id, seat)?;
    conn.execute(
        "UPDATE seats SET color = ?3 WHERE room_id = ?1 AND seat = ?2",
        params![room_id, seat, color],
    )?;
    log_event(conn, room_id, "seat_color", Some(&user), &json!({"seat": seat, "color": color}))?;
    seat_json(conn, room_id, seat)
}

fn seat_counter(conn: &Connection, room_id: &str, body: &Value) -> ApiResult<Value> {
    fetch_room(conn, room_id)?;
    let seat = body
        .get("seat")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| bad("seat is required"))? as i64;
    let name = require_str(body, "name")?;
    let delta = body.get("delta").and_then(|v| v.as_i64()).unwrap_or(1);
    let (user, _, _, counters) = fetch_seat(conn, room_id, seat)?;
    let (new_counters, value) = counter_delta(&counters, &name, delta);
    conn.execute(
        "UPDATE seats SET counters = ?3 WHERE room_id = ?1 AND seat = ?2",
        params![room_id, seat, new_counters],
    )?;
    push_undo(
        conn,
        room_id,
        &json!({"op": "set_counters", "kind": "seat", "room_id": room_id, "seat": seat, "counters": new_counters}),
        &json!({"op": "set_counters", "kind": "seat", "room_id": room_id, "seat": seat, "counters": counters}),
    )?;
    log_event(
        conn,
        room_id,
        "seat_counter",
        Some(&user),
        &json!({"seat": seat, "name": name, "delta": delta, "value": value}),
    )?;
    seat_json(conn, room_id, seat)
}

fn parse_counters(raw: &str) -> Value {
    serde_json::from_str::<Value>(raw)
        .ok()
        .filter(|v| v.is_object())
        .unwrap_or_else(|| json!({}))
}

fn counter_delta(raw: &str, name: &str, delta: i64) -> (String, i64) {
    let mut map: Map<String, Value> =
        serde_json::from_str(raw).unwrap_or_default();
    let old = map.get(name).and_then(|v| v.as_i64()).unwrap_or(0);
    let new = old + delta;
    if new == 0 {
        map.remove(name);
    } else {
        map.insert(name.to_string(), json!(new));
    }
    (Value::Object(map).to_string(), new)
}

// ---------------------------------------------------------------------------
// Permanents, tokens, overrides, attach/detach
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct PermRow {
    id: String,
    room_id: String,
    controller: String,
    name: String,
    is_token: bool,
    tapped: bool,
    power: Option<String>,
    toughness: Option<String>,
    annotation: Option<String>,
    counters: String,
    card_id: Option<String>,
    attached_to: Option<String>,
    created_at: String,
}

fn perm_json(perm: &PermRow) -> Value {
    let pt = match (&perm.power, &perm.toughness) {
        (Some(p), Some(t)) => Some(format!("{p}/{t}")),
        _ => None,
    };
    json!({
        "id": perm.id,
        "room_id": perm.room_id,
        "controller": perm.controller,
        "name": perm.name,
        "is_token": perm.is_token,
        "tapped": perm.tapped,
        "power": perm.power,
        "toughness": perm.toughness,
        "pt": pt,
        "annotation": perm.annotation,
        "counters": parse_counters(&perm.counters),
        "card_id": perm.card_id,
        "attached_to": perm.attached_to,
        "created_at": perm.created_at
    })
}

fn fetch_permanent(conn: &Connection, id: &str) -> ApiResult<PermRow> {
    let perm = conn
        .query_row(
            "SELECT id, room_id, controller, name, is_token, tapped, power, toughness, annotation, counters, card_id, attached_to, created_at FROM permanents WHERE id = ?1",
            [id],
            |r| {
                Ok(PermRow {
                    id: r.get(0)?,
                    room_id: r.get(1)?,
                    controller: r.get(2)?,
                    name: r.get(3)?,
                    is_token: r.get::<_, i64>(4)? != 0,
                    tapped: r.get::<_, i64>(5)? != 0,
                    power: r.get(6)?,
                    toughness: r.get(7)?,
                    annotation: r.get(8)?,
                    counters: r.get(9)?,
                    card_id: r.get(10)?,
                    attached_to: r.get(11)?,
                    created_at: r.get(12)?,
                })
            },
        )
        .optional()?;
    perm.ok_or_else(|| not_found(format!("permanent {id} not found")))
}

fn permanent_rows(conn: &Connection, room_id: &str) -> ApiResult<Vec<Value>> {
    let mut stmt = conn.prepare(
        "SELECT id, room_id, controller, name, is_token, tapped, power, toughness, annotation, counters, card_id, attached_to, created_at FROM permanents WHERE room_id = ?1 ORDER BY created_at, id",
    )?;
    let rows = stmt.query_map([room_id], |r| {
        Ok(PermRow {
            id: r.get(0)?,
            room_id: r.get(1)?,
            controller: r.get(2)?,
            name: r.get(3)?,
            is_token: r.get::<_, i64>(4)? != 0,
            tapped: r.get::<_, i64>(5)? != 0,
            power: r.get(6)?,
            toughness: r.get(7)?,
            annotation: r.get(8)?,
            counters: r.get(9)?,
            card_id: r.get(10)?,
            attached_to: r.get(11)?,
            created_at: r.get(12)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(perm_json(&row?));
    }
    Ok(out)
}

fn store_permanent(conn: &Connection, perm: &PermRow) -> ApiResult<()> {
    conn.execute(
        "INSERT OR REPLACE INTO permanents(id, room_id, controller, name, is_token, tapped, power, toughness, annotation, counters, card_id, attached_to, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            perm.id,
            perm.room_id,
            perm.controller,
            perm.name,
            perm.is_token as i64,
            perm.tapped as i64,
            perm.power,
            perm.toughness,
            perm.annotation,
            perm.counters,
            perm.card_id,
            perm.attached_to,
            perm.created_at
        ],
    )?;
    Ok(())
}

fn perm_from_json(value: &Value) -> PermRow {
    let counters = match value.get("counters") {
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
        None => "{}".into(),
    };
    PermRow {
        id: value.get("id").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
        room_id: value.get("room_id").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
        controller: value.get("controller").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
        name: value.get("name").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
        is_token: value.get("is_token").and_then(|v| v.as_bool()).unwrap_or(false),
        tapped: value.get("tapped").and_then(|v| v.as_bool()).unwrap_or(false),
        power: value.get("power").and_then(|v| v.as_str()).map(|s| s.to_string()),
        toughness: value.get("toughness").and_then(|v| v.as_str()).map(|s| s.to_string()),
        annotation: value.get("annotation").and_then(|v| v.as_str()).map(|s| s.to_string()),
        counters,
        card_id: value.get("card_id").and_then(|v| v.as_str()).map(|s| s.to_string()),
        attached_to: value.get("attached_to").and_then(|v| v.as_str()).map(|s| s.to_string()),
        created_at: value
            .get("created_at")
            .and_then(|v| v.as_str())
            .unwrap_or("1970-01-01 00:00:00")
            .to_string(),
    }
}

fn parse_pt(pt: &str) -> ApiResult<(String, String)> {
    let (power, toughness) = pt
        .split_once('/')
        .ok_or_else(|| bad("pt must look like POWER/TOUGHNESS"))?;
    let power = power.trim();
    let toughness = toughness.trim();
    if power.is_empty() || toughness.is_empty() {
        return Err(bad("pt must look like POWER/TOUGHNESS"));
    }
    Ok((power.to_string(), toughness.to_string()))
}

fn create_permanent(conn: &Connection, room_id: &str, body: &Value) -> ApiResult<Value> {
    fetch_room(conn, room_id)?;
    let actor = body_str(body, "user").unwrap_or_default();
    let controller = body_str(body, "controller").unwrap_or_else(|| actor.clone());
    if controller.is_empty() {
        return Err(bad("user or controller is required"));
    }
    require_user_exists(conn, &controller)?;
    let card_id = body_str(body, "card_id");
    let mut card_name: Option<String> = None;
    if let Some(card_id) = &card_id {
        if let Some(card) = lookup_card_value(conn, card_id)? {
            card_name = card.get("name").and_then(|v| v.as_str()).map(|s| s.to_string());
        }
    }
    let name = body_str(body, "name")
        .or(card_name)
        .ok_or_else(|| bad("name or valid card_id is required"))?;
    let mut power = body_str(body, "power");
    let mut toughness = body_str(body, "toughness");
    if let Some(pt) = body_str(body, "pt") {
        let (p, t) = parse_pt(&pt)?;
        power = Some(p);
        toughness = Some(t);
    }
    let is_token = body.get("token").and_then(|v| v.as_bool())
        .or_else(|| body.get("is_token").and_then(|v| v.as_bool()))
        .unwrap_or(false);
    let annotation = body_str(body, "annotation");
    let id = next_id(conn, "perm")?;
    let perm = PermRow {
        id: id.clone(),
        room_id: room_id.to_string(),
        controller: controller.clone(),
        name,
        is_token,
        tapped: false,
        power,
        toughness,
        annotation,
        counters: "{}".into(),
        card_id,
        attached_to: None,
        created_at: String::new(),
    };
    store_permanent(conn, &perm)?;
    let stored = fetch_permanent(conn, &id)?;
    let value = perm_json(&stored);
    push_undo(
        conn,
        room_id,
        &json!({"op": "permanent_create", "permanent": value}),
        &json!({"op": "permanent_delete", "id": id, "room_id": room_id}),
    )?;
    log_event(
        conn,
        room_id,
        "permanent_create",
        Some(&controller),
        &json!({"id": id, "name": stored.name, "is_token": stored.is_token}),
    )?;
    audit(conn, Some(&controller), "permanent_create", &format!("{room_id}:{id}"))?;
    Ok(value)
}

fn update_permanent(conn: &Connection, perm_id: &str, body: &Value) -> ApiResult<Value> {
    let before = fetch_permanent(conn, perm_id)?;
    let mut after = before.clone();
    if let Some(pt) = body_str(body, "pt") {
        let (p, t) = parse_pt(&pt)?;
        after.power = Some(p);
        after.toughness = Some(t);
    }
    if let Some(value) = body.get("power") {
        after.power = value.as_str().map(|s| s.to_string());
    }
    if let Some(value) = body.get("toughness") {
        after.toughness = value.as_str().map(|s| s.to_string());
    }
    if let Some(value) = body.get("tapped").and_then(|v| v.as_bool()) {
        after.tapped = value;
    }
    if let Some(value) = body.get("annotation") {
        after.annotation = value.as_str().map(|s| s.to_string());
    }
    if let Some(value) = body_str(body, "name") {
        after.name = value;
    }
    store_permanent(conn, &after)?;
    let stored = fetch_permanent(conn, perm_id)?;
    let value = perm_json(&stored);
    push_undo(
        conn,
        &before.room_id,
        &json!({"op": "permanent_restore", "permanent": value}),
        &json!({"op": "permanent_restore", "permanent": perm_json(&before)}),
    )?;
    let actor = body_str(body, "actor").unwrap_or_else(|| before.controller.clone());
    log_event(
        conn,
        &before.room_id,
        "permanent_update",
        Some(&actor),
        &json!({"id": perm_id, "power": stored.power, "toughness": stored.toughness, "annotation": stored.annotation}),
    )?;
    Ok(value)
}

fn permanent_counter(conn: &Connection, perm_id: &str, body: &Value) -> ApiResult<Value> {
    let before = fetch_permanent(conn, perm_id)?;
    let name = require_str(body, "name")?;
    let delta = body.get("delta").and_then(|v| v.as_i64()).unwrap_or(1);
    let (new_counters, value) = counter_delta(&before.counters, &name, delta);
    let mut after = before.clone();
    after.counters = new_counters.clone();
    store_permanent(conn, &after)?;
    push_undo(
        conn,
        &before.room_id,
        &json!({"op": "set_counters", "kind": "permanent", "room_id": before.room_id, "id": perm_id, "counters": new_counters}),
        &json!({"op": "set_counters", "kind": "permanent", "room_id": before.room_id, "id": perm_id, "counters": before.counters}),
    )?;
    let actor = body_str(body, "actor").unwrap_or_else(|| before.controller.clone());
    log_event(
        conn,
        &before.room_id,
        "permanent_counter",
        Some(&actor),
        &json!({"id": perm_id, "name": name, "delta": delta, "value": value}),
    )?;
    Ok(perm_json(&fetch_permanent(conn, perm_id)?))
}

fn delete_permanent(conn: &Connection, perm_id: &str, body: &Value) -> ApiResult<Value> {
    let before = fetch_permanent(conn, perm_id)?;
    conn.execute("DELETE FROM permanents WHERE id = ?1", [perm_id])?;
    conn.execute(
        "UPDATE permanents SET attached_to = NULL WHERE room_id = ?1 AND attached_to = ?2",
        params![before.room_id, perm_id],
    )?;
    push_undo(
        conn,
        &before.room_id,
        &json!({"op": "permanent_delete", "id": perm_id, "room_id": before.room_id}),
        &json!({"op": "permanent_create", "permanent": perm_json(&before)}),
    )?;
    let actor = body_str(body, "actor").unwrap_or_else(|| before.controller.clone());
    log_event(conn, &before.room_id, "permanent_delete", Some(&actor), &json!({"id": perm_id}))?;
    Ok(json!({"deleted": perm_id, "room_id": before.room_id}))
}

fn attach_card(conn: &Connection, card_id: &str, body: &Value) -> ApiResult<Value> {
    let card = fetch_permanent(conn, card_id)?;
    let target = require_str(body, "target")?;
    if card_id == target {
        return Err(bad("cannot attach a card to itself"));
    }
    if let Some(seat_str) = target.strip_prefix("seat:") {
        let seat: i64 = seat_str
            .parse()
            .map_err(|_| bad("seat target must be seat:N"))?;
        fetch_seat(conn, &card.room_id, seat)?;
    } else {
        let target_perm = fetch_permanent(conn, &target)?;
        if target_perm.room_id != card.room_id {
            return Err(bad("target is in another room"));
        }
    }
    let mut after = card.clone();
    after.attached_to = Some(target.clone());
    store_permanent(conn, &after)?;
    push_undo(
        conn,
        &card.room_id,
        &json!({"op": "permanent_restore", "permanent": perm_json(&after)}),
        &json!({"op": "permanent_restore", "permanent": perm_json(&card)}),
    )?;
    let actor = body_str(body, "actor").unwrap_or_else(|| card.controller.clone());
    log_event(
        conn,
        &card.room_id,
        "attach",
        Some(&actor),
        &json!({"card": card_id, "target": target}),
    )?;
    Ok(perm_json(&fetch_permanent(conn, card_id)?))
}

fn detach_card(conn: &Connection, card_id: &str, body: &Value) -> ApiResult<Value> {
    let card = fetch_permanent(conn, card_id)?;
    let mut after = card.clone();
    after.attached_to = None;
    store_permanent(conn, &after)?;
    push_undo(
        conn,
        &card.room_id,
        &json!({"op": "permanent_restore", "permanent": perm_json(&after)}),
        &json!({"op": "permanent_restore", "permanent": perm_json(&card)}),
    )?;
    let actor = body_str(body, "actor").unwrap_or_else(|| card.controller.clone());
    log_event(conn, &card.room_id, "detach", Some(&actor), &json!({"card": card_id}))?;
    Ok(perm_json(&fetch_permanent(conn, card_id)?))
}

// ---------------------------------------------------------------------------
// Dice / coin
// ---------------------------------------------------------------------------

static RNG_COUNTER: AtomicU64 = AtomicU64::new(0x9e3779b97f4a7c15);

fn xorshift64(mut x: u64) -> u64 {
    if x == 0 {
        x = 0x9e3779b97f4a7c15;
    }
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    x
}

fn next_seed() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let counter = RNG_COUNTER.fetch_add(0x9e3779b97f4a7c15, Ordering::Relaxed);
    nanos ^ counter
}

fn roll_values(seed: u64, sides: u32, count: u32) -> Vec<u32> {
    let mut state = seed.max(1);
    let mut values = Vec::with_capacity(count as usize);
    for _ in 0..count {
        state = xorshift64(state);
        values.push((state % sides as u64) as u32 + 1);
    }
    values
}

fn validate_dice(sides: u32, count: u32) -> ApiResult<()> {
    if !(2..=1000).contains(&sides) {
        return Err(bad("sides must be 2..1000"));
    }
    if !(1..=100).contains(&count) {
        return Err(bad("count must be 1..100"));
    }
    Ok(())
}

fn roll_dice(conn: &Connection, room_id: &str, body: &Value) -> ApiResult<Value> {
    fetch_room(conn, room_id)?;
    let user = require_str(body, "user")?;
    require_user_exists(conn, &user)?;
    ensure_not_banned(conn, Some(&user), None)?;
    let sides = body.get("sides").and_then(|v| v.as_u64()).unwrap_or(6) as u32;
    let count = body.get("count").and_then(|v| v.as_u64()).unwrap_or(1) as u32;
    validate_dice(sides, count)?;
    let values = roll_values(next_seed(), sides, count);
    let total: u32 = values.iter().sum();
    log_event(
        conn,
        room_id,
        "dice",
        Some(&user),
        &json!({"sides": sides, "count": count, "values": values, "total": total}),
    )?;
    Ok(json!({
        "kind": "dice",
        "user": user,
        "room_id": room_id,
        "sides": sides,
        "count": count,
        "values": values,
        "total": total
    }))
}

fn flip_coin(conn: &Connection, room_id: &str, body: &Value) -> ApiResult<Value> {
    fetch_room(conn, room_id)?;
    let user = require_str(body, "user")?;
    require_user_exists(conn, &user)?;
    let count = body.get("count").and_then(|v| v.as_u64()).unwrap_or(1) as u32;
    validate_dice(2, count)?;
    let results: Vec<String> = roll_values(next_seed(), 2, count)
        .into_iter()
        .map(|v| if v == 1 { "heads".to_string() } else { "tails".to_string() })
        .collect();
    log_event(
        conn,
        room_id,
        "coin",
        Some(&user),
        &json!({"count": count, "results": results}),
    )?;
    Ok(json!({
        "kind": "coin",
        "user": user,
        "room_id": room_id,
        "count": count,
        "results": results
    }))
}

// ---------------------------------------------------------------------------
// Sideboard
// ---------------------------------------------------------------------------

fn sideboard_change(conn: &Connection, room_id: &str, body: &Value) -> ApiResult<Value> {
    fetch_room(conn, room_id)?;
    let user = require_str(body, "user")?;
    require_user_exists(conn, &user)?;
    let card = require_str(body, "card")?;
    let qty = body.get("qty").and_then(|v| v.as_i64()).unwrap_or(1);
    if qty == 0 {
        return Err(bad("qty must be non-zero"));
    }
    let current: i64 = conn
        .query_row(
            "SELECT qty FROM sideboard WHERE room_id = ?1 AND user = ?2 AND card = ?3",
            params![room_id, user, card],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(0);
    let next = current + qty;
    if next < 0 {
        return Err(bad("sideboard quantity cannot be negative"));
    }
    if next == 0 {
        conn.execute(
            "DELETE FROM sideboard WHERE room_id = ?1 AND user = ?2 AND card = ?3",
            params![room_id, user, card],
        )?;
    } else {
        conn.execute(
            "INSERT INTO sideboard(room_id, user, card, qty) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(room_id, user, card) DO UPDATE SET qty = excluded.qty",
            params![room_id, user, card, next],
        )?;
    }
    log_event(
        conn,
        room_id,
        "sideboard",
        Some(&user),
        &json!({"card": card, "qty": next}),
    )?;
    Ok(json!({"room_id": room_id, "user": user, "card": card, "qty": next}))
}

fn sideboard_remove(conn: &Connection, room_id: &str, body: &Value) -> ApiResult<Value> {
    fetch_room(conn, room_id)?;
    let user = require_str(body, "user")?;
    let card = require_str(body, "card")?;
    let current: i64 = conn
        .query_row(
            "SELECT qty FROM sideboard WHERE room_id = ?1 AND user = ?2 AND card = ?3",
            params![room_id, user, card],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(0);
    if current == 0 {
        return Err(not_found(format!("{card} is not in the sideboard")));
    }
    let next = match body.get("qty").and_then(|v| v.as_i64()) {
        Some(subtract) if subtract > 0 && subtract < current => current - subtract,
        _ => 0,
    };
    if next == 0 {
        conn.execute(
            "DELETE FROM sideboard WHERE room_id = ?1 AND user = ?2 AND card = ?3",
            params![room_id, user, card],
        )?;
    } else {
        conn.execute(
            "UPDATE sideboard SET qty = ?4 WHERE room_id = ?1 AND user = ?2 AND card = ?3",
            params![room_id, user, card, next],
        )?;
    }
    log_event(
        conn,
        room_id,
        "sideboard_remove",
        Some(&user),
        &json!({"card": card, "qty": next}),
    )?;
    Ok(json!({"room_id": room_id, "user": user, "card": card, "qty": next}))
}

fn sideboard_list(conn: &Connection, room_id: &str, user: &str) -> ApiResult<Value> {
    fetch_room(conn, room_id)?;
    require_user_exists(conn, user)?;
    let mut stmt = conn.prepare(
        "SELECT card, qty FROM sideboard WHERE room_id = ?1 AND user = ?2 ORDER BY card",
    )?;
    let rows = stmt.query_map(params![room_id, user], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
    })?;
    let mut cards = Vec::new();
    let mut total = 0;
    for row in rows {
        let (card, qty) = row?;
        total += qty;
        cards.push(json!({"card": card, "qty": qty}));
    }
    Ok(json!({"room_id": room_id, "user": user, "cards": cards, "total": total}))
}

// ---------------------------------------------------------------------------
// Game lifecycle and undo/redo
// ---------------------------------------------------------------------------

fn start_game(conn: &Connection, room_id: &str, body: &Value) -> ApiResult<Value> {
    fetch_room(conn, room_id)?;
    let actor = body_str(body, "actor").unwrap_or_default();
    conn.execute("UPDATE rooms SET started = 1 WHERE id = ?1", [room_id])?;
    log_event(conn, room_id, "game_start", Some(&actor), &json!({}))?;
    audit(conn, Some(&actor), "game_start", room_id)?;
    Ok(json!({"room_id": room_id, "started": true}))
}

fn concede_game(conn: &Connection, room_id: &str, body: &Value) -> ApiResult<Value> {
    fetch_room(conn, room_id)?;
    let user = require_str(body, "user")?;
    let updated = conn.execute(
        "UPDATE room_members SET conceded = 1 WHERE room_id = ?1 AND user = ?2",
        params![room_id, user],
    )?;
    if updated == 0 {
        return Err(not_found(format!("{user} is not in room {room_id}")));
    }
    log_event(conn, room_id, "concede", Some(&user), &json!({}))?;
    audit(conn, Some(&user), "concede", room_id)?;
    Ok(json!({"room_id": room_id, "user": user, "conceded": true}))
}

fn restart_game(conn: &Connection, room_id: &str, body: &Value) -> ApiResult<Value> {
    fetch_room(conn, room_id)?;
    let actor = body_str(body, "actor").unwrap_or_default();
    conn.execute("DELETE FROM permanents WHERE room_id = ?1", [room_id])?;
    conn.execute("DELETE FROM undo_stack WHERE room_id = ?1", [room_id])?;
    conn.execute("UPDATE seats SET life = 20, counters = '{}' WHERE room_id = ?1", [room_id])?;
    conn.execute("UPDATE room_members SET conceded = 0 WHERE room_id = ?1", [room_id])?;
    conn.execute("UPDATE rooms SET started = 0 WHERE id = ?1", [room_id])?;
    log_event(conn, room_id, "restart", Some(&actor), &json!({}))?;
    audit(conn, Some(&actor), "restart", room_id)?;
    Ok(json!({
        "room_id": room_id,
        "restarted": true,
        "seats": seat_rows(conn, room_id)?,
        "permanents": permanent_rows(conn, room_id)?
    }))
}

fn push_undo(conn: &Connection, room_id: &str, action: &Value, inverse: &Value) -> ApiResult<()> {
    conn.execute(
        "DELETE FROM undo_stack WHERE room_id = ?1 AND undone = 1",
        [room_id],
    )?;
    conn.execute(
        "INSERT INTO undo_stack(room_id, action, inverse) VALUES (?1, ?2, ?3)",
        params![room_id, action.to_string(), inverse.to_string()],
    )?;
    Ok(())
}

fn apply_state_action(conn: &Connection, action: &Value) -> ApiResult<()> {
    let op = action.get("op").and_then(|v| v.as_str()).unwrap_or("");
    match op {
        "set_life" => {
            let room = action.get("room_id").and_then(|v| v.as_str()).unwrap_or("");
            let seat = action.get("seat").and_then(|v| v.as_i64()).unwrap_or(0);
            let life = action.get("life").and_then(|v| v.as_i64()).unwrap_or(0);
            conn.execute(
                "UPDATE seats SET life = ?3 WHERE room_id = ?1 AND seat = ?2",
                params![room, seat, life],
            )?;
        }
        "set_counters" => {
            let kind = action.get("kind").and_then(|v| v.as_str()).unwrap_or("");
            let room = action.get("room_id").and_then(|v| v.as_str()).unwrap_or("");
            let counters = action.get("counters").and_then(|v| v.as_str()).unwrap_or("{}");
            if kind == "seat" {
                let seat = action.get("seat").and_then(|v| v.as_i64()).unwrap_or(0);
                conn.execute(
                    "UPDATE seats SET counters = ?3 WHERE room_id = ?1 AND seat = ?2",
                    params![room, seat, counters],
                )?;
            } else {
                let id = action.get("id").and_then(|v| v.as_str()).unwrap_or("");
                conn.execute(
                    "UPDATE permanents SET counters = ?2 WHERE id = ?1 AND room_id = ?3",
                    params![id, counters, room],
                )?;
            }
        }
        "permanent_create" | "permanent_restore" => {
            let perm_value = action.get("permanent").cloned().unwrap_or(Value::Null);
            let perm = perm_from_json(&perm_value);
            store_permanent(conn, &perm)?;
        }
        "permanent_delete" => {
            let id = action.get("id").and_then(|v| v.as_str()).unwrap_or("");
            conn.execute("DELETE FROM permanents WHERE id = ?1", [id])?;
        }
        other => return Err(bad(format!("unknown undo op {other}"))),
    }
    Ok(())
}

fn undo_action(conn: &Connection, room_id: &str, body: &Value) -> ApiResult<Value> {
    fetch_room(conn, room_id)?;
    let actor = body_str(body, "actor").unwrap_or_else(|| "system".into());
    let row: Option<(i64, String, String)> = conn
        .query_row(
            "SELECT id, action, inverse FROM undo_stack WHERE room_id = ?1 AND undone = 0 ORDER BY id DESC LIMIT 1",
            [room_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((id, action_raw, inverse_raw)) = row else {
        return Ok(json!({"room_id": room_id, "undone": false}));
    };
    let action: Value = serde_json::from_str(&action_raw)?;
    let inverse: Value = serde_json::from_str(&inverse_raw)?;
    apply_state_action(conn, &inverse)?;
    conn.execute("UPDATE undo_stack SET undone = 1 WHERE id = ?1", [id])?;
    log_event(conn, room_id, "undo", Some(&actor), &json!({"action": action}))?;
    audit(conn, Some(&actor), "undo", room_id)?;
    Ok(json!({
        "room_id": room_id,
        "undone": true,
        "action": action,
        "seats": seat_rows(conn, room_id)?,
        "permanents": permanent_rows(conn, room_id)?
    }))
}

fn redo_action(conn: &Connection, room_id: &str, body: &Value) -> ApiResult<Value> {
    fetch_room(conn, room_id)?;
    let actor = body_str(body, "actor").unwrap_or_else(|| "system".into());
    let row: Option<(i64, String, String)> = conn
        .query_row(
            "SELECT id, action, inverse FROM undo_stack WHERE room_id = ?1 AND undone = 1 ORDER BY id ASC LIMIT 1",
            [room_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((id, action_raw, _inverse_raw)) = row else {
        return Ok(json!({"room_id": room_id, "redone": false}));
    };
    let action: Value = serde_json::from_str(&action_raw)?;
    apply_state_action(conn, &action)?;
    conn.execute("UPDATE undo_stack SET undone = 0 WHERE id = ?1", [id])?;
    log_event(conn, room_id, "redo", Some(&actor), &json!({"action": action}))?;
    audit(conn, Some(&actor), "redo", room_id)?;
    Ok(json!({
        "room_id": room_id,
        "redone": true,
        "action": action,
        "seats": seat_rows(conn, room_id)?,
        "permanents": permanent_rows(conn, room_id)?
    }))
}

// ---------------------------------------------------------------------------
// Event log, replay share
// ---------------------------------------------------------------------------

fn log_event(
    conn: &Connection,
    room_id: &str,
    kind: &str,
    actor: Option<&str>,
    payload: &Value,
) -> ApiResult<()> {
    conn.execute(
        "INSERT INTO game_events(room_id, kind, actor, payload) VALUES (?1, ?2, ?3, ?4)",
        params![room_id, kind, actor, payload.to_string()],
    )?;
    Ok(())
}

fn room_events(conn: &Connection, room_id: &str) -> ApiResult<Vec<Value>> {
    fetch_room(conn, room_id)?;
    let mut stmt = conn.prepare(
        "SELECT id, kind, actor, payload, created_at FROM game_events WHERE room_id = ?1 ORDER BY id",
    )?;
    let rows = stmt.query_map([room_id], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
        ))
    })?;
    let mut events = Vec::new();
    for row in rows {
        let (id, kind, actor, payload, created_at) = row?;
        let payload_value: Value = serde_json::from_str(&payload).unwrap_or(Value::Null);
        events.push(json!({
            "id": id,
            "room_id": room_id,
            "kind": kind,
            "actor": actor,
            "payload": payload_value,
            "created_at": created_at
        }));
    }
    Ok(events)
}

fn replay_share(conn: &Connection, room_id: &str, body: &Value) -> ApiResult<Value> {
    fetch_room(conn, room_id)?;
    let actor = body_str(body, "actor").unwrap_or_else(|| "system".into());
    let events = room_events(conn, room_id)?;
    let token = new_token("replay");
    conn.execute(
        "INSERT INTO replays(share_token, room_id, event_count, created_by) VALUES (?1, ?2, ?3, ?4)",
        params![token, room_id, events.len() as i64, actor],
    )?;
    log_event(
        conn,
        room_id,
        "replay_share",
        Some(&actor),
        &json!({"share_token": token, "event_count": events.len()}),
    )?;
    audit(conn, Some(&actor), "replay_share", room_id)?;
    Ok(json!({
        "share_token": token,
        "url": format!("/api/replays/{token}"),
        "room_id": room_id,
        "event_count": events.len()
    }))
}

fn replay_get(conn: &Connection, token: &str) -> ApiResult<Value> {
    let row: Option<(String, i64, Option<String>, String)> = conn
        .query_row(
            "SELECT room_id, event_count, created_by, created_at FROM replays WHERE share_token = ?1",
            [token],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((room_id, event_count, created_by, created_at)) = row else {
        return Err(not_found(format!("replay share {token} not found")));
    };
    let mut stmt = conn.prepare(
        "SELECT id, kind, actor, payload, created_at FROM game_events WHERE room_id = ?1 ORDER BY id LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![room_id, event_count], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
        ))
    })?;
    let mut events = Vec::new();
    for row in rows {
        let (id, kind, actor, payload, created_at) = row?;
        let payload_value: Value = serde_json::from_str(&payload).unwrap_or(Value::Null);
        events.push(json!({
            "id": id,
            "room_id": room_id,
            "kind": kind,
            "actor": actor,
            "payload": payload_value,
            "created_at": created_at
        }));
    }
    Ok(json!({
        "share_token": token,
        "room_id": room_id,
        "event_count": event_count,
        "created_by": created_by,
        "created_at": created_at,
        "events": events
    }))
}

// ---------------------------------------------------------------------------
// Chat, buddies, ignores, notifications
// ---------------------------------------------------------------------------

fn chat_visible(viewer: Option<&str>, author: &str, viewer_ignored: &HashSet<String>) -> bool {
    if viewer.is_none() {
        return true;
    }
    !viewer_ignored.contains(author)
}

fn send_chat(conn: &Connection, room_id: &str, body: &Value) -> ApiResult<Value> {
    fetch_room(conn, room_id)?;
    let user = require_str(body, "user")?;
    require_user_exists(conn, &user)?;
    ensure_not_banned(conn, Some(&user), body_str(body, "ip").as_deref())?;
    let message = require_str(body, "message")?;
    conn.execute(
        "INSERT INTO chats(room_id, user, message) VALUES (?1, ?2, ?3)",
        params![room_id, user, message],
    )?;
    let id = conn.last_insert_rowid();
    let created_at: String = conn.query_row(
        "SELECT created_at FROM chats WHERE id = ?1",
        [id],
        |r| r.get(0),
    )?;
    log_event(
        conn,
        room_id,
        "chat",
        Some(&user),
        &json!({"message": message}),
    )?;
    Ok(json!({
        "id": id,
        "room_id": room_id,
        "user": user,
        "message": message,
        "created_at": created_at
    }))
}

fn chat_history(conn: &Connection, room_id: &str, viewer: Option<&str>) -> ApiResult<Value> {
    fetch_room(conn, room_id)?;
    let viewer_ignored: HashSet<String> = match viewer {
        Some(viewer) => {
            let mut stmt = conn.prepare("SELECT ignored FROM ignores WHERE user = ?1")?;
            let rows = stmt.query_map([viewer], |r| r.get::<_, String>(0))?;
            rows.collect::<Result<HashSet<_>, _>>()?
        }
        None => HashSet::new(),
    };
    let mut stmt = conn.prepare(
        "SELECT id, user, message, created_at FROM chats WHERE room_id = ?1 ORDER BY id",
    )?;
    let rows = stmt.query_map([room_id], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
        ))
    })?;
    let mut messages = Vec::new();
    for row in rows {
        let (id, user, message, created_at) = row?;
        if !chat_visible(viewer, &user, &viewer_ignored) {
            continue;
        }
        messages.push(json!({
            "id": id,
            "room_id": room_id,
            "user": user,
            "message": message,
            "created_at": created_at
        }));
    }
    Ok(json!({
        "room_id": room_id,
        "viewer": viewer,
        "ignored": viewer_ignored,
        "messages": messages
    }))
}

fn relation_list(conn: &Connection, table: &str, user: &str) -> ApiResult<Vec<String>> {
    require_user_exists(conn, user)?;
    let sql = format!("SELECT {} FROM {} WHERE user = ?1 ORDER BY 1", if table == "buddies" { "buddy" } else { "ignored" }, table);
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([user], |r| r.get::<_, String>(0))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn relation_add(conn: &Connection, table: &str, user_key: &str, target_key: &str, body: &Value) -> ApiResult<Value> {
    let user = require_str(body, user_key)?;
    let target = require_str(body, target_key)?;
    require_user_exists(conn, &user)?;
    require_user_exists(conn, &target)?;
    if user == target {
        return Err(bad("cannot add yourself"));
    }
    let target_col = if table == "buddies" { "buddy" } else { "ignored" };
    let sql = format!("INSERT OR IGNORE INTO {table}(user, {target_col}) VALUES (?1, ?2)");
    conn.execute(&sql, params![user, target])?;
    audit(conn, Some(&user), table, &format!("add {target}"))?;
    let list = relation_list(conn, table, &user)?;
    Ok(json!({table: list, "user": user, "target": target, "added": true}))
}

fn relation_remove(conn: &Connection, table: &str, user_key: &str, target_key: &str, body: &Value) -> ApiResult<Value> {
    let user = require_str(body, user_key)?;
    let target = require_str(body, target_key)?;
    let target_col = if table == "buddies" { "buddy" } else { "ignored" };
    let sql = format!("DELETE FROM {table} WHERE user = ?1 AND {target_col} = ?2");
    let removed = conn.execute(&sql, params![user, target])?;
    let list = relation_list(conn, table, &user)?;
    Ok(json!({table: list, "user": user, "target": target, "removed": removed > 0}))
}

fn buddy_add(conn: &Connection, body: &Value) -> ApiResult<Value> {
    relation_add(conn, "buddies", "user", "buddy", body)
}
fn buddy_remove(conn: &Connection, body: &Value) -> ApiResult<Value> {
    relation_remove(conn, "buddies", "user", "buddy", body)
}
fn buddy_list(conn: &Connection, user: &str) -> ApiResult<Value> {
    let buddies = relation_list(conn, "buddies", user)?;
    let online: Vec<String> = {
        let mut out = Vec::new();
        for buddy in &buddies {
            let count: i64 = conn.query_row(
                "SELECT COUNT(*) FROM sessions WHERE user = ?1",
                [buddy],
                |r| r.get(0),
            )?;
            if count > 0 {
                out.push(buddy.clone());
            }
        }
        out
    };
    Ok(json!({"user": user, "buddies": buddies, "online": online}))
}
fn ignore_add(conn: &Connection, body: &Value) -> ApiResult<Value> {
    relation_add(conn, "ignores", "user", "ignored", body)
}
fn ignore_remove(conn: &Connection, body: &Value) -> ApiResult<Value> {
    relation_remove(conn, "ignores", "user", "ignored", body)
}
fn ignore_list(conn: &Connection, user: &str) -> ApiResult<Value> {
    let ignored = relation_list(conn, "ignores", user)?;
    Ok(json!({"user": user, "ignored": ignored}))
}

fn notifications_list(conn: &Connection, user: &str) -> ApiResult<Value> {
    require_user_exists(conn, user)?;
    let mut stmt = conn.prepare(
        "SELECT id, kind, payload, created_at FROM notifications WHERE user = ?1 ORDER BY id DESC",
    )?;
    let rows = stmt.query_map([user], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
        ))
    })?;
    let mut items = Vec::new();
    for row in rows {
        let (id, kind, payload, created_at) = row?;
        let payload_value: Value = serde_json::from_str(&payload).unwrap_or(Value::Null);
        items.push(json!({"id": id, "kind": kind, "payload": payload_value, "created_at": created_at}));
    }
    Ok(json!({"user": user, "notifications": items}))
}

// ---------------------------------------------------------------------------
// MOTD, admin roles, bans, audit
// ---------------------------------------------------------------------------

fn motd_get(conn: &Connection, room_id: Option<&str>) -> ApiResult<Value> {
    let global = meta_get(conn, "motd").unwrap_or_default();
    let room_motd = match room_id {
        Some(room_id) => fetch_room(conn, room_id)?.motd,
        None => None,
    };
    Ok(json!({"motd": global, "room_id": room_id, "room_motd": room_motd}))
}

fn motd_set(conn: &Connection, body: &Value) -> ApiResult<Value> {
    let actor = require_str(body, "actor")?;
    require_admin(conn, &actor)?;
    let text = body_str(body, "text").unwrap_or_default();
    meta_set(conn, "motd", &text)?;
    audit(conn, Some(&actor), "motd_set", &text)?;
    Ok(json!({"motd": text, "actor": actor}))
}

fn set_user_role(conn: &Connection, body: &Value) -> ApiResult<Value> {
    let actor = require_str(body, "actor")?;
    require_admin(conn, &actor)?;
    let user = require_str(body, "user")?;
    let role = require_str(body, "role")?;
    if role != "user" && role != "admin" {
        return Err(bad("only user and admin roles are supported; moderator tier does not exist"));
    }
    require_user_exists(conn, &user)?;
    if role == "user" {
        let admins: i64 =
            conn.query_row("SELECT COUNT(*) FROM users WHERE role = 'admin'", [], |r| r.get(0))?;
        if admins <= 1 && is_admin(conn, &user) {
            return Err(bad("cannot demote the last admin"));
        }
    }
    conn.execute("UPDATE users SET role = ?2 WHERE name = ?1", params![user, role])?;
    audit(conn, Some(&actor), "role_set", &format!("{user}={role}"))?;
    Ok(json!({"user": user, "role": role, "actor": actor}))
}

fn ban_add(conn: &Connection, body: &Value) -> ApiResult<Value> {
    let actor = require_str(body, "actor")?;
    require_admin(conn, &actor)?;
    let user = body_str(body, "user");
    let ip = body_str(body, "ip");
    if user.is_none() && ip.is_none() {
        return Err(bad("user or ip is required"));
    }
    if let Some(user) = &user {
        require_user_exists(conn, user)?;
    }
    let reason = body_str(body, "reason");
    let expires_at = body
        .get("expires_at")
        .and_then(|v| v.as_i64())
        .or_else(|| {
            body.get("expires_in")
                .and_then(|v| v.as_i64())
                .map(|secs| now_epoch() + secs)
        });
    conn.execute(
        "INSERT INTO bans(user, ip, reason, expires_at, active, created_by) VALUES (?1, ?2, ?3, ?4, 1, ?5)",
        params![user, ip, reason, expires_at, actor],
    )?;
    let id = conn.last_insert_rowid();
    if let Some(user) = &user {
        conn.execute("DELETE FROM sessions WHERE user = ?1", [user])?;
    }
    audit(conn, Some(&actor), "ban_add", &format!("id={id} user={user:?} ip={ip:?}"))?;
    Ok(json!({
        "id": id,
        "user": user,
        "ip": ip,
        "reason": reason,
        "expires_at": expires_at,
        "active": true
    }))
}

fn ban_remove(conn: &Connection, body: &Value) -> ApiResult<Value> {
    let actor = require_str(body, "actor")?;
    require_admin(conn, &actor)?;
    let id = body
        .get("id")
        .and_then(|v| v.as_i64())
        .ok_or_else(|| bad("id is required"))?;
    let updated = conn.execute("UPDATE bans SET active = 0 WHERE id = ?1", [id])?;
    if updated == 0 {
        return Err(not_found(format!("ban {id} not found")));
    }
    audit(conn, Some(&actor), "ban_remove", &format!("id={id}"))?;
    Ok(json!({"id": id, "removed": true}))
}

fn ban_list(conn: &Connection, actor: &str) -> ApiResult<Value> {
    require_admin(conn, actor)?;
    let mut stmt = conn.prepare(
        "SELECT id, user, ip, reason, expires_at, active, created_by, created_at FROM bans ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, Option<i64>>(4)?,
            r.get::<_, i64>(5)?,
            r.get::<_, Option<String>>(6)?,
            r.get::<_, String>(7)?,
        ))
    })?;
    let now = now_epoch();
    let mut bans = Vec::new();
    for row in rows {
        let (id, user, ip, reason, expires_at, active, created_by, created_at) = row?;
        bans.push(json!({
            "id": id,
            "user": user,
            "ip": ip,
            "reason": reason,
            "expires_at": expires_at,
            "active": active != 0,
            "expired": expires_at.map(|e| e <= now).unwrap_or(false),
            "created_by": created_by,
            "created_at": created_at
        }));
    }
    Ok(json!({"bans": bans}))
}

fn audit_list(conn: &Connection, actor: &str) -> ApiResult<Value> {
    require_admin(conn, actor)?;
    let mut stmt =
        conn.prepare("SELECT id, actor, action, detail, created_at FROM audit_log ORDER BY id")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
        ))
    })?;
    let mut entries = Vec::new();
    for row in rows {
        let (id, actor, action, detail, created_at) = row?;
        entries.push(json!({
            "id": id,
            "actor": actor,
            "action": action,
            "detail": detail,
            "created_at": created_at
        }));
    }
    Ok(json!({"entries": entries}))
}

// ---------------------------------------------------------------------------
// Card database (fixture or user-supplied import)
// ---------------------------------------------------------------------------

fn import_cards_jsonl(conn: &Connection, text: &str) -> ApiResult<usize> {
    let mut count = 0;
    for (line_no, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let card: Value = serde_json::from_str(line)
            .map_err(|e| bad(format!("line {}: {e}", line_no + 1)))?;
        let id = card
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| bad(format!("line {}: id missing", line_no + 1)))?;
        let name = card
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| bad(format!("line {}: name missing", line_no + 1)))?;
        let oracle_id = card.get("oracle_id").and_then(|v| v.as_str());
        conn.execute(
            "INSERT OR REPLACE INTO cards(id, name, oracle_id, data) VALUES (?1, ?2, ?3, ?4)",
            params![id, name, oracle_id, line],
        )?;
        count += 1;
    }
    Ok(count)
}

fn seed_cards(conn: &Connection, data_dir: &Path) -> Result<()> {
    if meta_get(conn, "fixture_seeded").is_some() {
        return Ok(());
    }
    let count = api_anyhow(import_cards_jsonl(conn, FIXTURE_CARDS))?;
    api_anyhow(meta_set(conn, "fixture_seeded", "1"))?;
    record_provenance(
        data_dir,
        "embedded fixture crates/port-p06-cockatrice/fixtures/cards.jsonl (copied from the committed P01 fixture derived from mtg-platform/data/m35_bulk_fixture.jsonl)",
        &sha256_hex(FIXTURE_CARDS.as_bytes()),
        FIXTURE_CARDS.len(),
    )?;
    let _ = count;
    Ok(())
}

fn lookup_card_value(conn: &Connection, key: &str) -> ApiResult<Option<Value>> {
    let data: Option<String> = conn
        .query_row(
            "SELECT data FROM cards WHERE id = ?1 OR oracle_id = ?1 OR name = ?1 LIMIT 1",
            [key],
            |r| r.get(0),
        )
        .optional()?;
    match data {
        Some(raw) => Ok(Some(serde_json::from_str(&raw)?)),
        None => Ok(None),
    }
}

fn search_cards(conn: &Connection, q: Option<&str>) -> ApiResult<Value> {
    let query = q.unwrap_or("").trim();
    let (sql, param) = if query.is_empty() {
        ("SELECT id, name, oracle_id FROM cards ORDER BY name LIMIT 100".to_string(), "%".to_string())
    } else {
        (
            "SELECT id, name, oracle_id FROM cards WHERE name LIKE ?1 OR id LIKE ?1 OR oracle_id LIKE ?1 ORDER BY name LIMIT 100".to_string(),
            format!("%{query}%"),
        )
    };
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params![param], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<String>>(2)?,
        ))
    })?;
    let mut cards = Vec::new();
    for row in rows {
        let (id, name, oracle_id) = row?;
        cards.push(json!({"id": id, "name": name, "oracle_id": oracle_id}));
    }
    Ok(json!({"object": "list", "total_cards": cards.len(), "data": cards}))
}

fn get_card(conn: &Connection, key: &str) -> ApiResult<Value> {
    lookup_card_value(conn, key)?.ok_or_else(|| not_found(format!("card {key} not found")))
}

// ---------------------------------------------------------------------------
// HTTP handlers
// ---------------------------------------------------------------------------

fn emit(state: &AppState, event: Value) {
    let _ = state.tx.send(event);
}

async fn healthz(State(state): State<AppState>) -> Json<Value> {
    let conn = state.db.lock().unwrap();
    let rooms: i64 = conn.query_row("SELECT COUNT(*) FROM rooms", [], |r| r.get(0)).unwrap_or(0);
    let clients: i64 =
        conn.query_row("SELECT COUNT(DISTINCT user) FROM sessions", [], |r| r.get(0)).unwrap_or(0);
    let cards: i64 = conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0)).unwrap_or(0);
    Json(health_payload(
        PORT_ID,
        json!({
            "rooms": rooms,
            "clients": clients,
            "cards": cards,
            "ui_assets": port_ui::asset_count(),
            "websocket": "/ws"
        }),
    ))
}

async fn http_register(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(register(&conn, &body))
}

async fn http_login(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = state.db.lock().unwrap();
    let result = login(&conn, &body);
    if let Ok(ref value) = result {
        emit(&state, json!({"type": "presence", "user": value["user"], "online": true}));
    }
    api_response(result)
}

async fn http_logout(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(logout(&conn, &body))
}

async fn http_list_rooms(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(list_rooms(&conn, query.get("actor").map(|s| s.as_str())))
}

async fn http_create_room(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = state.db.lock().unwrap();
    let result = create_room(&conn, &body);
    if let Ok(ref value) = result {
        emit(&state, json!({"type": "room_created", "room": value}));
    }
    api_response(result)
}

async fn http_room(
    State(state): State<AppState>,
    AxPath(room): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(get_room(&conn, &room, query.get("actor").map(|s| s.as_str())))
}

async fn http_join(
    State(state): State<AppState>,
    AxPath(room): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let result = join_room(&conn, &room, &body);
    if let Ok(ref value) = result {
        emit(&state, json!({"type": "room_join", "room": room, "member": value["user"], "role": value["role"]}));
    }
    api_response(result)
}

async fn http_leave(
    State(state): State<AppState>,
    AxPath(room): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let result = leave_room(&conn, &room, &body);
    if let Ok(ref value) = result {
        emit(&state, json!({"type": "room_leave", "room": room, "user": value["user"]}));
    }
    api_response(result)
}

async fn http_seats(State(state): State<AppState>, AxPath(room): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(
        fetch_room(&conn, &room).and_then(|_| seat_rows(&conn, &room)).map(|seats| json!({"room_id": room, "seats": seats})),
    )
}

async fn http_seat_assign(
    State(state): State<AppState>,
    AxPath(room): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let result = assign_seat(&conn, &room, &body);
    if let Ok(ref value) = result {
        emit(&state, json!({"type": "seat_assign", "room": room, "seat": value}));
    }
    api_response(result)
}

async fn http_seat_life(
    State(state): State<AppState>,
    AxPath(room): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let result = seat_life(&conn, &room, &body);
    if let Ok(ref value) = result {
        emit(&state, json!({"type": "life", "room": room, "seat": value}));
    }
    api_response(result)
}

async fn http_seat_color(
    State(state): State<AppState>,
    AxPath(room): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(seat_color(&conn, &room, &body))
}

async fn http_seat_counter(
    State(state): State<AppState>,
    AxPath(room): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let result = seat_counter(&conn, &room, &body);
    if let Ok(ref value) = result {
        emit(&state, json!({"type": "counter", "room": room, "seat": value}));
    }
    api_response(result)
}

async fn http_permanents(State(state): State<AppState>, AxPath(room): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(
        fetch_room(&conn, &room).and_then(|_| permanent_rows(&conn, &room)).map(|permanents| json!({"room_id": room, "permanents": permanents})),
    )
}

async fn http_create_permanent(
    State(state): State<AppState>,
    AxPath(room): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let result = create_permanent(&conn, &room, &body);
    if let Ok(ref value) = result {
        emit(&state, json!({"type": "permanent_create", "room": room, "permanent": value}));
    }
    api_response(result)
}

async fn http_permanent_update(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(update_permanent(&conn, &id, &body))
}

async fn http_permanent_delete(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(delete_permanent(&conn, &id, &json!({})))
}

async fn http_permanent_counter(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(permanent_counter(&conn, &id, &body))
}

async fn http_attach(
    State(state): State<AppState>,
    AxPath(_room): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let card_id = require_str(&body, "card");
    let result = card_id.and_then(|card_id| attach_card(&conn, &card_id, &body));
    api_response(result)
}

async fn http_detach(
    State(state): State<AppState>,
    AxPath(_room): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let card_id = require_str(&body, "card");
    let result = card_id.and_then(|card_id| detach_card(&conn, &card_id, &body));
    api_response(result)
}

async fn http_dice(
    State(state): State<AppState>,
    AxPath(room): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let result = roll_dice(&conn, &room, &body);
    if let Ok(ref value) = result {
        emit(&state, json!({"type": "dice", "room": room, "roll": value}));
    }
    api_response(result)
}

async fn http_coin(
    State(state): State<AppState>,
    AxPath(room): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let result = flip_coin(&conn, &room, &body);
    if let Ok(ref value) = result {
        emit(&state, json!({"type": "coin", "room": room, "flip": value}));
    }
    api_response(result)
}

async fn http_sideboard_get(
    State(state): State<AppState>,
    AxPath(room): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let user = query.get("user").cloned().unwrap_or_default();
    api_response(sideboard_list(&conn, &room, &user))
}

async fn http_sideboard_change(
    State(state): State<AppState>,
    AxPath(room): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let result = if body_str(&body, "action").as_deref() == Some("remove") {
        sideboard_remove(&conn, &room, &body)
    } else {
        sideboard_change(&conn, &room, &body)
    };
    api_response(result)
}

async fn http_start(
    State(state): State<AppState>,
    AxPath(room): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let result = start_game(&conn, &room, &body);
    if result.is_ok() {
        emit(&state, json!({"type": "game_start", "room": room}));
    }
    api_response(result)
}

async fn http_concede(
    State(state): State<AppState>,
    AxPath(room): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(concede_game(&conn, &room, &body))
}

async fn http_restart(
    State(state): State<AppState>,
    AxPath(room): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(restart_game(&conn, &room, &body))
}

async fn http_undo(
    State(state): State<AppState>,
    AxPath(room): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(undo_action(&conn, &room, &body))
}

async fn http_redo(
    State(state): State<AppState>,
    AxPath(room): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(redo_action(&conn, &room, &body))
}

async fn http_chat_history(
    State(state): State<AppState>,
    AxPath(room): AxPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(chat_history(&conn, &room, query.get("user").map(|s| s.as_str())))
}

async fn http_chat_send(
    State(state): State<AppState>,
    AxPath(room): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let result = send_chat(&conn, &room, &body);
    if let Ok(ref value) = result {
        emit(&state, json!({"type": "chat", "room": room, "chat": value}));
    }
    api_response(result)
}

async fn http_room_log(State(state): State<AppState>, AxPath(room): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(room_events(&conn, &room).map(|events| json!({"room_id": room, "events": events})))
}

async fn http_replay_share(
    State(state): State<AppState>,
    AxPath(room): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(replay_share(&conn, &room, &body))
}

async fn http_replay_get(State(state): State<AppState>, AxPath(token): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(replay_get(&conn, &token))
}

async fn http_allow_spectator(
    State(state): State<AppState>,
    AxPath(room): AxPath<String>,
    Json(body): Json<Value>,
) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(allow_spectator(&conn, &room, &body))
}

async fn http_presence(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(presence_view(
        &conn,
        query.get("room").map(|s| s.as_str()),
        query.get("actor").map(|s| s.as_str()),
    ))
}

async fn http_buddy_list(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let user = query.get("user").cloned().unwrap_or_default();
    api_response(buddy_list(&conn, &user))
}

async fn http_buddy_add(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(buddy_add(&conn, &body))
}

async fn http_buddy_remove(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(buddy_remove(&conn, &body))
}

async fn http_ignore_list(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let user = query.get("user").cloned().unwrap_or_default();
    api_response(ignore_list(&conn, &user))
}

async fn http_ignore_add(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(ignore_add(&conn, &body))
}

async fn http_ignore_remove(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(ignore_remove(&conn, &body))
}

async fn http_notifications(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let user = query.get("user").cloned().unwrap_or_default();
    api_response(notifications_list(&conn, &user))
}

async fn http_motd_get(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(motd_get(&conn, query.get("room").map(|s| s.as_str())))
}

async fn http_motd_set(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(motd_set(&conn, &body))
}

async fn http_role_set(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(set_user_role(&conn, &body))
}

async fn http_ban_list(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let actor = query.get("actor").cloned().unwrap_or_default();
    api_response(ban_list(&conn, &actor))
}

async fn http_ban_add(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(ban_add(&conn, &body))
}

async fn http_ban_remove(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(ban_remove(&conn, &body))
}

async fn http_audit(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let actor = query.get("actor").cloned().unwrap_or_default();
    api_response(audit_list(&conn, &actor))
}

async fn http_cards_search(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(search_cards(&conn, query.get("q").map(|s| s.as_str())))
}

async fn http_cards_import(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let conn = state.db.lock().unwrap();
    let text = body_str(&body, "jsonl").unwrap_or_default();
    api_response(import_cards_jsonl(&conn, &text).map(|count| json!({"imported": count})))
}

async fn http_card_get(State(state): State<AppState>, AxPath(key): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    api_response(get_card(&conn, &key))
}

// ---------------------------------------------------------------------------
// WebSocket
// ---------------------------------------------------------------------------

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let user = query.get("user").cloned();
    let room = query.get("room").cloned();
    ws.on_upgrade(move |socket| handle_ws(socket, state, user, room))
}

async fn handle_ws(socket: WebSocket, state: AppState, user: Option<String>, room: Option<String>) {
    let mut ws_token: Option<String> = None;
    if let Some(name) = &user {
        let conn = state.db.lock().unwrap();
        if user_exists(&conn, name).unwrap_or(false) {
            let token = new_token("ws");
            if conn
                .execute(
                    "INSERT INTO sessions(token, user, kind) VALUES (?1, ?2, 'ws')",
                    params![token, name],
                )
                .is_ok()
            {
                let _ = notify_buddies_online(&conn, name);
                let _ = audit(&conn, Some(name), "ws_connect", &format!("room={room:?}"));
                ws_token = Some(token);
            }
        }
    }
    emit(&state, json!({"type": "presence", "user": user, "online": true, "room": room}));
    let mut rx = state.tx.subscribe();
    let (mut sender, mut receiver) = socket.split();
    let hello = json!({
        "type": "hello",
        "port": PORT_ID,
        "user": user,
        "room": room,
        "online": presence_count(&state)
    });
    let _ = sender.send(Message::Text(hello.to_string().into())).await;
    loop {
        tokio::select! {
            incoming = receiver.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        let action: Value = serde_json::from_str(text.as_str()).unwrap_or(Value::Null);
                        let reply = handle_ws_action(&state, &action, user.as_deref());
                        let frame = match reply {
                            Ok(value) => value,
                            Err(err) => json!({"type": "error", "error": err.code, "message": err.message}),
                        };
                        if sender.send(Message::Text(frame.to_string().into())).await.is_err() {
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
    if let Some(token) = ws_token {
        let conn = state.db.lock().unwrap();
        let _ = conn.execute("DELETE FROM sessions WHERE token = ?1", [token]);
    }
    emit(&state, json!({"type": "presence", "user": user, "online": false}));
}

fn presence_count(state: &AppState) -> i64 {
    let conn = state.db.lock().unwrap();
    conn.query_row("SELECT COUNT(DISTINCT user) FROM sessions", [], |r| r.get(0))
        .unwrap_or(0)
}

fn handle_ws_action(state: &AppState, action: &Value, ws_user: Option<&str>) -> ApiResult<Value> {
    let kind = action.get("action").and_then(|v| v.as_str()).unwrap_or("");
    let conn = state.db.lock().unwrap();
    match kind {
        "ping" => Ok(json!({"type": "pong"})),
        "chat" => {
            let room = require_str(action, "room")?;
            let mut body = action.clone();
            if body.get("user").and_then(|v| v.as_str()).is_none() {
                if let Some(user) = ws_user {
                    body["user"] = json!(user);
                }
            }
            let chat = send_chat(&conn, &room, &body)?;
            emit(state, json!({"type": "chat", "room": room, "chat": chat}));
            Ok(json!({"type": "ack", "action": "chat", "chat": chat}))
        }
        "life" => {
            let room = require_str(action, "room")?;
            let seat = seat_life(&conn, &room, action)?;
            emit(state, json!({"type": "life", "room": room, "seat": seat}));
            Ok(json!({"type": "ack", "action": "life", "seat": seat}))
        }
        "dice" => {
            let room = require_str(action, "room")?;
            let mut body = action.clone();
            if body.get("user").and_then(|v| v.as_str()).is_none() {
                if let Some(user) = ws_user {
                    body["user"] = json!(user);
                }
            }
            let roll = roll_dice(&conn, &room, &body)?;
            emit(state, json!({"type": "dice", "room": room, "roll": roll}));
            Ok(json!({"type": "ack", "action": "dice", "roll": roll}))
        }
        "presence" => {
            let room = action.get("room").and_then(|v| v.as_str());
            let actor = action
                .get("user")
                .and_then(|v| v.as_str())
                .or(ws_user);
            let view = presence_view(&conn, room, actor)?;
            Ok(json!({"type": "presence", "presence": view}))
        }
        other => Err(bad(format!("unknown websocket action {other}"))),
    }
}

// ---------------------------------------------------------------------------
// Router and embedded UI
// ---------------------------------------------------------------------------

fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/ws", get(ws_handler))
        .route("/", get(http_ui))
        .route("/api/register", post(http_register))
        .route("/api/login", post(http_login))
        .route("/api/logout", post(http_logout))
        .route("/api/rooms", get(http_list_rooms).post(http_create_room))
        .route("/api/rooms/{room}", get(http_room))
        .route("/api/rooms/{room}/join", post(http_join))
        .route("/api/rooms/{room}/leave", post(http_leave))
        .route("/api/rooms/{room}/seats", get(http_seats))
        .route("/api/rooms/{room}/seat", post(http_seat_assign))
        .route("/api/rooms/{room}/seat/life", post(http_seat_life))
        .route("/api/rooms/{room}/seat/color", post(http_seat_color))
        .route("/api/rooms/{room}/seat/counter", post(http_seat_counter))
        .route("/api/rooms/{room}/permanents", get(http_permanents).post(http_create_permanent))
        .route("/api/permanents/{id}", post(http_permanent_update).delete(http_permanent_delete))
        .route("/api/permanents/{id}/counter", post(http_permanent_counter))
        .route("/api/rooms/{room}/attach", post(http_attach))
        .route("/api/rooms/{room}/detach", post(http_detach))
        .route("/api/rooms/{room}/dice", post(http_dice))
        .route("/api/rooms/{room}/coin", post(http_coin))
        .route("/api/rooms/{room}/sideboard", get(http_sideboard_get).post(http_sideboard_change))
        .route("/api/rooms/{room}/start", post(http_start))
        .route("/api/rooms/{room}/concede", post(http_concede))
        .route("/api/rooms/{room}/restart", post(http_restart))
        .route("/api/rooms/{room}/undo", post(http_undo))
        .route("/api/rooms/{room}/redo", post(http_redo))
        .route("/api/rooms/{room}/chat", get(http_chat_history).post(http_chat_send))
        .route("/api/rooms/{room}/log", get(http_room_log))
        .route("/api/rooms/{room}/replay", post(http_replay_share))
        .route("/api/rooms/{room}/spectators/allow", post(http_allow_spectator))
        .route("/api/replays/{token}", get(http_replay_get))
        .route("/api/presence", get(http_presence))
        .route("/api/buddies", get(http_buddy_list).post(http_buddy_add))
        .route("/api/buddies/remove", post(http_buddy_remove))
        .route("/api/ignores", get(http_ignore_list).post(http_ignore_add))
        .route("/api/ignores/remove", post(http_ignore_remove))
        .route("/api/notifications", get(http_notifications))
        .route("/api/motd", get(http_motd_get).post(http_motd_set))
        .route("/api/users/role", post(http_role_set))
        .route("/api/bans", get(http_ban_list).post(http_ban_add))
        .route("/api/bans/remove", post(http_ban_remove))
        .route("/api/audit", get(http_audit))
        .route("/api/cards", get(http_cards_search).post(http_cards_import))
        .route("/api/cards/{key}", get(http_card_get))
        .route("/{*path}", get(http_ui_asset))
        .with_state(state)
}

async fn http_ui() -> Response {
    ui_response("/")
}

async fn http_ui_asset(AxPath(path): AxPath<String>) -> Response {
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
    if normalized.is_empty() || normalized == "index.html" {
        let html = r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Cockatrice port (P06)</title>
<style>body{font-family:system-ui,sans-serif;margin:1.5rem;background:#14151a;color:#e8e8ee}h1{font-size:1.3rem}
section{border:1px solid #33384a;border-radius:8px;padding:1rem;margin:1rem 0;background:#1b1d25}
input,button,textarea{font:inherit;margin:.2rem;padding:.35rem;border-radius:4px;border:1px solid #3b4255;background:#101218;color:#e8e8ee}
button{background:#3157a6;cursor:pointer}pre{white-space:pre-wrap;background:#0c0d12;padding:.6rem;border-radius:6px;min-height:2rem}@media (max-width:720px){body{margin:.75rem}section{padding:.75rem}pre{overflow-x:auto}input,select,textarea,button{max-width:100%;box-sizing:border-box}}</style></head>
<body><main><h1>P06 Cockatrice local port</h1>
<p>Rooms, table seats/life/counters, permanents/tokens, dice/coin, sideboard, chat, buddies, admin and replay share.</p>
<section><h2>Rooms</h2>
<form id="roomForm"><input id="roomName" placeholder="room name" required aria-label="Room name"><input id="roomOwner" value="alice" placeholder="owner" aria-label="Room owner">
<select id="roomVisibility" aria-label="Room visibility"><option value="public">public</option><option value="private">private</option></select>
<input id="roomPassword" placeholder="password (private)" aria-label="Room password"><button>Create room</button></form>
<form id="roomListForm"><input id="roomActor" value="alice" placeholder="actor" aria-label="Room actor"><button>List rooms</button></form>
<pre id="roomsOut"></pre></section>
<section><h2>Table and chat</h2>
<form id="chatForm"><input id="chatRoom" value="room-1" placeholder="room id" aria-label="Room id"><input id="chatUser" value="alice" placeholder="user" aria-label="Chat user">
<input id="chatMessage" placeholder="message" required aria-label="Chat message"><button>Send chat</button></form>
<form id="diceForm"><input id="diceRoom" value="room-1" placeholder="room id" aria-label="Room id"><input id="diceUser" value="alice" placeholder="user" aria-label="Dice user">
<input id="diceSides" value="6" type="number" aria-label="Dice sides"><button>Roll dice</button></form>
<form id="joinForm"><input id="joinRoom" value="room-1" placeholder="room id" aria-label="Room id"><input id="joinUser" value="bob" placeholder="user" aria-label="Join user">
<select id="joinRole" aria-label="Join role"><option value="player">player</option><option value="spectator">spectator</option></select><button>Join room</button></form>
<pre id="tableOut"></pre></section>
<section><h2>History, log and replay</h2>
<form id="historyForm"><input id="historyRoom" value="room-1" placeholder="room id" aria-label="Room id"><input id="historyUser" value="alice" placeholder="viewer" aria-label="Viewer"><button>Chat history</button></form>
<form id="replayForm"><input id="replayRoom" value="room-1" placeholder="room id" aria-label="Room id"><button>Share replay</button></form>
<form id="replayViewForm"><input id="replayToken" placeholder="replay token" aria-label="Replay token"><button>Open replay</button></form>
<pre id="historyOut"></pre></section>
</main>
<script>
const out=id=>document.getElementById(id);
async function post(path,body){const r=await fetch(path,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(body)});return await r.json();}
async function get(path){const r=await fetch(path);return await r.json();}
document.getElementById('roomForm').onsubmit=async e=>{e.preventDefault();const body={name:out('roomName').value,owner:out('roomOwner').value,visibility:out('roomVisibility').value,password:out('roomPassword').value||null};out('roomsOut').textContent=JSON.stringify(await post('/api/rooms',body),null,2);};
document.getElementById('roomListForm').onsubmit=async e=>{e.preventDefault();out('roomsOut').textContent=JSON.stringify(await get('/api/rooms?actor='+encodeURIComponent(out('roomActor').value)),null,2);};
document.getElementById('chatForm').onsubmit=async e=>{e.preventDefault();out('tableOut').textContent=JSON.stringify(await post('/api/rooms/'+out('chatRoom').value+'/chat',{user:out('chatUser').value,message:out('chatMessage').value}),null,2);};
document.getElementById('diceForm').onsubmit=async e=>{e.preventDefault();out('tableOut').textContent=JSON.stringify(await post('/api/rooms/'+out('diceRoom').value+'/dice',{user:out('diceUser').value,sides:Number(out('diceSides').value)}),null,2);};
document.getElementById('joinForm').onsubmit=async e=>{e.preventDefault();out('tableOut').textContent=JSON.stringify(await post('/api/rooms/'+out('joinRoom').value+'/join',{user:out('joinUser').value,role:out('joinRole').value}),null,2);};
document.getElementById('historyForm').onsubmit=async e=>{e.preventDefault();out('historyOut').textContent=JSON.stringify(await get('/api/rooms/'+out('historyRoom').value+'/chat?user='+encodeURIComponent(out('historyUser').value)),null,2);};
document.getElementById('replayForm').onsubmit=async e=>{e.preventDefault();out('historyOut').textContent=JSON.stringify(await post('/api/rooms/'+out('replayRoom').value+'/replay',{}),null,2);};
document.getElementById('replayViewForm').onsubmit=async e=>{e.preventDefault();out('historyOut').textContent=JSON.stringify(await get('/api/replays/'+encodeURIComponent(out('replayToken').value)),null,2);};
</script></body></html>"#;
        return (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            html,
        )
            .into_response();
    }
    Err::<Response, AppError>(not_found(format!("no route or asset for /{normalized}"))).unwrap_err().into_response()
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db() -> (Db, tempfile::TempDir) {
        let dir = tempfile::TempDir::new().unwrap();
        let conn = open_db(dir.path(), &[MIGRATION]).unwrap();
        seed_cards(&conn, dir.path()).unwrap();
        (Arc::new(Mutex::new(conn)), dir)
    }

    fn setup_users(conn: &Connection) {
        register(conn, &json!({"user": "root", "password": "pw", "role": "admin"})).unwrap();
        register(conn, &json!({"user": "alice", "password": "pw"})).unwrap();
        register(conn, &json!({"user": "bob", "password": "pw"})).unwrap();
        register(conn, &json!({"user": "carol", "password": "pw"})).unwrap();
    }

    fn setup_room(conn: &Connection, name: &str) -> String {
        let room = create_room(
            conn,
            &json!({"name": name, "owner": "alice", "visibility": "public"}),
        )
        .unwrap();
        room["id"].as_str().unwrap().to_string()
    }

    #[test]
    fn p06_rooms_join_leave() {
        let (db, _d) = temp_db();
        let conn = db.lock().unwrap();
        setup_users(&conn);
        let room = setup_room(&conn, "Friday table");
        let joined = join_room(&conn, &room, &json!({"user": "bob"})).unwrap();
        assert_eq!(joined["role"], "player");
        assert_eq!(joined["seat"], 1);
        let spec = join_room(&conn, &room, &json!({"user": "carol", "role": "spectator"})).unwrap();
        assert_eq!(spec["role"], "spectator");
        let info = get_room(&conn, &room, Some("bob")).unwrap();
        assert_eq!(info["members"].as_array().unwrap().len(), 2);
        let left = leave_room(&conn, &room, &json!({"user": "bob"})).unwrap();
        assert_eq!(left["left"], true);
        let ev = room_events(&conn, &room).unwrap();
        assert!(ev.iter().any(|e| e["kind"] == "room_join"));
        assert!(ev.iter().any(|e| e["kind"] == "room_leave"));
    }

    #[test]
    fn p06_seats_life_counters_colors() {
        let (db, _d) = temp_db();
        let conn = db.lock().unwrap();
        setup_users(&conn);
        let room = setup_room(&conn, "Table");
        join_room(&conn, &room, &json!({"user": "bob"})).unwrap();
        join_room(&conn, &room, &json!({"user": "carol", "role": "spectator"})).unwrap();
        let assigned = assign_seat(&conn, &room, &json!({"seat": 2, "user": "bob", "color": "#112233"})).unwrap();
        assert_eq!(assigned["seat"], 2);
        assert_eq!(assigned["color"], "#112233");
        let life = seat_life(&conn, &room, &json!({"seat": 2, "delta": 3})).unwrap();
        assert_eq!(life["life"], 23);
        let _ = seat_life(&conn, &room, &json!({"seat": 2, "delta": -5})).unwrap();
        let life = seat_life(&conn, &room, &json!({"seat": 2, "delta": 0})).unwrap();
        assert_eq!(life["life"], 18);
        let c = seat_counter(&conn, &room, &json!({"seat": 2, "name": "poison", "delta": 2})).unwrap();
        assert_eq!(c["counters"]["poison"], 2);
        let c = seat_counter(&conn, &room, &json!({"seat": 2, "name": "poison", "delta": -2})).unwrap();
        assert!(c["counters"].get("poison").is_none());
        let color = seat_color(&conn, &room, &json!({"seat": 2, "color": "#abcdef"})).unwrap();
        assert_eq!(color["color"], "#abcdef");
    }

    #[test]
    fn p06_permanents_tokens_overrides() {
        let (db, _d) = temp_db();
        let conn = db.lock().unwrap();
        setup_users(&conn);
        let room = setup_room(&conn, "Table");
        let perm = create_permanent(
            &conn,
            &room,
            &json!({"user": "bob", "name": "Grizzly Bears", "pt": "2/2", "annotation": "summoning sick"}),
        )
        .unwrap();
        assert_eq!(perm["pt"], "2/2");
        assert_eq!(perm["annotation"], "summoning sick");
        let token = create_permanent(
            &conn,
            &room,
            &json!({"user": "bob", "name": "Goblin Token", "token": true, "power": "1", "toughness": "1"}),
        )
        .unwrap();
        assert_eq!(token["is_token"], true);
        assert_eq!(token["pt"], "1/1");
        let id = perm["id"].as_str().unwrap();
        let updated = update_permanent(&conn, id, &json!({"pt": "4/5", "annotation": "buffed"})).unwrap();
        assert_eq!(updated["pt"], "4/5");
        assert_eq!(updated["annotation"], "buffed");
        let counted = permanent_counter(&conn, id, &json!({"name": "+1/+1", "delta": 1})).unwrap();
        assert_eq!(counted["counters"]["+1/+1"], 1);
        let from_card = create_permanent(&conn, &room, &json!({"user": "bob", "card_id": "The Darkhold"})).unwrap();
        assert_eq!(from_card["name"], "The Darkhold");
    }

    #[test]
    fn p06_attach_detach_relate() {
        let (db, _d) = temp_db();
        let conn = db.lock().unwrap();
        setup_users(&conn);
        let room = setup_room(&conn, "Table");
        join_room(&conn, &room, &json!({"user": "bob"})).unwrap();
        let aura = create_permanent(&conn, &room, &json!({"user": "bob", "name": "Aura"})).unwrap();
        let host = create_permanent(&conn, &room, &json!({"user": "bob", "name": "Host"})).unwrap();
        let aura_id = aura["id"].as_str().unwrap();
        let host_id = host["id"].as_str().unwrap();
        assert!(attach_card(&conn, aura_id, &json!({"target": aura_id})).is_err());
        let attached = attach_card(&conn, aura_id, &json!({"target": host_id})).unwrap();
        assert_eq!(attached["attached_to"], host_id);
        let seat_attached = attach_card(&conn, aura_id, &json!({"target": "seat:1"})).unwrap();
        assert_eq!(seat_attached["attached_to"], "seat:1");
        let detached = detach_card(&conn, aura_id, &json!({})).unwrap();
        assert!(detached["attached_to"].is_null());
    }

    #[test]
    fn p06_dice_coin() {
        let (db, _d) = temp_db();
        let conn = db.lock().unwrap();
        setup_users(&conn);
        let room = setup_room(&conn, "Table");
        for seed in [1_u64, 7, 42] {
            for value in roll_values(seed, 6, 128) {
                assert!((1..=6).contains(&value));
            }
        }
        let roll = roll_dice(&conn, &room, &json!({"user": "bob", "sides": 20, "count": 3})).unwrap();
        assert_eq!(roll["values"].as_array().unwrap().len(), 3);
        assert!(roll["values"].as_array().unwrap().iter().all(|v| (1..=20).contains(&v.as_u64().unwrap())));
        assert!(roll_dice(&conn, &room, &json!({"user": "bob", "sides": 1})).is_err());
        let coin = flip_coin(&conn, &room, &json!({"user": "bob", "count": 4})).unwrap();
        let results = coin["results"].as_array().unwrap();
        assert_eq!(results.len(), 4);
        assert!(results.iter().all(|r| r == "heads" || r == "tails"));
    }

    #[test]
    fn p06_sideboard() {
        let (db, _d) = temp_db();
        let conn = db.lock().unwrap();
        setup_users(&conn);
        let room = setup_room(&conn, "Table");
        let added = sideboard_change(&conn, &room, &json!({"user": "bob", "card": "The Darkhold", "qty": 2})).unwrap();
        assert_eq!(added["qty"], 2);
        let one = sideboard_remove(&conn, &room, &json!({"user": "bob", "card": "The Darkhold", "qty": 1})).unwrap();
        assert_eq!(one["qty"], 1);
        let list = sideboard_list(&conn, &room, "bob").unwrap();
        assert_eq!(list["total"], 1);
        let zero = sideboard_remove(&conn, &room, &json!({"user": "bob", "card": "The Darkhold"})).unwrap();
        assert_eq!(zero["qty"], 0);
        let list = sideboard_list(&conn, &room, "bob").unwrap();
        assert_eq!(list["total"], 0);
    }

    #[test]
    fn p06_restart_concede_undo_redo() {
        let (db, _d) = temp_db();
        let conn = db.lock().unwrap();
        setup_users(&conn);
        let room = setup_room(&conn, "Table");
        join_room(&conn, &room, &json!({"user": "bob"})).unwrap();
        let life = seat_life(&conn, &room, &json!({"seat": 1, "delta": 5})).unwrap();
        assert_eq!(life["life"], 25);
        let perm = create_permanent(&conn, &room, &json!({"user": "bob", "name": "Bear", "pt": "2/2"})).unwrap();
        let undo = undo_action(&conn, &room, &json!({"actor": "bob"})).unwrap();
        assert_eq!(undo["undone"], true);
        assert!(undo["permanents"].as_array().unwrap().is_empty());
        let redo = redo_action(&conn, &room, &json!({"actor": "bob"})).unwrap();
        assert_eq!(redo["redone"], true);
        assert_eq!(redo["permanents"].as_array().unwrap().len(), 1);
        let _ = perm;
        concede_game(&conn, &room, &json!({"user": "bob"})).unwrap();
        start_game(&conn, &room, &json!({"actor": "alice"})).unwrap();
        let restarted = restart_game(&conn, &room, &json!({"actor": "alice"})).unwrap();
        assert_eq!(restarted["seats"][0]["life"], 20);
        assert!(restarted["permanents"].as_array().unwrap().is_empty());
    }

    #[test]
    fn p06_log_export_replay_share() {
        let (db, d) = temp_db();
        let conn = db.lock().unwrap();
        setup_users(&conn);
        let room = setup_room(&conn, "Table");
        join_room(&conn, &room, &json!({"user": "bob"})).unwrap();
        create_permanent(&conn, &room, &json!({"user": "bob", "name": "Bear", "pt": "2/2"})).unwrap();
        let share = replay_share(&conn, &room, &json!({"actor": "bob"})).unwrap();
        let token = share["share_token"].as_str().unwrap();
        let events = room_events(&conn, &room).unwrap();
        assert!(events.len() >= 3);
        let replay = replay_get(&conn, token).unwrap();
        assert_eq!(replay["room_id"], room);
        assert!(!replay["events"].as_array().unwrap().is_empty());
        // Export path writes JSONL from the same event stream.
        let export = d.path().join("events.jsonl");
        let mut out = String::new();
        for event in &events {
            out.push_str(&event.to_string());
            out.push('\n');
        }
        std::fs::write(&export, out).unwrap();
        let lines = std::fs::read_to_string(&export).unwrap().lines().count();
        assert_eq!(lines, events.len());
    }

    #[test]
    fn p06_chat_history_presence_ignore() {
        let (db, _d) = temp_db();
        let conn = db.lock().unwrap();
        setup_users(&conn);
        let room = setup_room(&conn, "Table");
        join_room(&conn, &room, &json!({"user": "bob"})).unwrap();
        join_room(&conn, &room, &json!({"user": "carol"})).unwrap();
        send_chat(&conn, &room, &json!({"user": "bob", "message": "hello from bob"})).unwrap();
        send_chat(&conn, &room, &json!({"user": "carol", "message": "hello from carol"})).unwrap();
        ignore_add(&conn, &json!({"user": "alice", "ignored": "bob"})).unwrap();
        let history_alice = chat_history(&conn, &room, Some("alice")).unwrap();
        let messages: Vec<&str> = history_alice["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["message"].as_str().unwrap())
            .collect();
        assert!(!messages.contains(&"hello from bob"));
        assert!(messages.contains(&"hello from carol"));
        let history_carol = chat_history(&conn, &room, Some("carol")).unwrap();
        assert_eq!(history_carol["messages"].as_array().unwrap().len(), 2);
        let viewer_ignored: HashSet<String> = ["bob"].into_iter().map(|s| s.to_string()).collect();
        assert!(!chat_visible(Some("alice"), "bob", &viewer_ignored));
        assert!(chat_visible(Some("alice"), "carol", &viewer_ignored));
        assert!(chat_visible(None, "bob", &viewer_ignored));
        login(&conn, &json!({"user": "bob", "password": "pw"})).unwrap();
        login(&conn, &json!({"user": "carol", "password": "pw"})).unwrap();
        let presence = presence_view(&conn, Some(&room), Some("alice")).unwrap();
        assert_eq!(presence["players"], json!(["bob", "carol"]));
        assert!(presence["online"].as_array().unwrap().iter().any(|v| v == "bob"));
        assert!(!presence["nicks"].as_array().unwrap().is_empty());
    }

    #[test]
    fn p06_buddy_ignore_lists_presence_notifications() {
        let (db, _d) = temp_db();
        let conn = db.lock().unwrap();
        setup_users(&conn);
        buddy_add(&conn, &json!({"user": "alice", "buddy": "bob"})).unwrap();
        assert!(buddy_add(&conn, &json!({"user": "alice", "buddy": "alice"})).is_err());
        assert!(matches!(buddy_add(&conn, &json!({"user": "alice", "buddy": "ghost"})), Err(e) if e.code == "not_found"));
        let list = buddy_list(&conn, "alice").unwrap();
        assert_eq!(list["buddies"], json!(["bob"]));
        assert!(list["online"].as_array().unwrap().is_empty());
        login(&conn, &json!({"user": "bob", "password": "pw"})).unwrap();
        let list = buddy_list(&conn, "alice").unwrap();
        assert_eq!(list["online"], json!(["bob"]));
        let notes = notifications_list(&conn, "alice").unwrap();
        assert_eq!(notes["notifications"][0]["kind"], "buddy_online");
        let presence = presence_view(&conn, None, Some("alice")).unwrap();
        assert_eq!(presence["buddies_online"], json!(["bob"]));
        ignore_add(&conn, &json!({"user": "alice", "ignored": "carol"})).unwrap();
        let ignores = ignore_list(&conn, "alice").unwrap();
        assert_eq!(ignores["ignored"], json!(["carol"]));
        ignore_remove(&conn, &json!({"user": "alice", "ignored": "carol"})).unwrap();
        assert!(ignore_list(&conn, "alice").unwrap()["ignored"].as_array().unwrap().is_empty());
        buddy_remove(&conn, &json!({"user": "alice", "buddy": "bob"})).unwrap();
        assert!(buddy_list(&conn, "alice").unwrap()["buddies"].as_array().unwrap().is_empty());
    }

    #[test]
    fn p06_motd_admin_bans_audit() {
        let (db, _d) = temp_db();
        let conn = db.lock().unwrap();
        setup_users(&conn);
        assert!(motd_set(&conn, &json!({"actor": "alice", "text": "hi"})).is_err());
        motd_set(&conn, &json!({"actor": "root", "text": "Welcome to Friday table"})).unwrap();
        let motd = motd_get(&conn, None).unwrap();
        assert_eq!(motd["motd"], "Welcome to Friday table");
        let future = now_epoch() + 3600;
        let ban = ban_add(&conn, &json!({"actor": "root", "user": "bob", "reason": "spam", "expires_at": future})).unwrap();
        assert_eq!(ban["active"], true);
        assert!(login(&conn, &json!({"user": "bob", "password": "pw"})).is_err());
        let expired = now_epoch() - 60;
        ban_add(&conn, &json!({"actor": "root", "user": "carol", "reason": "old", "expires_at": expired})).unwrap();
        assert!(login(&conn, &json!({"user": "carol", "password": "pw"})).is_ok());
        assert!(ban_active(None, now_epoch()));
        assert!(ban_active(Some(future), now_epoch()));
        assert!(!ban_active(Some(expired), now_epoch()));
        let bans = ban_list(&conn, "root").unwrap();
        assert_eq!(bans["bans"].as_array().unwrap().len(), 2);
        let id = ban["id"].as_i64().unwrap();
        ban_remove(&conn, &json!({"actor": "root", "id": id})).unwrap();
        assert!(login(&conn, &json!({"user": "bob", "password": "pw"})).is_ok());
        let audit = audit_list(&conn, "root").unwrap();
        assert!(audit["entries"].as_array().unwrap().iter().any(|e| e["action"] == "ban_add"));
    }

    #[test]
    fn p06_user_levels_binary_admin() {
        let (db, _d) = temp_db();
        let conn = db.lock().unwrap();
        setup_users(&conn);
        let err = register(&conn, &json!({"user": "mod", "password": "pw", "role": "moderator"})).unwrap_err();
        assert_eq!(err.code, "bad_request");
        assert!(set_user_role(&conn, &json!({"actor": "root", "user": "alice", "role": "moderator"})).is_err());
        assert!(set_user_role(&conn, &json!({"actor": "alice", "user": "bob", "role": "admin"})).is_err());
        let promoted = set_user_role(&conn, &json!({"actor": "root", "user": "alice", "role": "admin"})).unwrap();
        assert_eq!(promoted["role"], "admin");
        assert!(set_user_role(&conn, &json!({"actor": "root", "user": "alice", "role": "user"})).is_ok());
        let demoted = set_user_role(&conn, &json!({"actor": "root", "user": "alice", "role": "user"})).unwrap();
        assert_eq!(demoted["role"], "user");
        assert!(register(&conn, &json!({"user": "sneaky", "password": "pw", "role": "admin"})).is_err());
        let roles: Vec<String> = {
            let mut stmt = conn.prepare("SELECT role FROM users ORDER BY name").unwrap();
            let rows = stmt.query_map([], |r| r.get::<_, String>(0)).unwrap();
            rows.collect::<Result<Vec<_>, _>>().unwrap()
        };
        assert!(roles.iter().all(|r| r == "user" || r == "admin"));
    }

    #[test]
    fn p06_private_room_visibility_password() {
        let (db, _d) = temp_db();
        let conn = db.lock().unwrap();
        setup_users(&conn);
        let private = create_room(
            &conn,
            &json!({"name": "Secret", "owner": "alice", "visibility": "private", "password": "s3cret"}),
        )
        .unwrap();
        let id = private["id"].as_str().unwrap();
        assert_eq!(private["password_protected"], true);
        assert!(private.get("password_hash").is_none());
        let list_bob = list_rooms(&conn, Some("bob")).unwrap();
        assert!(list_bob["rooms"].as_array().unwrap().is_empty());
        let list_alice = list_rooms(&conn, Some("alice")).unwrap();
        assert_eq!(list_alice["rooms"].as_array().unwrap().len(), 1);
        assert!(get_room(&conn, id, Some("bob")).is_err());
        assert!(join_room(&conn, id, &json!({"user": "bob", "password": "wrong"})).is_err());
        let joined = join_room(&conn, id, &json!({"user": "bob", "password": "s3cret"})).unwrap();
        assert_eq!(joined["joined"], true);
        let list_bob = list_rooms(&conn, Some("bob")).unwrap();
        assert_eq!(list_bob["rooms"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn p06_spectator_policy() {
        let (db, _d) = temp_db();
        let conn = db.lock().unwrap();
        setup_users(&conn);
        let none_room = create_room(
            &conn,
            &json!({"name": "No watchers", "owner": "alice", "spectator_policy": "none"}),
        )
        .unwrap();
        let none_id = none_room["id"].as_str().unwrap();
        assert!(join_room(&conn, none_id, &json!({"user": "bob", "role": "spectator"})).is_err());
        let allow_room = create_room(
            &conn,
            &json!({"name": "Allowlist", "owner": "alice", "spectator_policy": "allowlist"}),
        )
        .unwrap();
        let allow_id = allow_room["id"].as_str().unwrap();
        assert!(join_room(&conn, allow_id, &json!({"user": "bob", "role": "spectator"})).is_err());
        assert!(allow_spectator(&conn, allow_id, &json!({"actor": "bob", "user": "bob"})).is_err());
        allow_spectator(&conn, allow_id, &json!({"actor": "alice", "user": "bob"})).unwrap();
        let joined = join_room(&conn, allow_id, &json!({"user": "bob", "role": "spectator"})).unwrap();
        assert_eq!(joined["role"], "spectator");
    }

    #[test]
    fn p06_auth_login_register() {
        let (db, _d) = temp_db();
        let conn = db.lock().unwrap();
        register(&conn, &json!({"user": "root", "password": "pw", "role": "admin"})).unwrap();
        assert!(login(&conn, &json!({"user": "root", "password": "bad"})).is_err());
        let logged = login(&conn, &json!({"user": "root", "password": "pw"})).unwrap();
        assert!(logged["token"].as_str().unwrap().starts_with("tok-"));
        assert_eq!(logged["role"], "admin");
        assert!(register(&conn, &json!({"user": "root", "password": "pw"})).is_err());
        let out = logout(&conn, &json!({"user": "root"})).unwrap();
        assert_eq!(out["logged_out"], 1);
        assert!(presence_view(&conn, None, None).unwrap()["online"].as_array().unwrap().is_empty());
    }

    #[test]
    fn p06_card_db_import_search() {
        let (db, _d) = temp_db();
        let conn = db.lock().unwrap();
        let found = search_cards(&conn, Some("Darkhold")).unwrap();
        assert_eq!(found["total_cards"], 1);
        let card = get_card(&conn, "The Darkhold").unwrap();
        assert_eq!(card["name"], "The Darkhold");
        let imported = import_cards_jsonl(
            &conn,
            "{\"id\":\"user-card-1\",\"name\":\"User Sample Card\",\"oracle_id\":\"user-oracle-1\"}\n",
        )
        .unwrap();
        assert_eq!(imported, 1);
        assert_eq!(get_card(&conn, "user-card-1").unwrap()["name"], "User Sample Card");
    }

    #[test]
    fn p06_state_restore_sqlite() {
        let dir = tempfile::TempDir::new().unwrap();
        let room_id;
        let perm_id;
        {
            let conn = open_db(dir.path(), &[MIGRATION]).unwrap();
            seed_cards(&conn, dir.path()).unwrap();
            setup_users(&conn);
            room_id = setup_room(&conn, "Persistent");
            join_room(&conn, &room_id, &json!({"user": "bob"})).unwrap();
            let perm = create_permanent(&conn, &room_id, &json!({"user": "bob", "name": "Bear", "pt": "2/2"})).unwrap();
            perm_id = perm["id"].as_str().unwrap().to_string();
            let _ = seat_life(&conn, &room_id, &json!({"seat": 1, "delta": 4})).unwrap();
        }
        let conn = open_db(dir.path(), &[MIGRATION]).unwrap();
        let info = get_room(&conn, &room_id, Some("alice")).unwrap();
        assert_eq!(info["seats"][0]["life"], 24);
        assert_eq!(info["permanents"][0]["id"], perm_id);
        assert_eq!(info["members"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn p06_audit_lobby_start_ban_ip_expiry() {
        let (db, _d) = temp_db();
        let conn = db.lock().unwrap();
        setup_users(&conn);
        let room = setup_room(&conn, "Lobby game");
        join_room(&conn, &room, &json!({"user": "bob"})).unwrap();
        join_room(&conn, &room, &json!({"user": "carol"})).unwrap();
        let started = start_game(&conn, &room, &json!({"actor": "alice"})).unwrap();
        assert_eq!(started["started"], true);
        let seat = assign_seat(&conn, &room, &json!({"seat": 3, "user": "bob"})).unwrap();
        assert_eq!(seat["color"].as_str().unwrap().starts_with('#'), true);
        let future = now_epoch() + 3600;
        let expired = now_epoch() - 10;
        ban_add(&conn, &json!({"actor": "root", "ip": "10.0.0.9", "reason": "ip ban", "expires_at": future})).unwrap();
        assert!(login(&conn, &json!({"user": "alice", "password": "pw", "ip": "10.0.0.9"})).is_err());
        assert!(login(&conn, &json!({"user": "carol", "password": "pw", "ip": "10.0.0.10"})).is_ok());
        ban_add(&conn, &json!({"actor": "root", "ip": "10.0.0.11", "reason": "expired", "expires_at": expired})).unwrap();
        assert!(login(&conn, &json!({"user": "alice", "password": "pw", "ip": "10.0.0.11"})).is_ok());
        let audit = audit_list(&conn, "root").unwrap();
        assert!(audit["entries"].as_array().unwrap().iter().any(|e| e["action"] == "game_start"));
        assert!(ban_list(&conn, "root").unwrap()["bans"].as_array().unwrap().iter().any(|b| b["expired"] == true));
    }
}
