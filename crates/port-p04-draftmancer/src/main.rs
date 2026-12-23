//! P04 Draftmancer clean-room parity port: CLI, HTTP/WebSocket server and smoke tests.

#![allow(dead_code)] // retained parity helper surface shared with tests/fixtures
mod core;
mod draft;
mod logs;
#[cfg(test)]
mod tests;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use core::*;
use futures_util::{SinkExt, StreamExt};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path as FsPath, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;
use tokio::sync::broadcast;

#[derive(Clone)]
struct AppState {
    db: Arc<Mutex<Connection>>,
    tx: broadcast::Sender<Value>,
}

#[derive(ClapParser, Debug)]
#[command(
    name = "port-p04-draftmancer",
    version = port_core::VERSION,
    about = "Clean-room Rust parity port of Senryoku/Draftmancer (single binary, SQLite, no Node runtime)"
)]
struct Cli {
    /// Data directory for SQLite, provenance and logs (default ~/.local/share/mtg-ports/p04-draftmancer)
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    /// Accepted for the mtg-ports common interface; no browser/GUI is required
    #[arg(long, global = true)]
    headless: bool,
    /// Import a Draftmancer log v2.1 JSON file into the local log store
    #[arg(long, global = true)]
    import: Option<PathBuf>,
    /// Export all stored logs (JSON bundle) to a file
    #[arg(long, global = true)]
    export: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Start the HTTP/WebSocket server
    Serve {
        #[arg(long, default_value = "127.0.0.1:18104")]
        addr: String,
    },
    /// Show embedded fixture/provenance details
    Provenance,
    /// List fixture cards
    Cards,
    /// Create a draft room
    RoomCreate {
        name: String,
        #[arg(long)]
        owner: String,
        #[arg(long)]
        id: Option<String>,
        #[arg(long)]
        bots: Option<u32>,
        #[arg(long)]
        max_players: Option<u32>,
        #[arg(long)]
        boosters_per_player: Option<u32>,
        #[arg(long)]
        cards_per_booster: Option<u32>,
        #[arg(long)]
        allow_spectators: bool,
        #[arg(long)]
        hide_picks: bool,
        #[arg(long)]
        max_timer: Option<u32>,
        #[arg(long)]
        tournament_timer: bool,
        #[arg(long)]
        review_timer: Option<u32>,
        #[arg(long)]
        set_restriction: Option<String>,
        #[arg(long)]
        owner_is_player: Option<bool>,
    },
    /// List rooms
    RoomList,
    /// Show a room
    RoomInfo {
        room: String,
        #[arg(long)]
        viewer: Option<String>,
    },
    /// Join a room as player or spectator
    Join {
        room: String,
        user: String,
        #[arg(long, default_value = "player")]
        role: String,
    },
    /// Leave a room (or disconnect while drafting)
    Leave { room: String, user: String },
    /// Set ready state
    Ready {
        room: String,
        user: String,
        state: String,
    },
    /// Run an owner ready check
    ReadyCheck { room: String, actor: String },
    /// Transfer ownership
    SetOwner {
        room: String,
        actor: String,
        new_owner: String,
    },
    /// Request/approve a vote-for-takeover
    Takeover {
        room: String,
        actor: String,
        #[arg(long)]
        votes: Option<String>,
    },
    /// Kick/remove a player or spectator
    Kick {
        room: String,
        actor: String,
        user: String,
    },
    /// Replace a disconnected player with the local bot
    ReplaceDisconnected {
        room: String,
        actor: String,
        user: String,
    },
    /// Disconnect a player during a draft
    Disconnect {
        room: String,
        user: String,
        #[arg(long, default_value_t = 30)]
        grace_seconds: i64,
    },
    /// Sweep players whose disconnect grace expired
    Sweep { room: String },
    /// Reconnect a disconnected player and retrieve updated log
    Reconnect { room: String, user: String },
    /// Set mutable bot count
    SetBots {
        room: String,
        actor: String,
        count: u32,
    },
    /// Randomize seating order
    RandomizeSeating {
        room: String,
        actor: String,
        #[arg(long)]
        seed: Option<u64>,
    },
    /// Set seating order (comma separated human ids)
    SetSeating {
        room: String,
        actor: String,
        order: String,
    },
    /// Patch session options from a JSON object
    SetOptions {
        room: String,
        actor: String,
        #[arg(long)]
        json: String,
    },
    /// Set timers
    SetTimers {
        room: String,
        actor: String,
        #[arg(long)]
        pick: Option<u32>,
        #[arg(long)]
        tournament: bool,
        #[arg(long)]
        review: Option<u32>,
    },
    /// Set hidePicks
    SetHidePicks {
        room: String,
        actor: String,
        value: bool,
    },
    /// Set personalLogs
    SetPersonalLogs {
        room: String,
        actor: String,
        value: bool,
    },
    /// Set maxPlayers
    SetMaxPlayers {
        room: String,
        actor: String,
        count: u32,
    },
    /// Set set restriction (comma separated set codes)
    SetRestriction {
        room: String,
        actor: String,
        sets: String,
    },
    /// Set custom boosters (comma separated set codes, empty for default)
    SetCustomBoosters {
        room: String,
        actor: String,
        boosters: String,
    },
    /// Enable/disable local bot suggestions
    SetBotSuggestions {
        room: String,
        actor: String,
        enabled: bool,
    },
    /// Set a custom card list from a JSON or text file
    CustomCardList {
        room: String,
        actor: String,
        #[arg(long)]
        file: PathBuf,
    },
    /// Import a Cube Cobra cube JSON
    ImportCube {
        room: String,
        actor: String,
        #[arg(long)]
        file: PathBuf,
        #[arg(long, default_value = "Cube Cobra")]
        service: String,
        #[arg(long)]
        cube_id: String,
        #[arg(long)]
        match_versions: bool,
    },
    /// Start a draft
    Start {
        room: String,
        actor: String,
        #[arg(long, default_value = "booster")]
        mode: String,
        #[arg(long)]
        boosters: Option<u32>,
        #[arg(long)]
        seed: Option<u64>,
        #[arg(long)]
        two_picks_per_grid: bool,
        #[arg(long)]
        teams: Option<String>,
        #[arg(long)]
        starting_funds: Option<u32>,
        #[arg(long)]
        packets: Option<u32>,
    },
    /// Pick a card (index into current pack)
    Pick {
        room: String,
        user: String,
        #[arg(long)]
        index: Option<usize>,
        #[arg(long)]
        pick: Option<String>,
        #[arg(long)]
        burn: Option<String>,
    },
    /// Perform a mode-specific draft action with JSON args
    Action {
        room: String,
        user: String,
        action: String,
        #[arg(long, default_value = "{}")]
        args: String,
    },
    /// Pause the draft
    Pause { room: String, actor: String },
    /// Resume the draft
    Resume { room: String, actor: String },
    /// Show draft state
    State {
        room: String,
        #[arg(long)]
        viewer: Option<String>,
    },
    /// Show/export room log
    Log {
        room: String,
        #[arg(long)]
        user: Option<String>,
        #[arg(long, default_value = "draftmancer")]
        format: String,
    },
    /// Export room log to a file
    LogExport {
        room: String,
        #[arg(long)]
        user: Option<String>,
        #[arg(long, default_value = "draftmancer")]
        format: String,
        #[arg(long)]
        file: Option<PathBuf>,
    },
    /// Import a Draftmancer log v2.1 file
    LogImport {
        file: PathBuf,
        #[arg(long)]
        session_id: Option<String>,
    },
    /// Convert an MTGO draft log text file to Draftmancer log v2.1
    ConvertMtgoLog {
        file: PathBuf,
        #[arg(long)]
        user_id: Option<String>,
        #[arg(long)]
        user_name: Option<String>,
    },
    /// Show stats for a room log
    Stats { room: String },
    /// Export a player's limited deck
    DeckExport {
        room: String,
        user: String,
        #[arg(long, default_value = "mtga")]
        format: String,
        #[arg(long)]
        preferred_basics: Option<String>,
        #[arg(long, default_value_t = 0)]
        sideboard_basics: u32,
    },
    /// Set a player's decklist
    SetDecklist {
        room: String,
        user: String,
        #[arg(long, default_value = "")]
        main: String,
        #[arg(long, default_value = "")]
        side: String,
        #[arg(long, default_value = "")]
        lands: String,
    },
    /// Get local bot suggestions for a player
    Suggest { room: String, user: String },
    /// Retrieve updated draft logs for reconnect
    RetrieveLogs {
        room: String,
        user: String,
        log_session_id: String,
        timestamp: i64,
        #[arg(long)]
        last_update: Option<i64>,
    },
    /// Show room audit/session events
    Events { room: String },
}

fn parse_csv_ids(raw: &str) -> Value {
    json!(raw
        .split(',')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect::<Vec<_>>())
}

fn print_json(value: &Value) {
    println!("{}", serde_json::to_string_pretty(value).unwrap_or_else(|_| "null".into()));
}

fn run_command(conn: &Connection, cmd: Command, data_dir: &FsPath) -> anyhow::Result<()> {
    let result: ApiResult<Value> = match cmd {
        Command::Serve { addr } => {
            // Handled in async main; unreachable here.
            return Err(anyhow::anyhow!("serve must be dispatched in async main for {addr}"));
        }
        Command::Provenance => {
            let counts: (i64, i64, i64) = (
                conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))?,
                conn.query_row("SELECT COUNT(*) FROM rooms", [], |r| r.get(0))?,
                conn.query_row("SELECT COUNT(*) FROM draft_logs", [], |r| r.get(0))?,
            );
            let path = data_dir.join("provenance.jsonl");
            let lines: Vec<Value> = std::fs::read_to_string(&path)
                .unwrap_or_default()
                .lines()
                .filter_map(|l| serde_json::from_str::<Value>(l).ok())
                .collect();
            Ok(json!({
                "port": PORT_ID,
                "no_node_runtime": true,
                "no_external_bot_services": true,
                "no_network_calls": true,
                "fixtures": {
                    "cards": FIXTURE_CARDS.lines().filter(|l| !l.trim().is_empty()).count(),
                    "cardsSha256": port_core::sha256_hex(FIXTURE_CARDS.as_bytes()),
                    "logSha256": port_core::sha256_hex(FIXTURE_LOG.as_bytes()),
                },
                "counts": {"cards": counts.0, "rooms": counts.1, "logs": counts.2},
                "provenance": lines,
            }))
        }
        Command::Cards => {
            let cards: Vec<Value> = all_cards(conn)?.into_iter().map(|c| c.to_json()).collect();
            Ok(json!({"object": "list", "total_cards": cards.len(), "data": cards}))
        }
        Command::RoomCreate {
            name,
            owner,
            id,
            bots,
            max_players,
            boosters_per_player,
            cards_per_booster,
            allow_spectators,
            hide_picks,
            max_timer,
            tournament_timer,
            review_timer,
            set_restriction,
            owner_is_player,
        } => {
            let mut body = serde_json::Map::new();
            body.insert("name".into(), json!(name));
            body.insert("owner".into(), json!(owner));
            if let Some(id) = id {
                body.insert("id".into(), json!(id));
            }
            if let Some(b) = bots {
                body.insert("bots".into(), json!(b));
            }
            if let Some(m) = max_players {
                body.insert("maxPlayers".into(), json!(m));
            }
            if let Some(b) = boosters_per_player {
                body.insert("boostersPerPlayer".into(), json!(b));
            }
            if let Some(c) = cards_per_booster {
                body.insert("cardsPerBooster".into(), json!(c));
            }
            if allow_spectators {
                body.insert("allowSpectators".into(), json!(true));
            }
            if hide_picks {
                body.insert("hidePicks".into(), json!(true));
            }
            if let Some(t) = max_timer {
                body.insert("maxTimer".into(), json!(t));
            }
            if tournament_timer {
                body.insert("tournamentTimer".into(), json!(true));
            }
            if let Some(t) = review_timer {
                body.insert("reviewTimer".into(), json!(t));
            }
            if let Some(s) = set_restriction {
                body.insert("setRestriction".into(), parse_csv_ids(&s));
            }
            if let Some(v) = owner_is_player {
                body.insert("ownerIsPlayer".into(), json!(v));
            }
            create_room(conn, &Value::Object(body))
        }
        Command::RoomList => {
            let rooms: Vec<Value> = list_rooms(conn)?
                .into_iter()
                .map(|r| {
                    json!({
                        "id": r.id, "name": r.name, "owner": r.owner, "drafting": r.drafting,
                        "bots": r.bots, "maxPlayers": r.max_players, "setRestriction": r.set_restriction,
                    })
                })
                .collect();
            Ok(json!({"rooms": rooms, "count": rooms.len()}))
        }
        Command::RoomInfo { room, viewer } => draft::room_info(conn, &room, viewer.as_deref()),
        Command::Join { room, user, role } => {
            join_room(conn, &room, &json!({"user": user, "role": role}))
        }
        Command::Leave { room, user } => leave_room(conn, &room, &user),
        Command::Ready { room, user, state } => {
            set_ready(conn, &room, &json!({"user": user, "state": state}))
        }
        Command::ReadyCheck { room, actor } => ready_check(conn, &room, &actor),
        Command::SetOwner { room, actor, new_owner } => set_owner(conn, &room, &actor, &new_owner),
        Command::Takeover { room, actor, votes } => {
            draft::request_takeover(conn, &room, &actor, votes.as_deref())
        }
        Command::Kick { room, actor, user } => kick_player(conn, &room, &actor, &user),
        Command::ReplaceDisconnected { room, actor, user } => {
            draft::replace_disconnected(conn, &room, &actor, &user)
        }
        Command::Disconnect { room, user, grace_seconds } => {
            draft::disconnect_user(conn, &room, &user, grace_seconds)
        }
        Command::Sweep { room } => draft::sweep_disconnected(conn, &room),
        Command::Reconnect { room, user } => draft::reconnect_user(conn, &room, &user),
        Command::SetBots { room, actor, count } => {
            update_options(conn, &room, &actor, &json!({"bots": count}))
        }
        Command::RandomizeSeating { room, actor, seed } => {
            randomize_seating(conn, &room, &actor, seed)
        }
        Command::SetSeating { room, actor, order } => {
            set_seating(conn, &room, &actor, &parse_id_list(&order))
        }
        Command::SetOptions { room, actor, json } => {
            let patch: Value = serde_json::from_str(&json)
                .map_err(|e| ApiError::bad_request("invalid_json", format!("Invalid JSON: {e}")))?;
            update_options(conn, &room, &actor, &patch)
        }
        Command::SetTimers { room, actor, pick, tournament, review } => {
            let mut patch = serde_json::Map::new();
            if let Some(p) = pick {
                patch.insert("maxTimer".into(), json!(p));
            }
            if tournament {
                patch.insert("tournamentTimer".into(), json!(true));
            }
            if let Some(r) = review {
                patch.insert("reviewTimer".into(), json!(r));
            }
            update_options(conn, &room, &actor, &Value::Object(patch))
        }
        Command::SetHidePicks { room, actor, value } => {
            update_options(conn, &room, &actor, &json!({"hidePicks": value}))
        }
        Command::SetPersonalLogs { room, actor, value } => {
            update_options(conn, &room, &actor, &json!({"personalLogs": value}))
        }
        Command::SetMaxPlayers { room, actor, count } => {
            update_options(conn, &room, &actor, &json!({"maxPlayers": count}))
        }
        Command::SetRestriction { room, actor, sets } => {
            update_options(conn, &room, &actor, &json!({"setRestriction": parse_csv_ids(&sets)}))
        }
        Command::SetCustomBoosters { room, actor, boosters } => {
            let list: Vec<String> = boosters
                .split(',')
                .map(|s| s.trim().to_string())
                .collect();
            update_options(conn, &room, &actor, &json!({"customBoosters": list}))
        }
        Command::SetBotSuggestions { room, actor, enabled } => {
            update_options(conn, &room, &actor, &json!({"disableBotSuggestions": !enabled}))
        }
        Command::CustomCardList { room, actor, file } => {
            let text = std::fs::read_to_string(&file)?;
            let list: Value = if file.extension().and_then(|e| e.to_str()) == Some("json") {
                serde_json::from_str(&text).map_err(|e| ApiError::bad_request("invalid_json", e.to_string()))?
            } else {
                json!(text)
            };
            draft::set_custom_card_list(conn, &room, &actor, &json!({"list": list}))
        }
        Command::ImportCube { room, actor, file, service, cube_id, match_versions } => {
            let text = std::fs::read_to_string(&file)?;
            let cube: Value = serde_json::from_str(&text)
                .map_err(|e| ApiError::bad_request("invalid_json", e.to_string()))?;
            draft::import_cube(
                conn,
                &room,
                &actor,
                &json!({"service": service, "cubeID": cube_id, "matchVersions": match_versions, "cube": cube}),
            )
        }
        Command::Start {
            room,
            actor,
            mode,
            boosters,
            seed,
            two_picks_per_grid,
            teams,
            starting_funds,
            packets,
        } => {
            let mut body = json!({"actor": actor, "mode": mode, "twoPicksPerGrid": two_picks_per_grid});
            if let Some(b) = boosters {
                body["boosters"] = json!(b);
            }
            if let Some(s) = seed {
                body["seed"] = json!(s);
            }
            if let Some(t) = teams {
                body["teams"] = json!(t);
            }
            if let Some(f) = starting_funds {
                body["startingFunds"] = json!(f);
            }
            if let Some(p) = packets {
                body["packets"] = json!(p);
            }
            draft::start_draft(conn, &room, &body)
        }
        Command::Pick { room, user, index, pick, burn } => {
            let mut body = json!({"user": user});
            if let Some(i) = index {
                body["index"] = json!(i);
            }
            if let Some(p) = pick {
                body["pick"] = parse_csv_ids(&p);
            }
            if let Some(b) = burn {
                body["burn"] = parse_csv_ids(&b);
            }
            draft::pick_card(conn, &room, &body)
        }
        Command::Action { room, user, action, args } => {
            let args_value: Value = serde_json::from_str(&args)
                .map_err(|e| ApiError::bad_request("invalid_json", format!("Invalid args JSON: {e}")))?;
            draft::draft_action(conn, &room, &json!({"user": user, "action": action, "args": args_value}))
        }
        Command::Pause { room, actor } => draft::pause_draft(conn, &room, &actor),
        Command::Resume { room, actor } => draft::resume_draft(conn, &room, &actor),
        Command::State { room, viewer } => {
            let info = draft::room_info(conn, &room, viewer.as_deref())?;
            Ok(info.get("draftState").cloned().unwrap_or(Value::Null))
        }
        Command::Log { room, user, format } => {
            let exported = match logs::log_export(conn, &room, user.as_deref(), &format) {
                Ok((content, mime)) => Ok((content, mime)),
                Err(err) if err.code == "not_found" => {
                    let (raw, _, _, _) = logs::raw_log(conn, &room)?;
                    Ok((raw, "application/json".to_string()))
                }
                Err(err) => Err(err),
            };
            let (content, mime) = exported?;
            print_json(&json!({"room": room, "format": format, "mime": mime, "content": content}));
            return Ok(());
        }
        Command::LogExport { room, user, format, file } => {
            let (content, mime) = logs::log_export(conn, &room, user.as_deref(), &format)?;
            if let Some(path) = file {
                std::fs::write(&path, &content)?;
                Ok(json!({"room": room, "format": format, "mime": mime, "bytes": content.len(), "written": path.display().to_string()}))
            } else {
                print_json(&json!({"room": room, "format": format, "mime": mime, "content": content}));
                return Ok(());
            }
        }
        Command::LogImport { file, session_id } => {
            let raw = std::fs::read_to_string(&file)?;
            let mut value = logs::import_log_raw(conn, &raw, &format!("file:{}", file.display()))?;
            if let Some(sid) = session_id {
                value["requestedSessionID"] = json!(sid);
            }
            Ok(value)
        }
        Command::ConvertMtgoLog { file, user_id, user_name } => {
            let raw = std::fs::read_to_string(&file)?;
            logs::convert_mtgo_log(conn, &raw, user_id.as_deref(), user_name.as_deref())
        }
        Command::Stats { room } => logs::stats(conn, &room),
        Command::DeckExport { room, user, format, preferred_basics, sideboard_basics } => {
            let mut input = json!({"user": user, "format": format, "sideboardBasics": sideboard_basics});
            if let Some(p) = preferred_basics {
                input["preferredBasics"] = json!(p);
            }
            let (content, mime) = logs::deck_export(conn, &room, &input)?;
            print_json(&json!({"room": room, "user": user, "format": format, "mime": mime, "content": content}));
            return Ok(());
        }
        Command::SetDecklist { room, user, main, side, lands } => {
            let mut lands_value = serde_json::Map::new();
            if lands.trim().is_empty() {
                for color in ["W", "U", "B", "R", "G"] {
                    lands_value.insert(color.into(), json!(0));
                }
            } else {
                for (k, v) in parse_lands(&lands) {
                    lands_value.insert(k, json!(v));
                }
                for color in ["W", "U", "B", "R", "G"] {
                    lands_value
                        .entry(color.to_string())
                        .or_insert(json!(0));
                }
            }
            draft::set_decklist(
                conn,
                &room,
                &json!({"user": user, "main": parse_csv_ids(&main), "side": parse_csv_ids(&side), "lands": Value::Object(lands_value)}),
            )
        }
        Command::Suggest { room, user } => draft::suggest(conn, &room, &user),
        Command::RetrieveLogs { room, user, log_session_id, timestamp, last_update } => {
            let mut body = json!({"user": user, "logSessionID": log_session_id, "timestamp": timestamp});
            if let Some(l) = last_update {
                body["lastUpdate"] = json!(l);
            }
            logs::retrieve_updated_logs(conn, &room, &body)
        }
        Command::Events { room } => {
            let _room = load_room(conn, &room)?;
            Ok(json!({"room": room, "events": events_for(conn, &room, None)?}))
        }
    };
    match result {
        Ok(value) => print_json(&value),
        Err(err) => {
            print_json(&err.to_value());
            std::process::exit(1);
        }
    }
    Ok(())
}

fn api_response(result: ApiResult<Value>) -> Response {
    match result {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err(err) => {
            let status = StatusCode::from_u16(err.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
            (status, Json(err.to_value())).into_response()
        }
    }
}

fn emit(tx: &broadcast::Sender<Value>, room: &str, event: &str, data: Value) {
    let _ = tx.send(json!({"type": "event", "event": event, "room": room, "data": data}));
}

fn run_db<T>(state: &AppState, f: impl FnOnce(&Connection) -> ApiResult<T>) -> ApiResult<T> {
    let conn = state
        .db
        .lock()
        .map_err(|_| ApiError::new(500, "db_error", "database lock poisoned"))?;
    f(&conn)
}

fn room_from_value(v: &Value) -> Option<String> {
    v.get("room")
        .and_then(Value::as_str)
        .or_else(|| v.get("id").and_then(Value::as_str))
        .or_else(|| v.get("sessionID").and_then(Value::as_str))
        .map(ToString::to_string)
}

// ---------------------------------------------------------------------------
// HTTP handlers
// ---------------------------------------------------------------------------

async fn http_healthz(State(state): State<AppState>) -> Response {
    let db_counts = run_db(&state, |conn| {
        let rooms: i64 = conn
            .query_row("SELECT COUNT(*) FROM rooms", [], |r| r.get(0))
            .unwrap_or(0);
        let logs: i64 = conn
            .query_row("SELECT COUNT(*) FROM draft_logs", [], |r| r.get(0))
            .unwrap_or(0);
        let cards: i64 = conn
            .query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))
            .unwrap_or(0);
        Ok(json!({"rooms": rooms, "logs": logs, "cards": cards}))
    })
    .unwrap_or_else(|_| json!({}));
    let payload = port_core::health_payload(
        PORT_ID,
        json!({
            "storage": "sqlite",
            "data_dir": "configured",
            "fixtures": "embedded",
            "ui": true,
            "ui_assets": port_ui::asset_count(),
            "websocket": true,
            "external_bot_services": false,
            "network_calls": false,
            "node_runtime": false,
            "draft_log_version": "2.1",
            "draft_formats": [
                "booster", "sealed", "grid", "rochester", "rotisserie", "solomon",
                "winston", "winchester", "housman", "minesweeper", "silent_auction",
                "team_sealed", "team_draft", "jumpstart"
            ],
            "counts": db_counts,
        }),
    );
    (StatusCode::OK, Json(payload)).into_response()
}

async fn http_create_room(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let result = run_db(&state, |conn| create_room(conn, &body));
    if let Ok(ref v) = result {
        if let Some(room) = room_from_value(v) {
            emit(&state.tx, &room, "room_created", json!({"room": room}));
        }
    }
    api_response(result)
}

async fn http_rooms(State(state): State<AppState>) -> Response {
    let result = run_db(&state, |conn| {
        let rooms: Vec<Value> = list_rooms(conn)?
            .into_iter()
            .map(|r| {
                json!({
                    "id": r.id, "name": r.name, "owner": r.owner, "drafting": r.drafting,
                    "bots": r.bots, "maxPlayers": r.max_players, "setRestriction": r.set_restriction,
                    "customBoosters": r.custom_boosters, "mode": r.mode,
                })
            })
            .collect();
        Ok(json!({"rooms": rooms, "count": rooms.len()}))
    });
    api_response(result)
}

async fn http_room_info(
    State(state): State<AppState>,
    Path(room): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let viewer = q.get("viewer").cloned().or_else(|| q.get("actor").cloned());
    let result = run_db(&state, |conn| draft::room_info(conn, &room, viewer.as_deref()));
    api_response(result)
}

async fn http_join(State(state): State<AppState>, Path(room): Path<String>, Json(body): Json<Value>) -> Response {
    let result = run_db(&state, |conn| join_room(conn, &room, &body));
    if result.is_ok() {
        emit(&state.tx, &room, "user_joined", body);
    }
    api_response(result)
}

async fn http_leave(State(state): State<AppState>, Path(room): Path<String>, Json(body): Json<Value>) -> Response {
    let user = body.get("user").and_then(Value::as_str).unwrap_or("");
    let result = run_db(&state, |conn| leave_room(conn, &room, user));
    if result.is_ok() {
        emit(&state.tx, &room, "user_left", json!({"user": user}));
    }
    api_response(result)
}

async fn http_ready(State(state): State<AppState>, Path(room): Path<String>, Json(body): Json<Value>) -> Response {
    let result = run_db(&state, |conn| set_ready(conn, &room, &body));
    if result.is_ok() {
        emit(&state.tx, &room, "ready_state", body);
    }
    api_response(result)
}

async fn http_ready_check(State(state): State<AppState>, Path(room): Path<String>, Json(body): Json<Value>) -> Response {
    let actor = body.get("actor").and_then(Value::as_str).unwrap_or("");
    let result = run_db(&state, |conn| ready_check(conn, &room, actor));
    if result.is_ok() {
        emit(&state.tx, &room, "ready_check", body);
    }
    api_response(result)
}

async fn http_owner(State(state): State<AppState>, Path(room): Path<String>, Json(body): Json<Value>) -> Response {
    let actor = body.get("actor").and_then(Value::as_str).unwrap_or("");
    let new_owner = body
        .get("newOwner")
        .or_else(|| body.get("new_owner"))
        .or_else(|| body.get("user"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let result = run_db(&state, |conn| set_owner(conn, &room, actor, new_owner));
    if result.is_ok() {
        emit(&state.tx, &room, "session_owner", json!({"owner": new_owner}));
    }
    api_response(result)
}

async fn http_takeover(State(state): State<AppState>, Path(room): Path<String>, Json(body): Json<Value>) -> Response {
    let actor = body.get("actor").and_then(Value::as_str).unwrap_or("");
    let votes = body.get("votes").and_then(Value::as_str);
    let result = run_db(&state, |conn| draft::request_takeover(conn, &room, actor, votes));
    if result.is_ok() {
        emit(&state.tx, &room, "session_owner", json!({"owner": actor, "voteTakeover": true}));
    }
    api_response(result)
}

async fn http_kick(State(state): State<AppState>, Path(room): Path<String>, Json(body): Json<Value>) -> Response {
    let actor = body.get("actor").and_then(Value::as_str).unwrap_or("");
    let user = body.get("user").and_then(Value::as_str).unwrap_or("");
    let result = run_db(&state, |conn| kick_player(conn, &room, actor, user));
    if result.is_ok() {
        emit(&state.tx, &room, "user_removed", json!({"user": user}));
    }
    api_response(result)
}

async fn http_replace(State(state): State<AppState>, Path(room): Path<String>, Json(body): Json<Value>) -> Response {
    let actor = body.get("actor").and_then(Value::as_str).unwrap_or("");
    let user = body.get("user").and_then(Value::as_str).unwrap_or("");
    let result = run_db(&state, |conn| draft::replace_disconnected(conn, &room, actor, user));
    if result.is_ok() {
        emit(&state.tx, &room, "seat_taken_over", json!({"user": user, "replaced": true}));
    }
    api_response(result)
}

async fn http_disconnect(State(state): State<AppState>, Path(room): Path<String>, Json(body): Json<Value>) -> Response {
    let user = body.get("user").and_then(Value::as_str).unwrap_or("");
    let grace = body.get("graceSeconds").and_then(Value::as_i64).unwrap_or(30);
    let result = run_db(&state, |conn| draft::disconnect_user(conn, &room, user, grace));
    if result.is_ok() {
        emit(&state.tx, &room, "user_disconnected", json!({"user": user}));
    }
    api_response(result)
}

async fn http_sweep(State(state): State<AppState>, Path(room): Path<String>) -> Response {
    let result = run_db(&state, |conn| draft::sweep_disconnected(conn, &room));
    if result.is_ok() {
        emit(&state.tx, &room, "sweep", json!({}));
    }
    api_response(result)
}

async fn http_reconnect(State(state): State<AppState>, Path(room): Path<String>, Json(body): Json<Value>) -> Response {
    let user = body.get("user").and_then(Value::as_str).unwrap_or("");
    let result = run_db(&state, |conn| draft::reconnect_user(conn, &room, user));
    if result.is_ok() {
        emit(&state.tx, &room, "user_reconnected", json!({"user": user}));
    }
    api_response(result)
}

async fn http_options(State(state): State<AppState>, Path(room): Path<String>, Json(body): Json<Value>) -> Response {
    let actor = body.get("actor").and_then(Value::as_str).unwrap_or("");
    let patch = body.get("options").cloned().unwrap_or_else(|| {
        let mut clone = body.clone();
        if let Some(obj) = clone.as_object_mut() {
            obj.remove("actor");
        }
        clone
    });
    let result = run_db(&state, |conn| update_options(conn, &room, actor, &patch));
    if result.is_ok() {
        emit(&state.tx, &room, "session_options", patch);
    }
    api_response(result)
}

async fn http_seating(State(state): State<AppState>, Path(room): Path<String>, Json(body): Json<Value>) -> Response {
    let actor = body.get("actor").and_then(Value::as_str).unwrap_or("");
    let order: Vec<String> = body
        .get("order")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(ToString::to_string).collect())
        .unwrap_or_default();
    let result = run_db(&state, |conn| set_seating(conn, &room, actor, &order));
    if result.is_ok() {
        emit(&state.tx, &room, "seating", json!({"order": order}));
    }
    api_response(result)
}

async fn http_randomize(State(state): State<AppState>, Path(room): Path<String>, Json(body): Json<Value>) -> Response {
    let actor = body.get("actor").and_then(Value::as_str).unwrap_or("");
    let seed = body.get("seed").and_then(Value::as_u64);
    let result = run_db(&state, |conn| randomize_seating(conn, &room, actor, seed));
    if result.is_ok() {
        emit(&state.tx, &room, "seating", json!({"randomized": true}));
    }
    api_response(result)
}

async fn http_custom_list(State(state): State<AppState>, Path(room): Path<String>, Json(body): Json<Value>) -> Response {
    let actor = body.get("actor").and_then(Value::as_str).unwrap_or("");
    let result = run_db(&state, |conn| draft::set_custom_card_list(conn, &room, actor, &body));
    if result.is_ok() {
        emit(&state.tx, &room, "custom_card_list", json!({}));
    }
    api_response(result)
}

async fn http_import_cube(State(state): State<AppState>, Path(room): Path<String>, Json(body): Json<Value>) -> Response {
    let actor = body.get("actor").and_then(Value::as_str).unwrap_or("");
    let result = run_db(&state, |conn| draft::import_cube(conn, &room, actor, &body));
    if result.is_ok() {
        emit(&state.tx, &room, "cube_imported", json!({}));
    }
    api_response(result)
}

async fn http_start(State(state): State<AppState>, Path(room): Path<String>, Json(body): Json<Value>) -> Response {
    let result = run_db(&state, |conn| draft::start_draft(conn, &room, &body));
    if result.is_ok() {
        emit(&state.tx, &room, "start_draft", json!({"mode": body.get("mode").cloned().unwrap_or(json!("booster"))}));
    }
    api_response(result)
}

async fn http_pick(State(state): State<AppState>, Path(room): Path<String>, Json(body): Json<Value>) -> Response {
    let result = run_db(&state, |conn| draft::pick_card(conn, &room, &body));
    if result.is_ok() {
        emit(&state.tx, &room, "pick", body);
    }
    api_response(result)
}

async fn http_action(State(state): State<AppState>, Path(room): Path<String>, Json(body): Json<Value>) -> Response {
    let result = run_db(&state, |conn| draft::draft_action(conn, &room, &body));
    if result.is_ok() {
        emit(&state.tx, &room, "draft_action", body);
    }
    api_response(result)
}

async fn http_pause(State(state): State<AppState>, Path(room): Path<String>, Json(body): Json<Value>) -> Response {
    let actor = body.get("actor").and_then(Value::as_str).unwrap_or("");
    let result = run_db(&state, |conn| draft::pause_draft(conn, &room, actor));
    if result.is_ok() {
        emit(&state.tx, &room, "pause_draft", json!({"paused": true}));
    }
    api_response(result)
}

async fn http_resume(State(state): State<AppState>, Path(room): Path<String>, Json(body): Json<Value>) -> Response {
    let actor = body.get("actor").and_then(Value::as_str).unwrap_or("");
    let result = run_db(&state, |conn| draft::resume_draft(conn, &room, actor));
    if result.is_ok() {
        emit(&state.tx, &room, "resume_draft", json!({"paused": false}));
    }
    api_response(result)
}

async fn http_state(
    State(state): State<AppState>,
    Path(room): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let viewer = q.get("viewer").cloned();
    let result = run_db(&state, |conn| {
        let info = draft::room_info(conn, &room, viewer.as_deref())?;
        Ok(info.get("draftState").cloned().unwrap_or(Value::Null))
    });
    api_response(result)
}

async fn http_stats(State(state): State<AppState>, Path(room): Path<String>) -> Response {
    api_response(run_db(&state, |conn| logs::stats(conn, &room)))
}

async fn http_suggest(State(state): State<AppState>, Path(room): Path<String>, Query(q): Query<HashMap<String, String>>) -> Response {
    let user = q.get("user").cloned().unwrap_or_default();
    api_response(run_db(&state, |conn| draft::suggest(conn, &room, &user)))
}

async fn http_deck_export(
    State(state): State<AppState>,
    Path(room): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let format = q.get("format").cloned().unwrap_or_else(|| "mtga".into());
    let user = q.get("user").cloned().unwrap_or_default();
    let sideboard_basics: u32 = q.get("sideboardBasics").and_then(|s| s.parse().ok()).unwrap_or(0);
    let result = run_db(&state, |conn| {
        let (content, mime) = logs::deck_export(
            conn,
            &room,
            &json!({"user": user, "format": format, "sideboardBasics": sideboard_basics}),
        )?;
        Ok(json!({"room": room, "user": user, "format": format, "mime": mime, "content": content}))
    });
    api_response(result)
}

async fn http_set_decklist(State(state): State<AppState>, Path(room): Path<String>, Json(body): Json<Value>) -> Response {
    let result = run_db(&state, |conn| draft::set_decklist(conn, &room, &body));
    api_response(result)
}

async fn http_log_export(
    State(state): State<AppState>,
    Path(room): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let format = q.get("format").cloned().unwrap_or_else(|| "draftmancer".into());
    let user = q.get("user").cloned();
    let result = run_db(&state, |conn| {
        let (content, mime) = logs::log_export(conn, &room, user.as_deref(), &format)?;
        Ok(json!({"room": room, "format": format, "mime": mime, "content": content}))
    });
    api_response(result)
}

async fn http_retrieve(State(state): State<AppState>, Path(room): Path<String>, Json(body): Json<Value>) -> Response {
    api_response(run_db(&state, |conn| logs::retrieve_updated_logs(conn, &room, &body)))
}

async fn http_import_log(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    api_response(run_db(&state, |conn| logs::import_log_value(conn, &body, "http")))
}

async fn http_convert_mtgo(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let raw = body.get("text").or_else(|| body.get("log")).and_then(Value::as_str).unwrap_or("");
    let user_id = body.get("userID").or_else(|| body.get("user_id")).and_then(Value::as_str);
    let user_name = body.get("userName").or_else(|| body.get("user_name")).and_then(Value::as_str);
    api_response(run_db(&state, |conn| {
        let mut v = logs::convert_mtgo_log(conn, raw, user_id, user_name)?;
        if body.get("import").and_then(Value::as_bool).unwrap_or(false) {
            v = logs::import_log_value(conn, &v, "mtgo-convert")?;
        }
        Ok(v)
    }))
}

async fn http_list_logs(State(state): State<AppState>) -> Response {
    api_response(run_db(&state, |conn| logs::export_all_logs(conn)))
}

async fn http_get_log(State(state): State<AppState>, Path(session): Path<String>) -> Response {
    let result = run_db(&state, |conn| logs::raw_log(conn, &session));
    match result {
        Ok((raw, _time, _updated, _room)) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/json")],
            raw,
        )
            .into_response(),
        Err(err) => api_response(Err(err)),
    }
}

async fn http_cards(State(state): State<AppState>) -> Response {
    api_response(run_db(&state, |conn| {
        let cards: Vec<Value> = all_cards(conn)?.into_iter().map(|c| c.to_json()).collect();
        Ok(json!({"object": "list", "total_cards": cards.len(), "data": cards}))
    }))
}

async fn http_upstream_log(
    State(state): State<AppState>,
    Path(session): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let result = run_db(&state, |conn| {
        let (raw, _time, _updated, room_id) = logs::raw_log(conn, &session)?;
        let viewer = q.get("user").cloned();
        if let Some(rid) = room_id {
            let room = load_room(conn, &rid)?;
            if room.drafting {
                return Err(ApiError::forbidden("Draft is not finished yet."));
            }
            if room.draft_log_recipients == "none" || room.draft_log_recipients == "owner" {
                if viewer.as_deref() != Some(room.owner.as_str()) {
                    return Err(ApiError::forbidden("Draft log is not available to this user."));
                }
            }
            if room.draft_log_recipients == "delayed" {
                return Ok(json!({
                    "status": 200,
                    "log": logs::log_for_user(conn, &room, viewer.as_deref())?,
                }));
            }
            let parsed: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
            if room.draft_log_recipients == "everyone" {
                return Ok(json!({"status": 200, "log": parsed}));
            }
        }
        Ok(json!({"status": 200, "log": serde_json::from_str::<Value>(&raw).unwrap_or(Value::Null)}))
    });
    api_response(result)
}

async fn http_get_users(State(state): State<AppState>, Path(session): Path<String>) -> Response {
    let result = run_db(&state, |conn| {
        let (raw, _time, _updated, _room) = logs::raw_log(conn, &session)?;
        let log: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
        let users: Vec<Value> = log
            .get("users")
            .and_then(Value::as_object)
            .map(|map| {
                map.values()
                    .map(|u| json!({
                        "userID": u.get("userID").cloned().unwrap_or(Value::Null),
                        "userName": u.get("userName").cloned().unwrap_or(Value::Null),
                        "isBot": u.get("isBot").cloned().unwrap_or(json!(false)),
                    }))
                    .collect()
            })
            .unwrap_or_default();
        Ok(json!({"sessionID": session, "users": users}))
    });
    api_response(result)
}

async fn http_collection(State(state): State<AppState>, Path(session): Path<String>) -> Response {
    let result = run_db(&state, |conn| {
        let (raw, _time, _updated, _room) = logs::raw_log(conn, &session)?;
        let log: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
        Ok(json!({
            "sessionID": session,
            "cards": log.get("carddata").cloned().unwrap_or(json!({})),
        }))
    });
    api_response(result)
}

async fn http_collection_text(State(state): State<AppState>, Path(session): Path<String>) -> Response {
    let result = run_db(&state, |conn| {
        let (raw, _time, _updated, _room) = logs::raw_log(conn, &session)?;
        let log: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
        let mut out = String::new();
        if let Some(carddata) = log.get("carddata").and_then(Value::as_object) {
            for card in carddata.values() {
                if let Some(name) = card.get("name").and_then(Value::as_str) {
                    out.push_str(&format!("1 {name}\n"));
                }
            }
        }
        Ok(json!({"sessionID": session, "text": out}))
    });
    api_response(result)
}

const UI_HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Draftmancer port (P04)</title>
<style>
:root { color-scheme: dark; --bg: #12151d; --panel: #1b2030; --ink: #eef1f8; --muted: #aab3c5; --accent: #7c5cff; --line: #30384d; font-family: system-ui, -apple-system, "Segoe UI", sans-serif; }
* { box-sizing: border-box; }
body { margin: 0; background: radial-gradient(900px 420px at 50% -10%, #2a2350 0%, var(--bg) 60%); color: var(--ink); line-height: 1.5; }
header { padding: 1.5rem 1.25rem 1rem; border-bottom: 1px solid var(--line); background: rgba(18,21,29,.75); }
header h1 { margin: 0 0 .3rem; font-size: 1.5rem; letter-spacing: .01em; }
header p { margin: 0; color: var(--muted); max-width: 72ch; }
main { max-width: 980px; margin: 0 auto; padding: 1.25rem; display: grid; gap: 1rem; }
section { background: var(--panel); border: 1px solid var(--line); border-radius: 10px; padding: 1rem 1.1rem; }
h2 { margin: 0 0 .5rem; font-size: 1.05rem; color: #fff; }
p { margin: .4rem 0; }
code { font-family: ui-monospace, SFMono-Regular, monospace; background: #0e1118; border: 1px solid var(--line); border-radius: 5px; padding: .1rem .35rem; color: #d9d2ff; overflow-wrap: anywhere; }
ul { margin: .4rem 0; padding-left: 1.2rem; }
li { margin: .25rem 0; }
a { color: #b9a8ff; }
.badge { display: inline-block; background: #2a2350; color: #d9d2ff; border: 1px solid #4b3d8f; border-radius: 999px; padding: .1rem .55rem; font-size: .78rem; }
@media (max-width: 720px) {
  header { padding: 1rem .85rem .75rem; }
  main { padding: .85rem .75rem 2rem; }
  section { padding: .8rem; }
  code { word-break: break-word; }
}
</style>
</head>
<body>
<header>
  <h1>Draftmancer port (P04)</h1>
  <p>Clean-room Rust parity port. Single binary, SQLite, no Node runtime.</p>
</header>
<main>
  <section>
    <h2>Local draft server</h2>
    <p><span class="badge">offline</span> Rooms, draft logs, picks and WebSocket updates are served from this binary.</p>
    <p>API: <code>GET /healthz</code>, <code>POST /api/rooms</code>, <code>GET /api/rooms/{room}</code>, <code>GET /api/rooms/{room}/state</code>, <code>GET /api/rooms/{room}/log</code>, <code>GET /api/logs/{session}</code>, <code>WS /ws?room=...&amp;user=...</code>.</p>
  </section>
  <section>
    <h2>Quick start</h2>
    <ul>
      <li>Create a room with <code>POST /api/rooms</code>.</li>
      <li>Connect a draft client to <code>WS /ws?room=...&amp;user=...</code>.</li>
      <li>Inspect persisted logs with <code>GET /api/logs/{session}</code>.</li>
    </ul>
  </section>
</main>
</body>
</html>"#;

async fn http_ui() -> Response {
    (StatusCode::OK, [(header::CONTENT_TYPE, "text/html; charset=utf-8")], UI_HTML).into_response()
}

async fn http_ui_asset(Path(path): Path<String>) -> Response {
    let clean = format!("/{path}");
    if let Some((mime, bytes)) = port_ui::get(&clean) {
        return (StatusCode::OK, [(header::CONTENT_TYPE, mime.as_str())], bytes).into_response();
    }
    if path == "index.html" || path.is_empty() {
        return http_ui().await;
    }
    api_response(Err(ApiError::not_found(format!("Route not found: {clean}"))))
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    ws.on_upgrade(move |socket| handle_socket(socket, state, q))
}

async fn handle_socket(socket: WebSocket, state: AppState, q: HashMap<String, String>) {
    let (mut sender, mut receiver) = socket.split();
    let mut rx = state.tx.subscribe();
    let room = q.get("room").cloned();
    let user = q.get("user").cloned();
    let mut spectator = false;
    if let (Some(rid), Some(uid)) = (room.as_ref(), user.as_ref()) {
        if let Ok(Some(m)) = run_db(&state, |conn| Ok(member(conn, rid, uid)?)) {
            spectator = m.role == "spectator";
        }
    }
    let hello = json!({
        "type": "hello",
        "protocol": "p04-websocket-v1",
        "room": room,
        "user": user,
        "spectator": spectator,
        "note": "Draftmancer exact socket protocol is out of scope (row 29); live room events are broadcast here.",
    });
    if sender
        .send(Message::Text(hello.to_string().into()))
        .await
        .is_err()
    {
        return;
    }
    loop {
        tokio::select! {
            msg = rx.recv() => {
                match msg {
                    Ok(value) => {
                        if let Some(rid) = &room {
                            if value.get("type").and_then(Value::as_str) == Some("event")
                                && value.get("room").and_then(Value::as_str) != Some(rid.as_str())
                            {
                                continue;
                            }
                        }
                        if sender.send(Message::Text(value.to_string().into())).await.is_err() {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                }
            }
            incoming = receiver.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        let parsed: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
                        let action = parsed.get("action").and_then(Value::as_str).unwrap_or("");
                        if action == "ping" {
                            let pong = json!({"type": "pong", "room": room, "user": user});
                            if sender.send(Message::Text(pong.to_string().into())).await.is_err() {
                                break;
                            }
                        } else {
                            let err = json!({
                                "type": "error",
                                "code": "ws_action_unsupported",
                                "message": "Use the HTTP API for draft actions; exact Draftmancer WebSocket protocol is out of scope (row 29).",
                            });
                            if sender.send(Message::Text(err.to_string().into())).await.is_err() {
                                break;
                            }
                        }
                    }
                    Some(Ok(Message::Ping(p))) => {
                        if sender.send(Message::Pong(p)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Err(_)) => break,
                    _ => {}
                }
            }
        }
    }
}

fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(http_healthz))
        .route("/healthCheck", get(|| async { (StatusCode::OK, "ok") }))
        .route("/api/rooms", get(http_rooms).post(http_create_room))
        .route("/api/rooms/{room}", get(http_room_info))
        .route("/api/rooms/{room}/join", post(http_join))
        .route("/api/rooms/{room}/leave", post(http_leave))
        .route("/api/rooms/{room}/ready", post(http_ready))
        .route("/api/rooms/{room}/ready-check", post(http_ready_check))
        .route("/api/rooms/{room}/owner", post(http_owner))
        .route("/api/rooms/{room}/takeover", post(http_takeover))
        .route("/api/rooms/{room}/kick", post(http_kick))
        .route("/api/rooms/{room}/replace-disconnected", post(http_replace))
        .route("/api/rooms/{room}/disconnect", post(http_disconnect))
        .route("/api/rooms/{room}/sweep", post(http_sweep))
        .route("/api/rooms/{room}/reconnect", post(http_reconnect))
        .route("/api/rooms/{room}/options", post(http_options))
        .route("/api/rooms/{room}/seating", post(http_seating))
        .route("/api/rooms/{room}/randomize", post(http_randomize))
        .route("/api/rooms/{room}/custom-card-list", post(http_custom_list))
        .route("/api/rooms/{room}/import-cube", post(http_import_cube))
        .route("/api/rooms/{room}/start", post(http_start))
        .route("/api/rooms/{room}/pick", post(http_pick))
        .route("/api/rooms/{room}/action", post(http_action))
        .route("/api/rooms/{room}/pause", post(http_pause))
        .route("/api/rooms/{room}/resume", post(http_resume))
        .route("/api/rooms/{room}/state", get(http_state))
        .route("/api/rooms/{room}/stats", get(http_stats))
        .route("/api/rooms/{room}/suggest", get(http_suggest))
        .route("/api/rooms/{room}/deck", get(http_deck_export))
        .route("/api/rooms/{room}/decklist", post(http_set_decklist))
        .route("/api/rooms/{room}/log", get(http_log_export))
        .route("/api/rooms/{room}/log/retrieve", post(http_retrieve))
        .route("/api/logs", get(http_list_logs))
        .route("/api/logs/import", post(http_import_log))
        .route("/api/logs/convert-mtgo", post(http_convert_mtgo))
        .route("/api/logs/{session}", get(http_get_log))
        .route("/api/cards", get(http_cards))
        .route("/getDraftLog/{session}", get(http_upstream_log))
        .route("/api/getDraftLog/{session}", get(http_upstream_log))
        .route("/getUsers/{session}", get(http_get_users))
        .route("/getCollection/{session}", get(http_collection))
        .route("/getCollectionPlainText/{session}", get(http_collection_text))
        .route("/ws", get(ws_handler))
        .route("/", get(http_ui))
        .route("/{*path}", get(http_ui_asset))
        .with_state(state)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let data_dir = port_core::resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let conn = port_core::open_db(&data_dir, &[MIGRATION])?;
    seed(&conn, &data_dir)?;

    if let Some(import_path) = &cli.import {
        let raw = std::fs::read_to_string(import_path)?;
        let value = logs::import_log_raw(
            &conn,
            &raw,
            &format!("file:{}", import_path.display()),
        )
        .map_err(|e| anyhow::anyhow!("{}: {}", e.code, e.message))?;
        print_json(&value);
        if cli.command.is_none() {
            return Ok(());
        }
    }
    if let Some(export_path) = &cli.export {
        let bundle = logs::export_all_logs(&conn)?;
        std::fs::write(export_path, serde_json::to_string_pretty(&bundle)?)?;
        print_json(&json!({
            "exported": export_path.display().to_string(),
            "count": bundle.get("count").cloned().unwrap_or(json!(0)),
        }));
        if cli.command.is_none() {
            return Ok(());
        }
    }

    match cli.command {
        Some(Command::Serve { addr }) => {
            let (tx, _rx) = broadcast::channel(256);
            let state = AppState {
                db: Arc::new(Mutex::new(conn)),
                tx,
            };
            let app = build_router(state);
            let listener = TcpListener::bind(&addr)
                .await
                .map_err(|e| anyhow::anyhow!("bind {addr}: {e}"))?;
            println!("port-p04-draftmancer listening on http://{addr}");
            axum::serve(listener, app).await?;
        }
        Some(cmd) => {
            if let Err(err) = run_command(&conn, cmd, &data_dir) {
                eprintln!("error: {err}");
                std::process::exit(1);
            }
        }
        None => {
            println!("port-p04-draftmancer {} (clean-room Draftmancer port)", port_core::VERSION);
            println!("use --help for commands, or `serve --addr 127.0.0.1:18104`");
        }
    }
    Ok(())
}
