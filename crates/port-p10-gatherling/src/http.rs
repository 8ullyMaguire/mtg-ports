//! P10 — HTTP API, legacy page routes and embedded UI.

use crate::core::{self, EventSpec};
use crate::{PortErr, UiAssets, PORT_ID};
use axum::body::Bytes;
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use port_core::health_payload;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct AppState {
    pub db: Arc<Mutex<Connection>>,
    pub data_dir: PathBuf,
}

pub async fn serve(state: AppState, addr: &str) -> anyhow::Result<()> {
    let listener = tokio::net::TcpListener::bind(addr).await?;
    let bound = listener.local_addr()?;
    eprintln!("port-p10-gatherling listening on http://{bound}");
    axum::serve(listener, router(state)).await?;
    Ok(())
}

fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/api", get(api_entry).post(api_entry))
        .route("/api.php", get(api_entry).post(api_entry))
        .route("/api/players", get(http_players).post(http_players))
        .route("/api/players/{name}", get(http_player).post(http_player_update))
        .route("/api/series", get(http_series_list).post(http_series_create))
        .route("/api/series/{name}", get(http_series))
        .route("/api/series/{name}/standings", get(http_series_standings))
        .route("/api/events", get(http_events).post(http_event_create))
        .route("/api/events/{name}", get(http_event))
        .route("/api/events/{name}/register", get(http_event_get).post(http_event_register))
        .route("/api/events/{name}/remove", get(http_event_get).post(http_event_remove))
        .route("/api/events/{name}/drop", get(http_event_get).post(http_event_drop))
        .route("/api/events/{name}/start", get(http_event_get).post(http_event_start))
        .route("/api/events/{name}/pair", get(http_event_get).post(http_event_pair))
        .route("/api/events/{name}/report", get(http_event_get).post(http_event_report))
        .route("/api/events/{name}/standings", get(http_event_standings))
        .route("/api/events/{name}/matches", get(http_event_matches))
        .route("/api/events/{name}/rounds", get(http_event_rounds))
        .route("/api/events/{name}/export", get(http_event_export))
        .route("/api/events/{name}/invite", get(http_event_get).post(http_event_invite))
        .route("/api/events/{name}/invitations", get(http_event_invitations))
        .route("/api/events/{name}/timer", get(http_event_timer_get).post(http_event_timer_start))
        .route("/api/events/{name}/timer/pause", get(http_event_get).post(http_event_timer_pause))
        .route("/api/events/{name}/timer/resume", get(http_event_get).post(http_event_timer_resume))
        .route("/api/events/{name}/timer/stop", get(http_event_get).post(http_event_timer_stop))
        .route("/api/events/{name}/coverage", get(http_event_coverage_get).post(http_event_coverage_add))
        .route("/api/events/{name}/judge-calls", get(http_event_judge_list).post(http_event_judge_call))
        .route("/api/events/{name}/finalize", get(http_event_get).post(http_event_finalize))
        .route("/api/decks/{id}", get(http_deck))
        .route("/api/decks/{id}/validate", get(http_deck_validate))
        .route("/api/decks/{id}/download", get(http_deck_download))
        .route("/api/match/{id}/report", get(http_match_get).post(http_match_report))
        .route("/api/judge-calls", get(http_judge_calls))
        .route("/api/judge-calls/{id}/resolve", get(http_judge_call_get).post(http_judge_resolve))
        .route("/api/ratings", get(http_ratings))
        .route("/api/ratings/calc", post(http_ratings_calc))
        .route("/api/cards", get(http_cards).post(http_cards_import))
        .route("/api/stats", get(http_stats))
        .route("/api/decks", get(http_decks))
        // Legacy Gatherling PHP page routes.
        .route("/event.php", get(page_event_php))
        .route("/eventreport.php", get(page_eventreport_php))
        .route("/deck.php", get(page_deck_php))
        .route("/deckdl.php", get(page_deckdl_php))
        .route("/player.php", get(page_player_php))
        .route("/profile.php", get(page_profile_php))
        .route("/series.php", get(page_series_php))
        .route("/ratings.php", get(page_ratings_php))
        .route("/decksearch.php", get(page_decksearch_php))
        .route("/register.php", get(page_register_php))
        .route("/login.php", get(page_login_php))
        .route("/forgot.php", get(page_forgot_php))
        .route("/report.php", get(page_report_php))
        .route("/standings", get(page_standings_php))
        .route("/event/{name}", get(page_event))
        .route("/deck/{id}", get(page_deck))
        .route("/player/{name}", get(page_player))
        .route("/series/{name}", get(page_series))
        .route("/", get(ui_index))
        .route("/assets/{*path}", get(ui_asset))
        .fallback(fallback)
        .with_state(state)
}

fn respond(r: Result<Value, PortErr>) -> Response {
    match r {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

fn text_response(content: String, content_type: &str) -> Response {
    let mut resp = (StatusCode::OK, content).into_response();
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(content_type).unwrap_or(HeaderValue::from_static("text/plain; charset=utf-8")),
    );
    resp
}

fn bad_method() -> Response {
    (StatusCode::METHOD_NOT_ALLOWED, Json(json!({"error": "method_not_allowed"}))).into_response()
}

fn body_map(body: &Bytes) -> Result<Map<String, Value>, PortErr> {
    if body.is_empty() {
        return Ok(Map::new());
    }
    let v: Value = serde_json::from_slice(body).map_err(|e| PortErr::bad(format!("invalid json body: {e}")))?;
    match v {
        Value::Object(m) => Ok(m),
        _ => Err(PortErr::bad("json body must be an object")),
    }
}

fn param<'a>(m: &'a Map<String, Value>, q: &'a HashMap<String, String>, key: &str) -> Option<String> {
    if let Some(v) = m.get(key) {
        match v {
            Value::String(s) => return Some(s.clone()),
            Value::Null => return None,
            other => return Some(other.to_string()),
        }
    }
    q.get(key).cloned()
}

fn req_param(m: &Map<String, Value>, q: &HashMap<String, String>, key: &str) -> Result<String, PortErr> {
    param(m, q, key).filter(|s| !s.is_empty()).ok_or_else(|| PortErr::bad(format!("missing argument '{key}'")))
}

fn auth_from_headers(headers: &HeaderMap) -> Option<(String, String)> {
    let u = headers.get("x-username")?.to_str().ok()?.to_string();
    let k = headers.get("x-apikey")?.to_str().ok()?.to_string();
    Some((u, k))
}

async fn healthz(State(state): State<AppState>) -> Json<Value> {
    let conn = state.db.lock().unwrap();
    let events: i64 = conn.query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0)).unwrap_or(0);
    let players: i64 = conn.query_row("SELECT COUNT(*) FROM players", [], |r| r.get(0)).unwrap_or(0);
    let decks: i64 = conn.query_row("SELECT COUNT(*) FROM decks", [], |r| r.get(0)).unwrap_or(0);
    let cards: i64 = conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0)).unwrap_or(0);
    Json(health_payload(
        PORT_ID,
        json!({
            "events": events,
            "players": players,
            "decks": decks,
            "cards": cards,
            "formats": conn.query_row("SELECT COUNT(*) FROM formats", [], |r| r.get::<_, i64>(0)).unwrap_or(0),
            "ui_assets": UiAssets::iter().count(),
            "shared_ui_assets": port_ui::asset_count(),
            "api": "/api",
            "legacy_api": "/api.php"
        }),
    ))
}

// ---------------------------------------------------------------------------
// api.php action endpoint
// ---------------------------------------------------------------------------

async fn api_entry(
    State(state): State<AppState>,
    method: Method,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    let mut params = q.clone();
    if method == Method::POST {
        match body_map(&body) {
            Ok(m) => {
                for (k, v) in m {
                    params.insert(k, match v {
                        Value::String(s) => s,
                        other => other.to_string(),
                    });
                }
            }
            Err(e) => return e.into_response(),
        }
    }
    let action = params.get("action").cloned().unwrap_or_default();
    let mut map = Map::new();
    for (k, v) in params {
        map.insert(k, Value::String(v));
    }
    let conn = state.db.lock().unwrap();
    let auth = auth_from_headers(&headers).or_else(|| {
        let u = map.get("username").and_then(|v| v.as_str()).map(|s| s.to_string());
        let k = map.get("apikey").and_then(|v| v.as_str()).map(|s| s.to_string());
        match (u, k) {
            (Some(u), Some(k)) => Some((u, k)),
            _ => None,
        }
    });
    respond(core::api_action(&conn, &state.data_dir, &action, &map, auth))
}

// ---------------------------------------------------------------------------
// REST handlers
// ---------------------------------------------------------------------------

async fn http_players(State(state): State<AppState>, method: Method, body: Bytes) -> Response {
    let conn = state.db.lock().unwrap();
    match method {
        Method::GET => respond(core::players_list(&conn)),
        Method::POST => {
            let m = match body_map(&body) { Ok(m) => m, Err(e) => return e.into_response() };
            let q = HashMap::new();
            let r = (|| {
                let name = req_param(&m, &q, "name")?;
                core::player_register(
                    &conn,
                    &name,
                    param(&m, &q, "password").as_deref().unwrap_or(""),
                    param(&m, &q, "email").as_deref(),
                    param(&m, &q, "email_public").map(|s| s == "true" || s == "1").unwrap_or(false),
                    param(&m, &q, "timezone").and_then(|s| s.parse().ok()).unwrap_or(0.0),
                    param(&m, &q, "discord_id").as_deref(),
                    param(&m, &q, "discord_handle").as_deref(),
                    param(&m, &q, "mtgo").as_deref(),
                    param(&m, &q, "mtga").as_deref(),
                    param(&m, &q, "super").map(|s| s == "true" || s == "1").unwrap_or(false),
                )
            })();
            respond(r)
        }
        _ => bad_method(),
    }
}

async fn http_player(State(state): State<AppState>, AxPath(name): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    respond(core::player_json(&conn, &name, None))
}

async fn http_player_update(State(state): State<AppState>, AxPath(name): AxPath<String>, body: Bytes) -> Response {
    let conn = state.db.lock().unwrap();
    let m = match body_map(&body) { Ok(m) => m, Err(e) => return e.into_response() };
    let q = HashMap::new();
    let r = core::player_update(
        &conn,
        &name,
        param(&m, &q, "email").as_deref(),
        param(&m, &q, "email_public").map(|s| s == "true" || s == "1"),
        param(&m, &q, "timezone").and_then(|s| s.parse().ok()),
        param(&m, &q, "discord_id").as_deref(),
        param(&m, &q, "discord_handle").as_deref(),
        param(&m, &q, "mtgo").as_deref(),
        param(&m, &q, "mtga").as_deref(),
        param(&m, &q, "verified").map(|s| s == "true" || s == "1"),
        param(&m, &q, "super").map(|s| s == "true" || s == "1"),
    );
    respond(r)
}

async fn http_series_list(State(state): State<AppState>) -> Response {
    let conn = state.db.lock().unwrap();
    respond(core::series_list(&conn))
}

async fn http_series_create(State(state): State<AppState>, body: Bytes) -> Response {
    let conn = state.db.lock().unwrap();
    let m = match body_map(&body) { Ok(m) => m, Err(e) => return e.into_response() };
    let q = HashMap::new();
    let r = (|| {
        let name = req_param(&m, &q, "name")?;
        let active = param(&m, &q, "active").map(|s| s != "false" && s != "0").unwrap_or(true);
        let day = param(&m, &q, "day").unwrap_or_else(|| "Monday".into());
        core::series_create(
            &conn,
            &name,
            active,
            &day,
            param(&m, &q, "format").as_deref(),
            param(&m, &q, "master_link").as_deref(),
            param(&m, &q, "organizer").as_deref(),
            param(&m, &q, "mtgo_room").as_deref().unwrap_or(""),
        )
    })();
    respond(r)
}

async fn http_series(State(state): State<AppState>, AxPath(name): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    respond(core::repr_series(&conn, &name))
}

async fn http_series_standings(
    State(state): State<AppState>,
    AxPath(name): AxPath<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let season = q.get("season").and_then(|s| s.parse().ok()).unwrap_or(0);
    respond(core::series_season_standings(&conn, &name, season))
}

async fn http_events(State(state): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Response {
    let conn = state.db.lock().unwrap();
    respond(core::event_list(
        &conn,
        q.get("series").map(|s| s.as_str()),
        q.get("format").map(|s| s.as_str()),
        q.get("season").and_then(|s| s.parse().ok()),
    ))
}

async fn http_event_create(State(state): State<AppState>, headers: HeaderMap, body: Bytes) -> Response {
    let conn = state.db.lock().unwrap();
    let m = match body_map(&body) { Ok(m) => m, Err(e) => return e.into_response() };
    let q = HashMap::new();
    let r = (|| {
        let actor = auth_from_headers(&headers)
            .and_then(|(u, k)| core::auth_check(&conn, &u, &k).ok().flatten())
            .ok_or_else(|| PortErr::unauthorized("Auth not provided or Invalid API Key"))?;
        let series = req_param(&m, &q, "series")?;
        if !core::player_is_super(&conn, &actor)? && !core::series_is_organizer(&conn, &series, &actor)? {
            return Err(PortErr::unauthorized("Unauthorized"));
        }
        let host = param(&m, &q, "host").unwrap_or_else(|| actor.clone());
        let spec = EventSpec {
            name: param(&m, &q, "name").unwrap_or_default(),
            series,
            season: param(&m, &q, "season").and_then(|s| s.parse().ok()).unwrap_or(0),
            number: param(&m, &q, "number").and_then(|s| s.parse().ok()).unwrap_or(0),
            format: req_param(&m, &q, "format")?,
            host,
            cohost: param(&m, &q, "cohost"),
            start: param(&m, &q, "start"),
            mainrounds: param(&m, &q, "mainrounds").and_then(|s| s.parse().ok()).unwrap_or(0),
            mainstruct: param(&m, &q, "mainstruct").unwrap_or_else(|| "Swiss".into()),
            finalrounds: param(&m, &q, "finalrounds").and_then(|s| s.parse().ok()).unwrap_or(0),
            finalstruct: param(&m, &q, "finalstruct").unwrap_or_else(|| "Single Elimination".into()),
            kvalue: param(&m, &q, "kvalue").and_then(|s| s.parse().ok()).unwrap_or(16),
            client: param(&m, &q, "client").and_then(|s| s.parse().ok()).unwrap_or(1),
            threadurl: param(&m, &q, "threadurl").unwrap_or_default(),
            metaurl: param(&m, &q, "metaurl").unwrap_or_default(),
            reporturl: param(&m, &q, "reporturl").unwrap_or_default(),
            prereg_allowed: param(&m, &q, "prereg_allowed").and_then(|s| s.parse().ok()).unwrap_or(0),
            player_reportable: param(&m, &q, "player_reportable").and_then(|s| s.parse().ok()).unwrap_or(0),
            player_reported_draws: param(&m, &q, "player_reported_draws").and_then(|s| s.parse().ok()).unwrap_or(0),
            player_editdecks: param(&m, &q, "player_editdecks").and_then(|s| s.parse().ok()).unwrap_or(1),
            prereg_cap: param(&m, &q, "prereg_cap").and_then(|s| s.parse().ok()).unwrap_or(0),
            private_decks: param(&m, &q, "private_decks").and_then(|s| s.parse().ok()).unwrap_or(1),
            private_finals: param(&m, &q, "private_finals").and_then(|s| s.parse().ok()).unwrap_or(1),
            late_entry_limit: param(&m, &q, "late_entry_limit").and_then(|s| s.parse().ok()).unwrap_or(0),
            private: param(&m, &q, "private").and_then(|s| s.parse().ok()).unwrap_or(0),
        };
        core::event_create(&conn, &spec)
    })();
    respond(r)
}

async fn http_event(State(state): State<AppState>, AxPath(name): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    respond(core::repr_event(&conn, &name))
}

async fn http_event_get(State(state): State<AppState>, AxPath(name): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    respond(core::repr_event(&conn, &name))
}

async fn http_event_register(State(state): State<AppState>, AxPath(name): AxPath<String>, body: Bytes) -> Response {
    let conn = state.db.lock().unwrap();
    let m = match body_map(&body) { Ok(m) => m, Err(e) => return e.into_response() };
    let q = HashMap::new();
    let r = (|| {
        let player = req_param(&m, &q, "player")?;
        let decklist = param(&m, &q, "decklist");
        let sideboard = param(&m, &q, "sideboard");
        core::event_add_player(
            &conn,
            &name,
            &player,
            decklist.as_deref(),
            sideboard.as_deref(),
            param(&m, &q, "archetype").as_deref(),
            param(&m, &q, "deck_name").as_deref(),
        )
    })();
    respond(r)
}

async fn http_event_remove(State(state): State<AppState>, AxPath(name): AxPath<String>, body: Bytes) -> Response {
    let conn = state.db.lock().unwrap();
    let m = match body_map(&body) { Ok(m) => m, Err(e) => return e.into_response() };
    let q = HashMap::new();
    let r = (|| {
        let player = req_param(&m, &q, "player")?;
        core::event_remove_player(&conn, &name, &player)
    })();
    respond(r)
}

async fn http_event_drop(State(state): State<AppState>, AxPath(name): AxPath<String>, body: Bytes) -> Response {
    let conn = state.db.lock().unwrap();
    let m = match body_map(&body) { Ok(m) => m, Err(e) => return e.into_response() };
    let q = HashMap::new();
    let r = (|| {
        let player = req_param(&m, &q, "player")?;
        core::event_drop_player(&conn, &name, &player, param(&m, &q, "round").and_then(|s| s.parse().ok()))
    })();
    respond(r)
}

async fn http_event_start(State(state): State<AppState>, AxPath(name): AxPath<String>, body: Bytes) -> Response {
    let conn = state.db.lock().unwrap();
    let m = match body_map(&body) { Ok(m) => m, Err(e) => return e.into_response() };
    let q = HashMap::new();
    let precheck = param(&m, &q, "precheck").map(|s| s != "false" && s != "0").unwrap_or(true);
    respond(core::event_start(&conn, &name, precheck))
}

async fn http_event_pair(State(state): State<AppState>, AxPath(name): AxPath<String>, body: Bytes) -> Response {
    let conn = state.db.lock().unwrap();
    let m = match body_map(&body) { Ok(m) => m, Err(e) => return e.into_response() };
    let q = HashMap::new();
    let r = (|| {
        if let (Some(a), Some(b), Some(round)) = (
            param(&m, &q, "player_a"),
            param(&m, &q, "player_b"),
            param(&m, &q, "round").and_then(|s| s.parse::<i64>().ok()),
        ) {
            core::add_pairing(&conn, &name, round, &a, &b, &param(&m, &q, "result").unwrap_or_else(|| "P".into()))
        } else {
            core::pair_next_round(&conn, &name)
        }
    })();
    respond(r)
}

async fn http_event_report(State(state): State<AppState>, AxPath(name): AxPath<String>, body: Bytes) -> Response {
    let conn = state.db.lock().unwrap();
    let m = match body_map(&body) { Ok(m) => m, Err(e) => return e.into_response() };
    let q = HashMap::new();
    let r = (|| {
        let _ = core::event_canonical(&conn, &name)?;
        let match_id = req_param(&m, &q, "match_id")?.parse::<i64>().map_err(|_| PortErr::bad("invalid match_id"))?;
        let player = req_param(&m, &q, "player")?;
        let result = param(&m, &q, "result").or_else(|| param(&m, &q, "report")).unwrap_or_default();
        core::match_report(&conn, match_id, &player, &result)
    })();
    respond(r)
}

async fn http_event_standings(
    State(state): State<AppState>,
    AxPath(name): AxPath<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let recalc = q.get("recalculate").map(|s| s == "1" || s == "true").unwrap_or(false);
    respond(core::event_standings(&conn, &name, recalc))
}

async fn http_event_matches(State(state): State<AppState>, AxPath(name): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    let r = (|| {
        let canonical = core::event_canonical(&conn, &name)?;
        Ok(json!({"event": canonical, "matches": core::get_matches(&conn, &canonical)?}))
    })();
    respond(r)
}

async fn http_event_rounds(State(state): State<AppState>, AxPath(name): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    respond(core::rounds_summary(&conn, &name))
}

async fn http_event_export(
    State(state): State<AppState>,
    AxPath(name): AxPath<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let kind = q.get("kind").map(|s| s.as_str()).unwrap_or("event");
    let format = q.get("format").map(|s| s.as_str()).unwrap_or("json");
    respond(core::export_event(&conn, &name, kind, format))
}

async fn http_event_invite(State(state): State<AppState>, AxPath(name): AxPath<String>, body: Bytes) -> Response {
    let conn = state.db.lock().unwrap();
    let m = match body_map(&body) { Ok(m) => m, Err(e) => return e.into_response() };
    let q = HashMap::new();
    let r = (|| {
        let player = req_param(&m, &q, "player")?;
        let msg = param(&m, &q, "message").unwrap_or_default();
        core::invite_queue(&conn, &state.data_dir, &name, &player, &msg)
    })();
    respond(r)
}

async fn http_event_invitations(State(state): State<AppState>, AxPath(name): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    respond(core::invitations_list(&conn, &name))
}

async fn http_event_timer_get(State(state): State<AppState>, AxPath(name): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    respond(core::timer_status(&conn, &name))
}

async fn http_event_timer_start(State(state): State<AppState>, AxPath(name): AxPath<String>, body: Bytes) -> Response {
    let conn = state.db.lock().unwrap();
    let m = match body_map(&body) { Ok(m) => m, Err(e) => return e.into_response() };
    let q = HashMap::new();
    let r = (|| {
        let round = param(&m, &q, "round").and_then(|s| s.parse().ok()).unwrap_or(1);
        let minutes = param(&m, &q, "minutes").and_then(|s| s.parse().ok()).unwrap_or(50);
        core::timer_start(&conn, &name, round, minutes)
    })();
    respond(r)
}

async fn http_event_timer_pause(State(state): State<AppState>, AxPath(name): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    respond(core::timer_pause(&conn, &name))
}

async fn http_event_timer_resume(State(state): State<AppState>, AxPath(name): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    respond(core::timer_resume(&conn, &name))
}

async fn http_event_timer_stop(State(state): State<AppState>, AxPath(name): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    respond(core::timer_stop(&conn, &name))
}

async fn http_event_coverage_get(State(state): State<AppState>, AxPath(name): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    respond(core::coverage_list(&conn, &name))
}

async fn http_event_coverage_add(State(state): State<AppState>, AxPath(name): AxPath<String>, body: Bytes) -> Response {
    let conn = state.db.lock().unwrap();
    let m = match body_map(&body) { Ok(m) => m, Err(e) => return e.into_response() };
    let q = HashMap::new();
    let r = (|| {
        let note = req_param(&m, &q, "note")?;
        let kind = param(&m, &q, "kind").unwrap_or_else(|| "note".into());
        core::coverage_add(&conn, &name, &kind, param(&m, &q, "player").as_deref(), &note)
    })();
    respond(r)
}

async fn http_event_judge_list(
    State(state): State<AppState>,
    AxPath(name): AxPath<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let conn = state.db.lock().unwrap();
    respond(core::judge_calls_list(&conn, Some(&name), q.get("status").map(|s| s.as_str())))
}

async fn http_event_judge_call(State(state): State<AppState>, AxPath(name): AxPath<String>, body: Bytes) -> Response {
    let conn = state.db.lock().unwrap();
    let m = match body_map(&body) { Ok(m) => m, Err(e) => return e.into_response() };
    let q = HashMap::new();
    let r = (|| {
        let reason = req_param(&m, &q, "reason")?;
        let round = param(&m, &q, "round").and_then(|s| s.parse().ok()).unwrap_or(0);
        let match_id = param(&m, &q, "match_id").and_then(|s| s.parse().ok());
        core::judge_call_create(
            &conn,
            &name,
            round,
            match_id,
            param(&m, &q, "table").as_deref(),
            param(&m, &q, "player").as_deref(),
            &reason,
        )
    })();
    respond(r)
}

async fn http_event_finalize(State(state): State<AppState>, AxPath(name): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    respond(core::event_finalize(&conn, &name))
}

async fn http_deck(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    let conn = state.db.lock().unwrap();
    respond(core::repr_deck(&conn, id))
}

async fn http_deck_validate(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    let conn = state.db.lock().unwrap();
    let r = core::repr_deck(&conn, id).map(|d| json!({
        "id": d.get("id"),
        "valid": d.get("valid"),
        "errors": d.get("errors"),
        "maindeck_count": d.get("maindeck_count"),
        "sideboard_count": d.get("sideboard_count")
    }));
    respond(r)
}

fn deck_download_text(conn: &Connection, id: i64) -> Result<(String, String), PortErr> {
    let d = core::repr_deck(conn, id)?;
    if d["found"].as_i64().unwrap_or(0) == 0 {
        return Err(PortErr::not_found("Deck not found"));
    }
    let name = d["name"].as_str().unwrap_or("deck").replace(' ', "_");
    let mut out = String::new();
    if let Some(main) = d["maindeck"].as_object() {
        for (card, qty) in main {
            out.push_str(&format!("{} {}\n", qty, card));
        }
    }
    if let Some(side) = d["sideboard"].as_object() {
        if !side.is_empty() {
            out.push_str("\nSideboard\n");
            for (card, qty) in side {
                out.push_str(&format!("{} {}\n", qty, card));
            }
        }
    }
    Ok((format!("{name}.txt"), out))
}

async fn http_deck_download(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    let conn = state.db.lock().unwrap();
    match deck_download_text(&conn, id) {
        Ok((filename, content)) => {
            let mut resp = text_response(content, "text/plain; charset=utf-8");
            if let Ok(hv) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")) {
                resp.headers_mut().insert(header::CONTENT_DISPOSITION, hv);
            }
            resp
        }
        Err(e) => e.into_response(),
    }
}

async fn http_match_get(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    let conn = state.db.lock().unwrap();
    let r = (|| {
        let ev: Option<String> = conn
            .query_row(
                "SELECT e.name FROM matches m JOIN subevents s ON s.id=m.subevent JOIN events e ON e.name=s.parent WHERE m.id=?1",
                rusqlite::params![id],
                |r| r.get(0),
            )
            .ok();
        let Some(ev) = ev else { return Err(PortErr::not_found(format!("Match {id} not found"))) };
        let matches = core::get_matches(&conn, &ev)?;
        let m = matches.into_iter().find(|m| m["id"].as_i64() == Some(id)).ok_or_else(|| PortErr::not_found(format!("Match {id} not found")))?;
        Ok(json!({"event": ev, "match": m}))
    })();
    respond(r)
}

async fn http_match_report(State(state): State<AppState>, AxPath(id): AxPath<i64>, body: Bytes) -> Response {
    let conn = state.db.lock().unwrap();
    let m = match body_map(&body) { Ok(m) => m, Err(e) => return e.into_response() };
    let q = HashMap::new();
    let r = (|| {
        let player = req_param(&m, &q, "player")?;
        let result = param(&m, &q, "result").or_else(|| param(&m, &q, "report")).unwrap_or_default();
        core::match_report(&conn, id, &player, &result)
    })();
    respond(r)
}

async fn http_judge_calls(State(state): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Response {
    let conn = state.db.lock().unwrap();
    respond(core::judge_calls_list(&conn, q.get("event").map(|s| s.as_str()), q.get("status").map(|s| s.as_str())))
}

async fn http_judge_call_get(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    let conn = state.db.lock().unwrap();
    respond(core::judge_call_get(&conn, id))
}

async fn http_judge_resolve(State(state): State<AppState>, AxPath(id): AxPath<i64>, body: Bytes) -> Response {
    let conn = state.db.lock().unwrap();
    let m = match body_map(&body) { Ok(m) => m, Err(e) => return e.into_response() };
    let q = HashMap::new();
    let r = (|| {
        let resolution = req_param(&m, &q, "resolution")?;
        core::judge_call_resolve(&conn, id, &resolution)
    })();
    respond(r)
}

async fn http_ratings(State(state): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Response {
    let conn = state.db.lock().unwrap();
    let r = core::ratings_rows(
        &conn,
        q.get("player").map(|s| s.as_str()),
        q.get("event").map(|s| s.as_str()),
        q.get("format").map(|s| s.as_str()),
    )
    .map(|rows| json!({"ratings": rows}));
    respond(r)
}

async fn http_ratings_calc(State(state): State<AppState>, body: Bytes) -> Response {
    let conn = state.db.lock().unwrap();
    let m = match body_map(&body) { Ok(m) => m, Err(e) => return e.into_response() };
    let q = HashMap::new();
    let r = match param(&m, &q, "event") {
        Some(ev) => core::calc_event_ratings(&conn, &ev),
        None => core::calc_all_ratings(&conn),
    };
    respond(r)
}

async fn http_cards(State(state): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Response {
    let conn = state.db.lock().unwrap();
    let r = (|| {
        let sql = if q.get("q").map(|s| !s.is_empty()).unwrap_or(false) {
            "SELECT name, type_line, rarity, set_code FROM cards WHERE lower(name) LIKE '%' || lower(?1) || '%' ORDER BY lower(name)"
        } else {
            "SELECT name, type_line, rarity, set_code FROM cards WHERE ?1 = '' OR 1=1 ORDER BY lower(name)"
        };
        let pattern = q.get("q").cloned().unwrap_or_default();
        let mut stmt = conn.prepare(sql)?;
        let cards: Vec<Value> = stmt
            .query_map(rusqlite::params![pattern], |r| {
                Ok(json!({
                    "name": r.get::<_, String>(0)?,
                    "type_line": r.get::<_, String>(1)?,
                    "rarity": r.get::<_, Option<String>>(2)?,
                    "set": r.get::<_, Option<String>>(3)?
                }))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(json!({"total_cards": cards.len(), "cards": cards}))
    })();
    respond(r)
}

async fn http_cards_import(State(state): State<AppState>, body: Bytes) -> Response {
    let conn = state.db.lock().unwrap();
    let m = match body_map(&body) { Ok(m) => m, Err(e) => return e.into_response() };
    let q = HashMap::new();
    let r = (|| {
        let path = req_param(&m, &q, "path")?;
        core::import_cards(&conn, &state.data_dir, std::path::Path::new(&path))
    })();
    respond(r)
}

// ---------------------------------------------------------------------------
// Embedded UI and pages
// ---------------------------------------------------------------------------

async fn ui_index() -> Response {
    let html = UiAssets::get_asset("index.html")
        .map(|(_, b)| String::from_utf8_lossy(&b).to_string())
        .unwrap_or_else(|| "<h1>Gatherling port (P10)</h1>".to_string());
    Html(html).into_response()
}

async fn ui_asset(AxPath(path): AxPath<String>) -> Response {
    match UiAssets::get_asset(&path) {
        Some((mime, bytes)) => {
            let mut resp = (StatusCode::OK, bytes).into_response();
            resp.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_str(&mime).unwrap_or(HeaderValue::from_static("application/octet-stream")));
            resp
        }
        None => (StatusCode::NOT_FOUND, Json(json!({"error": "not_found"}))).into_response(),
    }
}

async fn fallback(method: Method, uri: axum::http::Uri) -> Response {
    let path = uri.path();
    if path.starts_with("/api") {
        (StatusCode::NOT_FOUND, Json(json!({"error": "not_found", "path": path, "method": method.to_string()}))).into_response()
    } else {
        (StatusCode::NOT_FOUND, Html(format!("<!doctype html><h1>404 not found</h1><p>No route for {path}</p>"))).into_response()
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn format_date(raw: &str) -> String {
    const MONTHS: [&str; 12] = [
        "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December",
    ];
    let date_part = raw.split(|c| c == ' ' || c == 'T').next().unwrap_or("");
    let parts: Vec<&str> = date_part.split('-').collect();
    if parts.len() == 3 {
        let y: i32 = parts[0].parse().unwrap_or(0);
        let m: usize = parts[1].parse().unwrap_or(0);
        let d: u32 = parts[2].parse().unwrap_or(0);
        if y > 0 && (1..=12).contains(&m) {
            return format!("{d} {} {y}", MONTHS[m - 1]);
        }
    }
    if raw.is_empty() { "TBD".to_string() } else { raw.to_string() }
}

fn format_time(raw: &str) -> String {
    let parts: Vec<&str> = raw.trim().split(':').collect();
    if parts.len() >= 2 {
        if let (Ok(h), Ok(m)) = (parts[0].parse::<u32>(), parts[1].parse::<u32>()) {
            if h < 24 && m < 60 {
                let h12 = ((h + 11) % 12) + 1;
                let ampm = if h >= 12 { "pm" } else { "am" };
                return format!("{h12}:{m:02}{ampm}");
            }
        }
    }
    raw.to_string()
}

fn tz_label(t: f64) -> String {
    let sign = if t < 0.0 { "-" } else { "+" };
    let abs = t.abs();
    let h = abs.floor() as i64;
    let m = ((abs - abs.floor()) * 60.0).round() as i64;
    if m == 0 { format!("UTC {sign}{h}") } else { format!("UTC {sign}{h}:{m:02}") }
}

fn tz_options(selected: f64) -> String {
    const ZONES: [(f64, &str); 23] = [
        (-12.0, "[UTC - 12] Baker Island Time"),
        (-11.0, "[UTC - 11] Samoa Standard Time"),
        (-10.0, "[UTC - 10] Hawaii-Aleutian Time"),
        (-9.0, "[UTC - 9] Alaska Standard Time"),
        (-8.0, "[UTC - 8] Pacific Standard Time"),
        (-7.0, "[UTC - 7] Mountain Standard Time"),
        (-6.0, "[UTC - 6] Central Standard Time"),
        (-5.0, "[UTC - 5] Eastern Standard Time"),
        (-4.0, "[UTC - 4] Atlantic Standard Time"),
        (-3.0, "[UTC - 3] Argentina Time"),
        (-2.0, "[UTC - 2] South Georgia Time"),
        (-1.0, "[UTC - 1] Azores Time"),
        (0.0, "[UTC] Western European Time, Greenwich Mean Time"),
        (1.0, "[UTC + 1] Central European Time, West African Time"),
        (2.0, "[UTC + 2] Eastern European Time"),
        (3.0, "[UTC + 3] Moscow Standard Time"),
        (4.0, "[UTC + 4] Gulf Standard Time"),
        (5.0, "[UTC + 5] Pakistan Standard Time"),
        (5.5, "[UTC + 5:30] India Standard Time"),
        (7.0, "[UTC + 7] Indochina Time"),
        (8.0, "[UTC + 8] China Standard Time"),
        (9.0, "[UTC + 9] Japan Standard Time"),
        (10.0, "[UTC + 10] Australian Eastern Standard Time"),
    ];
    let mut out = String::new();
    for (v, label) in ZONES {
        let sel = if (v - selected).abs() < 0.01 { " selected" } else { "" };
        out.push_str(&format!("<option value=\"{v}\"{sel}>{}</option>", esc(label)));
    }
    out
}

fn nav_html(active: &str) -> String {
    let item = |key: &str, href: &str, label: &str| -> String {
        let cur = if key == active { " aria-current=\"page\"" } else { "" };
        format!("<a class=\"nav-btn\" href=\"{href}\"{cur}>{label}</a>")
    };
    format!(
        "<nav class=\"site-nav\" aria-label=\"Site\"><div class=\"nav-row\">{}{}{}{}{}</div><div class=\"nav-row\">{}{}{}{}{}</div></nav>",
        item("home", "/", "Home"),
        item("events", "/series.php", "Events"),
        item("ratings", "/ratings.php", "Ratings"),
        item("metagame", "/eventreport.php", "Metagame"),
        item("decksearch", "/decksearch.php", "Deck Search"),
        item("profile", "/profile.php", "Profile"),
        item("playercp", "/player.php", "Player CP"),
        item("register", "/register.php", "Register"),
        item("login", "/login.php", "Login"),
        item("tools", "/#tools", "Local Tools")
    )
}

fn page_shell(title: &str, active: &str, body: &str) -> Response {
    let html = format!(
        "<!doctype html>\n<html lang=\"en\">\n<head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>Gatherling | {}</title><link rel=\"stylesheet\" href=\"/assets/site.css\"></head>\n<body>\n\
         <header class=\"site-header wrap\"><div class=\"banner\">\
         <svg class=\"banner-emblem\" viewBox=\"0 0 64 64\" aria-hidden=\"true\" focusable=\"false\">\
         <path d=\"M33 3c7 11 18 17 18 32 0 13-9 24-22 24S7 48 7 35c0-9 6-15 10-20 1 7 4 10 9 12-2-9 2-17 7-24z\" fill=\"#d95f28\"/>\
         <path d=\"M34 23c4 6 9 10 9 17 0 8-4 13-12 13s-12-5-12-13c0-5 3-9 6-12 1 5 2 7 5 8-1-5 1-10 4-13z\" fill=\"#ffbe5c\"/>\
         </svg><div class=\"banner-text\"><a class=\"brand\" href=\"/\">Gatherling</a>\
         <p class=\"banner-sub\"><span class=\"banner-port\">P10 Gatherling local port</span> · clean-room Rust tournament runner</p></div></div>{}</header>\n\
         <main class=\"wrap\"><div class=\"panel page-title-panel\"><div class=\"panel-head\"><h1>{}</h1></div></div>{}</main>\n\
         <footer class=\"wrap site-footer\"><p>Gatherling local port · clean-room P10 · version 0.1.0 · <a href=\"/api\">API</a> · <a href=\"/healthz\">health</a></p></footer>\n\
         </body></html>",
        esc(title),
        nav_html(active),
        esc(title),
        body
    );
    Html(html).into_response()
}

fn match_record(conn: &Connection, event: &str, player: &str) -> Result<(i64, i64, i64), PortErr> {
    let row = conn.query_row(
        "SELECT COALESCE(SUM(CASE WHEN (lower(m.playera)=lower(?2) AND m.result='A') OR (lower(m.playerb)=lower(?2) AND m.result='B') THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN (lower(m.playera)=lower(?2) AND m.result='B') OR (lower(m.playerb)=lower(?2) AND m.result='A') THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN m.result='D' THEN 1 ELSE 0 END), 0)
           FROM matches m JOIN subevents s ON s.id=m.subevent
          WHERE s.parent=?1 AND (lower(m.playera)=lower(?2) OR lower(m.playerb)=lower(?2))
            AND m.result IN ('A','B','D')",
        rusqlite::params![event, player],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)),
    )?;
    Ok(row)
}

fn record_text(w: i64, l: i64, d: i64) -> String {
    if d > 0 { format!("{w}-{l}-{d}") } else { format!("{w}-{l}") }
}

fn event_page_body(conn: &Connection, ev: &Value) -> Result<String, PortErr> {
    let name = ev["name"].as_str().unwrap_or("");
    let series = ev["series"].as_str().unwrap_or("");
    let format = ev["format"].as_str().unwrap_or("");
    let host = ev["host"].as_str().unwrap_or("");
    let cohost = ev["cohost"].as_str().unwrap_or("");
    let main_rounds = ev["mainrounds"].as_i64().unwrap_or(0);
    let main_struct = ev["mainstruct"].as_str().unwrap_or("Swiss");
    let final_rounds = ev["finalrounds"].as_i64().unwrap_or(0);
    let final_struct = ev["finalstruct"].as_str().unwrap_or("Single Elimination");
    let finalized = ev["finalized"].as_i64() == Some(1);
    let entries = ev["entries"].as_array().cloned().unwrap_or_default();
    let n_players = entries.len();
    let n_decks: i64 = match ev["decks"].as_array() {
        Some(a) if !a.is_empty() => a.iter().filter(|d| d["found"].as_i64() == Some(1)).count() as i64,
        _ => conn
            .query_row(
                "SELECT COUNT(*) FROM entries en JOIN events e ON e.id=en.event_id
                  WHERE e.name=?1 AND en.deck_id IS NOT NULL",
                rusqlite::params![name],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0),
    };
    let meta = core::event_metagame(conn, name)?;
    let finalists = ev["finalists"].as_array().cloned().unwrap_or_default();
    let mut deck_names: HashMap<i64, String> = HashMap::new();
    if let Some(ds) = ev["decks"].as_array() {
        for d in ds {
            if let Some(id) = d["id"].as_i64() {
                deck_names.insert(id, d["name"].as_str().unwrap_or("").to_string());
            }
        }
    }
    let mut records: HashMap<String, (i64, i64, i64)> = HashMap::new();
    if let Some(bd) = meta["breakdown"].as_array() {
        for group in bd {
            if let Some(ps) = group["players"].as_array() {
                for p in ps {
                    let pl = p["player"].as_str().unwrap_or("").to_lowercase();
                    records.insert(
                        pl,
                        (
                            p["wins"].as_i64().unwrap_or(0),
                            p["losses"].as_i64().unwrap_or(0),
                            p["draws"].as_i64().unwrap_or(0),
                        ),
                    );
                }
            }
        }
    }
    let status = if finalized {
        "Finalized".to_string()
    } else if ev["active"].as_i64() == Some(1) {
        format!("Active · Round {} of {}", ev["current_round"].as_i64().unwrap_or(1).max(1), main_rounds)
    } else {
        "Not started".to_string()
    };
    let mut body = String::new();
    body.push_str(&format!(
        "<div class=\"panel\"><div class=\"panel-body event-summary\"><div>\
         <h2><a href=\"/eventreport.php?event={ename}\">{name}</a></h2>\
         <p class=\"meta-line\">{date}</p>\
         <p>{fmt} · {n_players} Players</p>\
         <p>{n_decks} Decks</p>\
         <p>{main_rounds} rounds {main_struct}</p>{final_line}\
         <p>Hosted by <a href=\"/profile.php?player={henc}\">{host}</a>{cohost_line}</p>\
         <p><a href=\"/series.php?series={senc}\">Season Leaderboard</a> · <span class=\"meta-line\">{status}</span></p>\
         </div><div class=\"event-links\"><p><a href=\"/event.php?name={ename}\">Event</a> · <a href=\"/api/events/{name}\">JSON</a></p>\
         <p><a href=\"/api/events/{name}/standings\">Standings JSON</a></p>\
         <p><a href=\"/api/events/{name}/export?kind=standings&format=csv\">Standings CSV</a></p></div></div></div>",
        ename = enc(name),
        name = esc(name),
        date = esc(&format_date(ev["start"].as_str().unwrap_or(""))),
        fmt = esc(format),
        n_players = n_players,
        n_decks = n_decks,
        main_rounds = main_rounds,
        main_struct = esc(main_struct),
        final_line = if final_rounds > 0 {
            format!("<p>{final_rounds} rounds {} playoff</p>", esc(final_struct))
        } else {
            String::new()
        },
        henc = enc(host),
        host = esc(host),
        cohost_line = if cohost.is_empty() { String::new() } else { format!(" and <a href=\"/profile.php?player={}\">{}</a>", enc(cohost), esc(cohost)) },
        senc = enc(series),
        status = esc(&status),
    ));

    if !finalists.is_empty() {
        body.push_str(&format!(
            "<div class=\"panel\"><div class=\"panel-head\"><h2>TOP {}</h2></div><div class=\"panel-body\"><ol class=\"finalist-list\">",
            finalists.len()
        ));
        for f in &finalists {
            let player = f["player"].as_str().unwrap_or("");
            let medal = f["medal"].as_str().unwrap_or("");
            let deck_html = match f["deck"].as_i64() {
                Some(id) => {
                    let nm = deck_names.get(&id).cloned().unwrap_or_else(|| format!("deck {id}"));
                    format!("<a class=\"finalist-deck\" href=\"/deck.php?id={id}\">{}</a>", esc(&nm))
                }
                None => "<span class=\"empty\">no deck</span>".to_string(),
            };
            body.push_str(&format!(
                "<li class=\"finalist-row\"><span class=\"medal\">{}</span> {} <span class=\"by\">by <a href=\"/profile.php?player={}\">{}</a></span></li>",
                esc(medal),
                deck_html,
                enc(player),
                esc(player)
            ));
        }
        body.push_str("</ol></div></div>");
    } else {
        body.push_str(
            "<div class=\"panel\"><div class=\"panel-head\"><h2>Registered Players</h2></div><div class=\"panel-body\">\
             <p class=\"muted-box\">Deck lists are not shown for privacy until event is finalized.</p>\
             <div class=\"table-wrap\"><table><tr><th>Player</th><th>Record</th></tr>",
        );
        for e in &entries {
            let player = e["player"].as_str().unwrap_or("");
            let (w, l, d) = records.get(&player.to_lowercase()).cloned().unwrap_or((0, 0, 0));
            body.push_str(&format!(
                "<tr><td><a href=\"/profile.php?player={}\">{}</a></td><td>{}</td></tr>",
                enc(player),
                esc(player),
                record_text(w, l, d)
            ));
        }
        if entries.is_empty() {
            body.push_str("<tr><td colspan=\"2\" class=\"empty\">No players registered yet.</td></tr>");
        }
        body.push_str("</table></div></div></div>");
    }

    // Metagame Stats
    body.push_str("<div class=\"panel\"><div class=\"panel-head\"><h2>Metagame Stats</h2></div><div class=\"panel-body\">");
    if let Some(archs) = meta["archetypes"].as_array() {
        if archs.is_empty() {
            body.push_str("<p class=\"empty\">No archetypes recorded yet.</p>");
        } else {
            body.push_str("<ul class=\"metagame-list\">");
            for a in archs {
                body.push_str(&format!(
                    "<li class=\"metagame-row\"><span>{}</span><span>{}%</span></li>",
                    esc(a["archetype"].as_str().unwrap_or("")),
                    a["percent"]
                ));
            }
            body.push_str("</ul>");
        }
    }
    body.push_str("</div></div>");

    // Metagame Breakdown
    body.push_str("<div class=\"panel\"><div class=\"panel-head\"><h2>Metagame Breakdown</h2></div><div class=\"panel-body metagame-breakdown\">");
    if let Some(bd) = meta["breakdown"].as_array() {
        if bd.is_empty() {
            body.push_str("<p class=\"empty\">No players registered yet.</p>");
        }
        for group in bd {
            let archetype = group["archetype"].as_str().unwrap_or("Unclassified");
            body.push_str(&format!("<h3>{} ({} Players)</h3><div class=\"table-wrap\"><table><tr><th>Player</th><th>Record</th><th>Deck</th></tr>", esc(archetype), group["players"].as_array().map(|a| a.len()).unwrap_or(0)));
            if let Some(ps) = group["players"].as_array() {
                for p in ps {
                    let player = p["player"].as_str().unwrap_or("");
                    let rec = record_text(p["wins"].as_i64().unwrap_or(0), p["losses"].as_i64().unwrap_or(0), p["draws"].as_i64().unwrap_or(0));
                    let deck_html = match p["deck"].as_i64() {
                        Some(id) if finalized => {
                            let nm = deck_names.get(&id).cloned().unwrap_or_else(|| p["deck_name"].as_str().unwrap_or("deck").to_string());
                            format!("<a href=\"/deck.php?id={id}\">{}</a>", esc(&nm))
                        }
                        Some(_) => "<span class=\"meta-line\">Hidden until finalized</span>".to_string(),
                        None => "<span class=\"meta-line\">No deck</span>".to_string(),
                    };
                    body.push_str(&format!(
                        "<tr><td><a href=\"/profile.php?player={}\">{}</a></td><td>{}</td><td>{}</td></tr>",
                        enc(player),
                        esc(player),
                        esc(&rec),
                        deck_html
                    ));
                }
            }
            body.push_str("</table></div>");
        }
    }
    body.push_str("</div></div>");

    // Schedule and Rules
    body.push_str(&format!(
        "<div class=\"panel\"><div class=\"panel-head\"><h2>Schedule and Rules</h2></div><div class=\"panel-body\">\
         <p>Start: <b>{}</b> · Format: <b>{}</b> · Main rounds: <b>{}</b> ({}) · Final rounds: <b>{}</b> ({}) · Client: <b>{}</b> · Room: <b>{}</b> · Season: <b>{}</b> #{}</p>\
         <p>Pairings are generated by standings with rematch avoidance; an odd player receives a BYE worth 3 points. Report results as 2-0/2-1/1-2/0-2 or draw; both players must agree before a match verifies.</p></div></div>",
        esc(ev["start"].as_str().unwrap_or("")),
        esc(format),
        main_rounds,
        esc(main_struct),
        final_rounds,
        esc(final_struct),
        esc(ev["client"].as_str().unwrap_or("")),
        esc(ev["mtgo_room"].as_str().unwrap_or("")),
        ev["season"],
        ev["number"],
    ));

    // Current Standings
    body.push_str("<div class=\"panel\"><div class=\"panel-head\"><h2>Current Standings</h2></div><div class=\"panel-body\">");
    body.push_str("<div class=\"table-wrap\"><table><tr><th>Rank</th><th>Player</th><th>Match Points</th><th>OMW %</th><th>PGW %</th><th>OGW %</th><th>Matches Played</th><th>Byes</th></tr>");
    if let Some(st) = ev["standings"].as_array() {
        let pct = |v: &Value| -> String { v.as_f64().map(|x| format!("{:.3}", x)).unwrap_or_else(|| v.to_string()) };
        for s in st {
            let player = s["player"].as_str().unwrap_or("");
            body.push_str(&format!(
                "<tr><td>{}</td><td><a href=\"/profile.php?player={}\">{}</a></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                s["rank"],
                enc(player),
                esc(player),
                s["score"],
                pct(&s["OP_Match"]),
                pct(&s["PL_Game"]),
                pct(&s["OP_Game"]),
                s["matches_played"],
                s["byes"]
            ));
        }
    }
    body.push_str("</table></div></div></div>");

    // Tiebreakers Explained
    body.push_str(
        "<div class=\"panel\"><div class=\"panel-head\"><h2>Tiebreakers Explained</h2></div><div class=\"panel-body\">\
         <ul class=\"metagame-list\">\
         <li class=\"metagame-row\"><span>Opponent Match Win % (OMW %)</span><span>Average match win rate of the opponents you faced.</span></li>\
         <li class=\"metagame-row\"><span>Player Game Win % (PGW %)</span><span>Share of individual games you won across your matches.</span></li>\
         <li class=\"metagame-row\"><span>Opponent Game Win % (OGW %)</span><span>Average game win rate of the opponents you faced.</span></li>\
         <li class=\"metagame-row\"><span>Byes</span><span>Byes are excluded from tiebreak math and count as a 3-point match win in the standings.</span></li>\
         <li class=\"metagame-row\"><span>33% floor</span><span>Opponents whose match win rate is below 33% are counted as 33% when calculating OMW %.</span></li>\
         </ul></div></div>",
    );

    // Pairings / Matches
    body.push_str("<div class=\"panel\"><div class=\"panel-head\"><h2>Pairings / Matches</h2></div><div class=\"panel-body\"><div class=\"table-wrap\"><table><tr><th>Round</th><th>Table/Match</th><th>Player A</th><th>Player B</th><th>Result</th><th>Verification</th></tr>");
    if let Some(ms) = ev["matches"].as_array() {
        for m in ms {
            let a = m["playera"].as_str().unwrap_or("");
            let b = m["playerb"].as_str().unwrap_or("");
            let mid = m["id"].as_i64().unwrap_or(0);
            body.push_str(&format!(
                "<tr><td>{}</td><td><a href=\"/report.php?match_id={mid}\">#{mid}</a></td><td><a href=\"/profile.php?player={}\">{}</a></td><td><a href=\"/profile.php?player={}\">{}</a></td><td>{}</td><td>{}</td></tr>",
                m["round"],
                enc(a),
                esc(a),
                enc(b),
                esc(b),
                esc(m["result"].as_str().unwrap_or("")),
                esc(m["verification"].as_str().unwrap_or(""))
            ));
        }
    }
    if ev["matches"].as_array().map(|a| a.is_empty()).unwrap_or(true) {
        body.push_str("<tr><td colspan=\"6\" class=\"empty\">No pairings recorded yet.</td></tr>");
    }
    body.push_str("</table></div></div></div>");

    // Entries and Decks
    body.push_str("<div class=\"panel\"><div class=\"panel-head\"><h2>Entries and Decks</h2></div><div class=\"panel-body\"><div class=\"table-wrap\"><table><tr><th>Player</th><th>Medal</th><th>Deck</th><th>Drop round</th></tr>");
    for e in &entries {
        let player = e["player"].as_str().unwrap_or("");
        let medal = e["medal"].as_str().unwrap_or("dot");
        let medal_txt = if medal == "dot" || medal.is_empty() { "—".to_string() } else { esc(medal) };
        let deck_html = match e["deck"].as_i64() {
            Some(id) => {
                let nm = deck_names.get(&id).cloned().unwrap_or_else(|| format!("deck {id}"));
                format!("<a href=\"/deck.php?id={id}\">{}</a>", esc(&nm))
            }
            None => "<span class=\"meta-line\">no deck</span>".to_string(),
        };
        let drop_round = e["drop_round"].as_i64().unwrap_or(0);
        body.push_str(&format!(
            "<tr><td><a href=\"/profile.php?player={}\">{}</a></td><td>{}</td><td>{}</td><td>{}</td></tr>",
            enc(player),
            esc(player),
            medal_txt,
            deck_html,
            if drop_round > 0 { drop_round.to_string() } else { "—".to_string() }
        ));
    }
    if entries.is_empty() {
        body.push_str("<tr><td colspan=\"4\" class=\"empty\">No entries yet.</td></tr>");
    }
    body.push_str("</table></div></div></div>");
    Ok(body)
}

async fn page_event(State(state): State<AppState>, AxPath(name): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    match core::repr_event(&conn, &name) {
        Ok(ev) => match event_page_body(&conn, &ev) {
            Ok(body) => {
                let title = format!("Event Report — {}", ev["name"].as_str().unwrap_or(""));
                page_shell(&title, "metagame", &body)
            }
            Err(e) => e.into_response(),
        },
        Err(e) => e.into_response(),
    }
}

async fn page_event_php(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let name = q.get("name").or_else(|| q.get("event")).cloned().unwrap_or_default();
    page_event(State(state), AxPath(name)).await
}

async fn page_eventreport_php(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let conn = state.db.lock().unwrap();
    if let Some(ev_name) = q.get("event").or_else(|| q.get("name")) {
        match core::repr_event(&conn, ev_name) {
            Ok(ev) => match event_page_body(&conn, &ev) {
                Ok(body) => {
                    let title = format!("Event Report — {}", ev["name"].as_str().unwrap_or(""));
                    return page_shell(&title, "metagame", &body);
                }
                Err(e) => return e.into_response(),
            },
            Err(e) => return e.into_response(),
        }
    }
    let format = q.get("format").map(|s| s.as_str()).filter(|s| !s.is_empty());
    let series = q.get("series").map(|s| s.as_str()).filter(|s| !s.is_empty());
    let season = q.get("season").and_then(|s| s.parse().ok());
    // Filter option lists.
    let mut format_opts = String::from("<option value=\"\">All Formats</option>");
    if let Ok(mut stmt) = conn.prepare("SELECT name FROM formats ORDER BY lower(name)") {
        if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
            for n in rows.flatten() {
                let sel = if format == Some(n.as_str()) { " selected" } else { "" };
                format_opts.push_str(&format!("<option value=\"{}\"{sel}>{}</option>", esc(&n), esc(&n)));
            }
        }
    }
    let mut series_opts = String::from("<option value=\"\">All Series</option>");
    if let Ok(sl) = core::series_list(&conn) {
        if let Some(arr) = sl["series"].as_array() {
            for s in arr {
                let n = s["name"].as_str().unwrap_or("");
                let sel = if series == Some(n) { " selected" } else { "" };
                series_opts.push_str(&format!("<option value=\"{}\"{sel}>{}</option>", esc(n), esc(n)));
            }
        }
    }
    let mut season_opts = String::from("<option value=\"\">All Seasons</option>");
    if let Ok(mut stmt) = conn.prepare("SELECT DISTINCT season FROM events ORDER BY season DESC") {
        if let Ok(rows) = stmt.query_map([], |r| r.get::<_, i64>(0)) {
            for n in rows.flatten() {
                let sel = if season == Some(n) { " selected" } else { "" };
                season_opts.push_str(&format!("<option value=\"{n}\"{sel}>Season {n}</option>"));
            }
        }
    }
    match core::event_list(&conn, series, format, season) {
        Ok(list) => {
            let mut body = format!(
                "<div class=\"panel\"><div class=\"panel-head\"><h2>Filters</h2></div><div class=\"panel-body\">\
                 <form method=\"get\" action=\"/eventreport.php\" class=\"form-grid\">\
                 <div class=\"field\"><label for=\"filterFormat\">Format</label><select id=\"filterFormat\" name=\"format\">{format_opts}</select></div>\
                 <div class=\"field\"><label for=\"filterSeries\">Series</label><select id=\"filterSeries\" name=\"series\">{series_opts}</select></div>\
                 <div class=\"field\"><label for=\"filterSeason\">Season</label><select id=\"filterSeason\" name=\"season\">{season_opts}</select></div>\
                 <div class=\"form-actions\"><button type=\"submit\" class=\"primary\">Filter Events</button></div>\
                 </form></div></div>\
                 <div class=\"panel\"><div class=\"panel-head\"><h2>Events</h2></div><div class=\"panel-body\"><div class=\"table-wrap\"><table><tr><th>Event</th><th>Format</th><th>No. Players</th><th>Host(s)</th></tr>"
            );
            if let Some(evs) = list["events"].as_array() {
                for ev in evs {
                    let n = ev["name"].as_str().unwrap_or("");
                    let host = ev["host"].as_str().unwrap_or("");
                    let cohost = ev["cohost"].as_str().unwrap_or("");
                    let hosts = if cohost.is_empty() { esc(host) } else { format!("{} / {}", esc(host), esc(cohost)) };
                    body.push_str(&format!(
                        "<tr><td><a href=\"/eventreport.php?event={}\">{}</a></td><td>{}</td><td>{}</td><td>{}</td></tr>",
                        enc(n),
                        esc(n),
                        esc(ev["format"].as_str().unwrap_or("")),
                        ev["entries"].as_array().map(|a| a.len()).unwrap_or(0),
                        hosts
                    ));
                }
            }
            body.push_str("</table></div></div></div>");
            page_shell("Event Report — Event List", "metagame", &body)
        }
        Err(e) => e.into_response(),
    }
}

fn deck_page_body(conn: &Connection, d: &Value) -> Result<String, PortErr> {
    let id = d["id"].as_i64().unwrap_or(0);
    let name = d["name"].as_str().unwrap_or("");
    let player = d["playername"].as_str().unwrap_or("");
    let event = d["eventname"].as_str().unwrap_or("");
    let archetype = d["archetype"].as_str().unwrap_or("");
    let format = d["format"].as_str().unwrap_or("");
    let main_count = d["maindeck_count"].as_i64().unwrap_or(0);
    let side_count = d["sideboard_count"].as_i64().unwrap_or(0);
    let medal: Option<String> = conn
        .query_row(
            "SELECT en.medal FROM entries en JOIN events e ON e.id=en.event_id
              WHERE e.name=?1 AND lower(en.player)=lower(?2) LIMIT 1",
            rusqlite::params![event, player],
            |r| r.get(0),
        )
        .optional()?;
    let (w, l, dr) = if event.is_empty() { (0, 0, 0) } else { match_record(conn, event, player)? };
    let finish = match medal.as_deref() {
        Some(m) if !m.is_empty() && m != "dot" => format!("{m} by <a href=\"/profile.php?player={}\">{}</a> in {}", enc(player), esc(player), esc(event)),
        _ => format!("<a href=\"/profile.php?player={}\">{}</a> in {}", enc(player), esc(player), esc(event)),
    };
    // Card type lookup for grouping the maindeck like the original deck database.
    let mut type_map: HashMap<String, String> = HashMap::new();
    if let Ok(mut stmt) = conn.prepare("SELECT name, COALESCE(type_line, '') FROM cards") {
        if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))) {
            for (n, t) in rows.flatten() {
                type_map.insert(n.to_lowercase(), t);
            }
        }
    }
    let category = |card: &str| -> &'static str {
        let t = type_map.get(&card.to_lowercase()).map(|s| s.as_str()).unwrap_or("");
        if t.contains("Creature") {
            "Creatures"
        } else if t.contains("Land") {
            "Lands"
        } else {
            "Spells"
        }
    };
    let mut groups: HashMap<&'static str, Vec<(String, i64)>> = HashMap::new();
    if let Some(m) = d["maindeck"].as_object() {
        for (c, q) in m {
            groups.entry(category(c)).or_default().push((c.clone(), q.as_i64().unwrap_or(0)));
        }
    }
    for list in groups.values_mut() {
        list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
    }
    let side_pairs: Vec<(String, i64)> = d["sideboard"]
        .as_object()
        .map(|s| s.iter().map(|(c, q)| (c.clone(), q.as_i64().unwrap_or(0))).collect())
        .unwrap_or_default();

    let mut body = String::new();
    body.push_str(&format!(
        "<div class=\"panel\"><div class=\"panel-body\">\
         <p><a class=\"btn\" href=\"/deckdl.php?id={id}\">Download .txt</a> <a class=\"btn\" href=\"/api/decks/{id}\">JSON</a> <a class=\"btn\" href=\"/api/decks/{id}/validate\">Validate</a></p>\
         <p><b>{name}</b> · id {id}</p>\
         <p>{main_count} Maindeck cards and {side_count} Sideboard</p>\
         <p>{format} · {archetype}</p>\
         <p>{finish} ({rec})</p>\
         <p class=\"meta-line\">Deck status: {valid}</p></div></div>",
        id = id,
        name = esc(name),
        main_count = main_count,
        side_count = side_count,
        format = esc(format),
        archetype = esc(archetype),
        finish = finish,
        rec = record_text(w, l, dr),
        valid = if d["valid"].as_bool() == Some(true) || d["valid"].as_i64() == Some(1) { "Legal in the local card database" } else { "Contains validation errors" }
    ));
    if let Some(errs) = d["errors"].as_array() {
        if !errs.is_empty() {
            body.push_str("<div class=\"panel\"><div class=\"panel-head\"><h2>Deck errors</h2></div><div class=\"panel-body\"><ul>");
            for e in errs {
                body.push_str(&format!("<li>{}</li>", esc(e.as_str().unwrap_or(""))));
            }
            body.push_str("</ul></div></div>");
        }
    }
    body.push_str("<div class=\"deck-grid\"><div>");
    body.push_str(&format!(
        "<div class=\"panel\"><div class=\"panel-head\"><h2>Maindeck ({} cards)</h2></div><div class=\"panel-body\">",
        main_count
    ));
    for cat in ["Creatures", "Spells", "Lands"] {
        let Some(list) = groups.get(cat) else { continue };
        if list.is_empty() {
            continue;
        }
        let total: i64 = list.iter().map(|(_, q)| *q).sum();
        body.push_str(&format!("<div class=\"deck-group-head\">{} ({})</div><ul class=\"deck-list\">", cat, total));
        for (card, qty) in list {
            body.push_str(&format!("<li><span class=\"qty\">{qty}</span><span>{}</span></li>", esc(card)));
        }
        body.push_str("</ul>");
    }
    if d["maindeck"].as_object().map(|m| m.is_empty()).unwrap_or(true) {
        body.push_str("<p class=\"empty\">No maindeck cards recorded.</p>");
    }
    body.push_str("</div></div>");
    body.push_str(&format!(
        "<div class=\"panel\"><div class=\"panel-head\"><h2>Sideboard ({} cards)</h2></div><div class=\"panel-body\"><ul class=\"deck-list\">",
        side_count
    ));
    for (card, qty) in &side_pairs {
        body.push_str(&format!("<li><span class=\"qty\">{qty}</span><span>{}</span></li>", esc(card)));
    }
    if side_pairs.is_empty() {
        body.push_str("<li class=\"empty\">No sideboard cards recorded.</li>");
    }
    body.push_str("</ul></div></div></div><div>");

    // Matchups
    let matchups = core::deck_matchups(conn, id)?;
    body.push_str("<div class=\"panel\"><div class=\"panel-head\"><h2>Matchups</h2></div><div class=\"panel-body\">");
    if matchups.is_empty() {
        body.push_str("<p class=\"empty\">No matchups recorded for this deck.</p>");
    }
    for m in &matchups {
        let outcome = m["outcome"].as_str().unwrap_or("Pending");
        let cls = outcome.to_lowercase();
        let opp = m["opponent"].as_str().unwrap_or("");
        let od = m["opponent_deck"].as_str().unwrap_or("");
        body.push_str(&format!(
            "<div class=\"matchup-row\"><span>R{}</span><span class=\"outcome-{cls}\">{}</span><span>{}</span><span>vs. <a href=\"/profile.php?player={}\">{}</a>{}</span></div>",
            m["round"],
            esc(outcome),
            esc(m["score"].as_str().unwrap_or("")),
            enc(opp),
            esc(opp),
            if od.is_empty() { String::new() } else { format!(" ({})", esc(od)) }
        ));
    }
    body.push_str("</div></div>");

    // Mana symbols and casting costs
    let mana = core::deck_mana_stats(conn, id)?;
    body.push_str("<div class=\"panel\"><div class=\"panel-head\"><h2>Mana Symbols</h2></div><div class=\"panel-body\">");
    let total_symbols = mana["total_symbols"].as_i64().unwrap_or(0);
    if total_symbols == 0 {
        body.push_str("<p class=\"empty\">No mana symbols recorded.</p>");
    } else {
        body.push_str("<div class=\"mana-symbols\">");
        for sym in ["W", "U", "B", "R", "G", "C"] {
            let n = mana["symbols"][sym].as_i64().unwrap_or(0);
            if n > 0 {
                body.push_str(&format!("<span class=\"mana-chip mana-{sym}\" title=\"{sym}\">{sym}</span><span>{n}</span>"));
            }
        }
        body.push_str(&format!("<span>Total: {total_symbols}</span></div>"));
    }
    body.push_str("<h3>Casting Costs</h3>");
    let curve = mana["curve"].as_array().cloned().unwrap_or_default();
    let mut any_curve = false;
    for (i, c) in curve.iter().enumerate() {
        let n = c.as_i64().unwrap_or(0);
        if n > 0 {
            any_curve = true;
            let label = if i == 7 { "7+".to_string() } else { i.to_string() };
            body.push_str(&format!("<div class=\"curve-row\"><span>{label} mana</span><span>{n}</span></div>"));
        }
    }
    if !any_curve {
        body.push_str("<p class=\"empty\">No casting costs recorded.</p>");
    }
    body.push_str(&format!(
        "<p class=\"meta-line\">Avg CMC: {:.2} · {} non-land cards</p></div></div>",
        mana["avg_cmc"].as_f64().unwrap_or(0.0),
        mana["spell_count"].as_i64().unwrap_or(0)
    ));

    // Other decklists with this name
    let others = core::deck_other_plays(conn, id)?;
    body.push_str("<div class=\"panel\"><div class=\"panel-head\"><h2>This deck also played as</h2></div><div class=\"panel-body\">");
    if others.is_empty() {
        body.push_str("<p class=\"empty\">No other decklists with this name.</p>");
    } else {
        body.push_str("<div class=\"table-wrap\"><table><tr><th>Player</th><th>Deck</th><th>Event</th><th>Record</th></tr>");
        for o in &others {
            let p = o["player"].as_str().unwrap_or("");
            body.push_str(&format!(
                "<tr><td><a href=\"/profile.php?player={}\">{}</a></td><td><a href=\"/deck.php?id={}\">{}</a></td><td>{}</td><td>{}</td></tr>",
                enc(p),
                esc(p),
                o["id"],
                esc(o["name"].as_str().unwrap_or("")),
                esc(o["event"].as_str().unwrap_or("")),
                record_text(o["wins"].as_i64().unwrap_or(0), o["losses"].as_i64().unwrap_or(0), o["draws"].as_i64().unwrap_or(0))
            ));
        }
        body.push_str("</table></div>");
    }
    body.push_str("</div></div>");

    body.push_str("<div class=\"panel\"><div class=\"panel-head\"><h2>Comments</h2></div><div class=\"panel-body\"><p class=\"empty\">No comments have been recorded for this deck.</p></div></div>");
    body.push_str("</div></div>");
    Ok(body)
}

async fn page_deck(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    let conn = state.db.lock().unwrap();
    match core::repr_deck(&conn, id) {
        Ok(d) if d["found"].as_i64() == Some(1) => match deck_page_body(&conn, &d) {
            Ok(body) => page_shell(&format!("Deck Database — {}", d["name"].as_str().unwrap_or("")), "decksearch", &body),
            Err(e) => e.into_response(),
        },
        Ok(_) => PortErr::not_found(format!("Deck {id} not found")).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn page_deck_php(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let id = q.get("id").and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
    let conn = state.db.lock().unwrap();
    let mut target = id;
    if target <= 0 {
        if let Some(ev) = q.get("event") {
            if let Ok(evj) = core::repr_event(&conn, ev) {
                let finalists = evj["finalists"].as_array().cloned().unwrap_or_default();
                if let Some(did) = finalists.iter().find(|f| f["medal"] == json!("1st")).and_then(|f| f["deck"].as_i64()) {
                    target = did;
                }
            }
        }
    }
    match core::repr_deck(&conn, target) {
        Ok(d) if d["found"].as_i64() == Some(1) => {
            let body = if !q.get("event").map(|s| s.is_empty()).unwrap_or(true) && id > 0 {
                deck_page_body(&conn, &d)
            } else {
                deck_page_body(&conn, &d)
            };
            match body {
                Ok(body) => page_shell(&format!("Deck Database — {}", d["name"].as_str().unwrap_or("")), "decksearch", &body),
                Err(e) => e.into_response(),
            }
        }
        Ok(_) => PortErr::not_found(format!("Deck {target} not found")).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn page_deckdl_php(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let id = q.get("id").and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
    let conn = state.db.lock().unwrap();
    match deck_download_text(&conn, id) {
        Ok((filename, content)) => {
            let mut resp = text_response(content, "text/plain; charset=utf-8");
            if let Ok(hv) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")) {
                resp.headers_mut().insert(header::CONTENT_DISPOSITION, hv);
            }
            resp
        }
        Err(e) => e.into_response(),
    }
}

fn lookup_form(action: &str, value: &str) -> String {
    format!(
        "<div class=\"panel\"><div class=\"panel-head\"><h2>Player Lookup</h2></div><div class=\"panel-body\">\
         <form class=\"lookup-form\" method=\"get\" action=\"{action}\">\
         <div class=\"field\"><label for=\"lookupPlayer\">Player name</label><input id=\"lookupPlayer\" name=\"player\" value=\"{}\" placeholder=\"player name\" required></div>\
         <button type=\"submit\" class=\"primary\">Look Up</button></form></div></div>",
        esc(value)
    )
}

fn profile_body(conn: &Connection, name: &str, lookup_action: &str) -> Result<String, PortErr> {
    let summary = core::player_summary(conn, name)?;
    let p = &summary["profile"];
    let canonical = p["name"].as_str().unwrap_or(name);
    let email = p["email"].as_str().unwrap_or("");
    let email_public = p["email_public"].as_bool().unwrap_or(false);
    let email_shown = if email_public && !email.is_empty() { esc(email) } else { "Admin Viewable Only".to_string() };
    let tz = p["timezone"].as_f64().unwrap_or(0.0);
    let fav_fmt = summary["favorite_format"]
        .as_object()
        .map(|f| format!("{} ({}%)", esc(f.get("name").and_then(|v| v.as_str()).unwrap_or("")), f.get("percent").and_then(|v| v.as_i64()).unwrap_or(0)))
        .unwrap_or_else(|| "—".to_string());
    let fav_series = summary["favorite_series"]
        .as_object()
        .map(|f| format!("{} ({}%)", esc(f.get("name").and_then(|v| v.as_str()).unwrap_or("")), f.get("percent").and_then(|v| v.as_i64()).unwrap_or(0)))
        .unwrap_or_else(|| "—".to_string());
    let last_active = match summary["last_active"].as_object() {
        Some(la) => format!(
            "<a href=\"/eventreport.php?event={}\">{}</a> ({})",
            enc(la.get("event").and_then(|v| v.as_str()).unwrap_or("")),
            esc(la.get("event").and_then(|v| v.as_str()).unwrap_or("")),
            esc(&format_date(la.get("start").and_then(|v| v.as_str()).unwrap_or("")))
        ),
        None => "—".to_string(),
    };
    let mut body = lookup_form(lookup_action, canonical);
    body.push_str(&format!(
        "<div class=\"panel\"><div class=\"panel-head\"><h2>Player Profile</h2></div><div class=\"panel-body\">\
         <p><b>{name}</b>{badges}</p><dl class=\"kv\">\
         <dt>Rating:</dt><dd>{rating}</dd>\
         <dt>Matches Played:</dt><dd>{mp}</dd>\
         <dt>Record:</dt><dd>{rec}</dd>\
         <dt>Favorite Format:</dt><dd>{fav_fmt}</dd>\
         <dt>Favorite Series:</dt><dd>{fav_series}</dd>\
         <dt>Last Active:</dt><dd>{last_active}</dd>\
         <dt>Email:</dt><dd>{email}</dd>\
         <dt>Time Zone:</dt><dd>{tz}</dd>\
         <dt>MTGO Username:</dt><dd>{mtgo}</dd>\
         <dt>MTGA Username:</dt><dd>{mtga}</dd>\
         </dl><p class=\"meta-line\">Joined-local clean-room profile · <a href=\"/api/players/{enc_name}\">JSON profile</a></p></div></div>",
        name = esc(canonical),
        badges = if p["verified"].as_i64() == Some(1) { " · Verified" } else { "" },
        rating = summary["rating"].as_i64().map(|r| r.to_string()).unwrap_or_else(|| "Unrated".to_string()),
        mp = summary["matches_played"],
        rec = record_text(summary["wins"].as_i64().unwrap_or(0), summary["losses"].as_i64().unwrap_or(0), summary["draws"].as_i64().unwrap_or(0)),
        fav_fmt = fav_fmt,
        fav_series = fav_series,
        last_active = last_active,
        email = email_shown,
        tz = tz_label(tz),
        mtgo = esc(p["mtgo_username"].as_str().unwrap_or("")),
        mtga = esc(p["mtga_username"].as_str().unwrap_or("")),
        enc_name = enc(canonical)
    ));
    // Edit player information (local API write).
    body.push_str(&format!(
        "<div class=\"panel\"><div class=\"panel-head\"><h2>Edit Player Information</h2></div><div class=\"panel-body\">\
         <form id=\"editPlayerForm\" class=\"form-grid\">\
         <div class=\"field\"><label for=\"editEmail\">Email</label><input id=\"editEmail\" type=\"email\" value=\"{}\"></div>\
         <div class=\"field\"><label for=\"editTz\">Time Zone</label><select id=\"editTz\">{}</select></div>\
         <div class=\"field\"><label for=\"editMtgo\">MTGO Username</label><input id=\"editMtgo\" value=\"{}\"></div>\
         <div class=\"field\"><label for=\"editMtga\">MTGA Username</label><input id=\"editMtga\" value=\"{}\"></div>\
         <div class=\"field\"><span class=\"checkline\"><input id=\"editPublic\" type=\"checkbox\"{}><label for=\"editPublic\">Show email publicly</label></span></div>\
         <div class=\"form-actions\"><button type=\"submit\" class=\"primary\">Save player information</button></div>\
         </form><p class=\"out\" id=\"editOut\" role=\"status\" hidden></p></div></div>",
        esc(email),
        tz_options(tz),
        esc(p["mtgo_username"].as_str().unwrap_or("")),
        esc(p["mtga_username"].as_str().unwrap_or("")),
        if email_public { " checked" } else { "" }
    ));
    // Medal winning decks
    body.push_str("<div class=\"panel\"><div class=\"panel-head\"><h2>Medal Winning Decks</h2></div><div class=\"panel-body\">");
    if let Some(md) = summary["medal_decks"].as_array() {
        if md.is_empty() {
            body.push_str("<p class=\"empty\">No medal winning decks yet.</p>");
        } else {
            body.push_str("<div class=\"table-wrap\"><table><tr><th>Medal</th><th>Deck</th><th>Event</th><th>Record</th></tr>");
            for m in md {
                let deck_html = match m["deck_id"].as_i64() {
                    Some(id) => format!("<a href=\"/deck.php?id={id}\">{}</a>", esc(m["deck_name"].as_str().unwrap_or("No deck"))),
                    None => esc(m["deck_name"].as_str().unwrap_or("No deck")),
                };
                body.push_str(&format!(
                    "<tr><td>{}</td><td>{}</td><td><a href=\"/eventreport.php?event={}\">{}</a></td><td>{}</td></tr>",
                    esc(m["medal"].as_str().unwrap_or("")),
                    deck_html,
                    enc(m["event"].as_str().unwrap_or("")),
                    esc(m["event"].as_str().unwrap_or("")),
                    record_text(m["wins"].as_i64().unwrap_or(0), m["losses"].as_i64().unwrap_or(0), m["draws"].as_i64().unwrap_or(0))
                ));
            }
            body.push_str("</table></div>");
        }
    }
    body.push_str("</div></div>");
    // Events entered by player.
    body.push_str("<div class=\"panel\"><div class=\"panel-head\"><h2>Events</h2></div><div class=\"panel-body\"><div class=\"table-wrap\"><table><tr><th>Event</th><th>Format</th><th>Medal</th><th>Deck</th></tr>");
    let mut stmt = conn.prepare(
        "SELECT e.name, e.format, en.medal, COALESCE(d.name, '') FROM entries en
           JOIN events e ON e.id=en.event_id LEFT JOIN decks d ON d.id=en.deck_id
          WHERE lower(en.player)=lower(?1) ORDER BY e.start DESC",
    )?;
    let rows: Vec<(String, String, String, String)> = stmt
        .query_map(rusqlite::params![canonical], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    for (ev, fmt, medal, deck_name) in rows {
        let medal_txt = if medal == "dot" || medal.is_empty() { "—".to_string() } else { esc(&medal) };
        body.push_str(&format!(
            "<tr><td><a href=\"/eventreport.php?event={}\">{}</a></td><td>{}</td><td>{}</td><td>{}</td></tr>",
            enc(&ev),
            esc(&ev),
            esc(&fmt),
            medal_txt,
            esc(&deck_name)
        ));
    }
    body.push_str("</table></div></div></div>");
    // Ratings history
    body.push_str("<div class=\"panel\"><div class=\"panel-head\"><h2>Ratings</h2></div><div class=\"panel-body\">");
    let ratings = core::ratings_rows(conn, Some(canonical), None, None)?;
    if ratings.is_empty() {
        body.push_str("<p class=\"empty\">No ratings history yet.</p>");
    } else {
        body.push_str("<div class=\"table-wrap\"><table><tr><th>Format</th><th>Rating</th><th>Event</th><th>Updated</th><th>W-L</th></tr>");
        for r in ratings {
            body.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}-{}</td></tr>",
                esc(r["format"].as_str().unwrap_or("")),
                r["rating"],
                esc(r["event"].as_str().unwrap_or("")),
                esc(r["updated"].as_str().unwrap_or("")),
                r["wins"],
                r["losses"]
            ));
        }
        body.push_str("</table></div>");
    }
    body.push_str("</div></div>");
    let edit_js = format!(
        "<script>document.getElementById('editPlayerForm').onsubmit=async e=>{{e.preventDefault();\
         const body={{email:document.getElementById('editEmail').value,email_public:document.getElementById('editPublic').checked?'true':'false',\
         timezone:document.getElementById('editTz').value,mtgo:document.getElementById('editMtgo').value,mtga:document.getElementById('editMtga').value}};\
         const r=await fetch('/api/players/{}',{{method:'POST',headers:{{'Content-Type':'application/json'}},body:JSON.stringify(body)}});\
         const t=await r.text();const box=document.getElementById('editOut');box.hidden=false;box.textContent=t;\
         if(r.ok){{setTimeout(()=>location.reload(),600);}}}};</script>",
        enc(canonical)
    );
    body.push_str(&edit_js);
    Ok(body)
}

async fn page_player(State(state): State<AppState>, AxPath(name): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    match profile_body(&conn, &name, "/player.php") {
        Ok(body) => page_shell(&format!("Player {name}"), "playercp", &body),
        Err(e) => e.into_response(),
    }
}

async fn page_player_php(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let name = q.get("player").or_else(|| q.get("name")).cloned().unwrap_or_default();
    if name.trim().is_empty() {
        let body = lookup_form("/player.php", "");
        return page_shell("Player CP", "playercp", &body);
    }
    let conn = state.db.lock().unwrap();
    match profile_body(&conn, &name, "/player.php") {
        Ok(body) => page_shell(&format!("Player {name}"), "playercp", &body),
        Err(e) => e.into_response(),
    }
}

async fn page_profile_php(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let name = q.get("player").or_else(|| q.get("name")).cloned().unwrap_or_default();
    if name.trim().is_empty() {
        let body = lookup_form("/profile.php", "");
        return page_shell("Player Lookup", "profile", &body);
    }
    let conn = state.db.lock().unwrap();
    match profile_body(&conn, &name, "/profile.php") {
        Ok(body) => page_shell(&format!("Profile {name}"), "profile", &body),
        Err(e) => e.into_response(),
    }
}

fn series_detail_body(conn: &Connection, name: &str) -> Result<(String, String), PortErr> {
    let s = core::repr_series(conn, name)?;
    let sname = s["name"].as_str().unwrap_or(name);
    let orgs = s["organizers"].as_array().map(|a| a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default();
    let banned = s["banned_players"].as_array().map(|a| a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default();
    let master = s["this_season_master_link"].as_str().unwrap_or("");
    let list = core::event_list(conn, Some(sname), None, None)?;
    let recent_html = match s["most_recent_event"].as_str() {
        Some(n) if !n.is_empty() => format!("<a href=\"/eventreport.php?event={}\">{}</a>", enc(n), esc(n)),
        _ => "—".to_string(),
    };
    let next_html = match list["events"].as_array().and_then(|a| {
        a.iter()
            .filter(|e| e["active"].as_i64() != Some(1) && e["finalized"].as_i64() != Some(1))
            .min_by_key(|e| e["start"].as_str().unwrap_or(""))
            .cloned()
    }) {
        Some(e) => {
            let n = e["name"].as_str().unwrap_or("");
            format!("<a href=\"/eventreport.php?event={}\">{}</a> ({})", enc(n), esc(n), esc(&format_date(e["start"].as_str().unwrap_or(""))))
        }
        None => "Not scheduled yet".to_string(),
    };
    let mut body = String::new();
    body.push_str(&format!(
        "<div class=\"panel\"><div class=\"panel-head\"><h2>Series {}</h2></div><div class=\"panel-body\"><dl class=\"kv\">\
         <dt>Hosted by:</dt><dd>{orgs}</dd>\
         <dt>Organizers:</dt><dd>{organizers}</dd>\
         <dt>Format:</dt><dd>{fmt}</dd>\
         <dt>Regular Time:</dt><dd>{day} {time}</dd>\
         <dt>MTGO Room:</dt><dd>{room}</dd>\
         <dt>Rules:</dt><dd>{rules}</dd>\
         <dt>Banned Players:</dt><dd>{banned}</dd>\
         <dt>Most Recent Event:</dt><dd>{recent_html}</dd>\
         <dt>Next Event:</dt><dd>{next_html}</dd>\
         <dt>Status:</dt><dd>{status}</dd>\
         </dl><p><a href=\"/api/series/{enc}\">JSON</a> · <a href=\"/api/series/{enc}/standings\">Season standings JSON</a></p></div></div>",
        esc(sname),
        orgs = if orgs.is_empty() { "—".to_string() } else { esc(&orgs) },
        organizers = if orgs.is_empty() { "—".to_string() } else { esc(&orgs) },
        fmt = esc(s["this_season_format"].as_str().unwrap_or("—")),
        day = esc(s["start_day"].as_str().unwrap_or("—")),
        time = esc(&format_time(s["start_time"].as_str().unwrap_or(""))),
        room = esc(s["mtgo_room"].as_str().unwrap_or("")),
        rules = if master.is_empty() { "—".to_string() } else { format!("<a href=\"{}\">{}</a>", esc(master), esc(master)) },
        banned = if banned.is_empty() { "—".to_string() } else { esc(&banned) },
        recent_html = recent_html,
        next_html = next_html,
        status = if s["active"].as_i64() == Some(1) { "Active" } else { "Inactive" },
        enc = enc(sname)
    ));
    body.push_str("<div class=\"panel\"><div class=\"panel-head\"><h2>Events</h2></div><div class=\"panel-body\"><div class=\"table-wrap\"><table><tr><th>Event</th><th>Season</th><th>Number</th><th>Format</th><th>Status</th></tr>");
    if let Some(evs) = list["events"].as_array() {
        for ev in evs {
            let en = ev["name"].as_str().unwrap_or("");
            let status = if ev["finalized"].as_i64() == Some(1) {
                "Finalized".to_string()
            } else if ev["active"].as_i64() == Some(1) {
                format!("Active · Round {}", ev["current_round"].as_i64().unwrap_or(1))
            } else {
                "Not started".to_string()
            };
            body.push_str(&format!(
                "<tr><td><a href=\"/eventreport.php?event={}\">{}</a></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                enc(en),
                esc(en),
                ev["season"],
                ev["number"],
                esc(ev["format"].as_str().unwrap_or("")),
                esc(&status)
            ));
        }
    }
    if list["events"].as_array().map(|a| a.is_empty()).unwrap_or(true) {
        body.push_str("<tr><td colspan=\"5\" class=\"empty\">No events yet.</td></tr>");
    }
    body.push_str("</table></div></div></div>");
    Ok((sname.to_string(), body))
}

async fn page_series(State(state): State<AppState>, AxPath(name): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    match series_detail_body(&conn, &name) {
        Ok((sname, body)) => page_shell(&format!("Series {sname}"), "events", &body),
        Err(e) => e.into_response(),
    }
}

async fn page_series_php(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let name = q.get("series").or_else(|| q.get("name")).cloned().unwrap_or_default();
    let conn = state.db.lock().unwrap();
    if !name.trim().is_empty() {
        return match series_detail_body(&conn, &name) {
            Ok((sname, body)) => page_shell(&format!("Series {sname}"), "events", &body),
            Err(e) => e.into_response(),
        };
    }
    let sl = match core::series_list(&conn) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let events = core::event_list(&conn, None, None, None).unwrap_or_else(|_| json!({"events": []}));
    let mut body = String::new();
    let series = sl["series"].as_array().cloned().unwrap_or_default();
    if series.is_empty() {
        body.push_str("<div class=\"panel\"><div class=\"panel-body\"><p class=\"empty\">No series have been created yet.</p></div></div>");
    }
    for s in &series {
        let sname = s["name"].as_str().unwrap_or("");
        let orgs = s["organizers"].as_array().map(|a| a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default();
        let master = s["this_season_master_link"].as_str().unwrap_or("");
        let evs: Vec<&Value> = events["events"]
            .as_array()
            .map(|a| a.iter().filter(|e| e["series"].as_str() == Some(sname)).collect())
            .unwrap_or_default();
        let recent = evs
            .iter()
            .filter(|e| e["active"].as_i64() == Some(1) || e["finalized"].as_i64() == Some(1))
            .max_by_key(|e| e["start"].as_str().unwrap_or(""));
        let next = evs
            .iter()
            .filter(|e| e["active"].as_i64() != Some(1) && e["finalized"].as_i64() != Some(1))
            .min_by_key(|e| e["start"].as_str().unwrap_or(""));
        let recent_html = match recent {
            Some(e) => {
                let n = e["name"].as_str().unwrap_or("");
                format!("<a href=\"/eventreport.php?event={}\">{}</a>", enc(n), esc(n))
            }
            None => "—".to_string(),
        };
        let next_html = match next {
            Some(e) => {
                let n = e["name"].as_str().unwrap_or("");
                format!("<a href=\"/eventreport.php?event={}\">{}</a> ({})", enc(n), esc(n), esc(&format_date(e["start"].as_str().unwrap_or(""))))
            }
            None => "Not scheduled yet".to_string(),
        };
        body.push_str(&format!(
            "<div class=\"panel\"><div class=\"panel-head\"><h2><a href=\"/series.php?series={enc}\">{name}</a>{inactive}</h2></div><div class=\"panel-body\"><dl class=\"kv\">\
             <dt>Hosted by:</dt><dd>{orgs}</dd>\
             <dt>Format:</dt><dd>{fmt}</dd>\
             <dt>Regular Time:</dt><dd>{day} {time}</dd>\
             <dt>Rules:</dt><dd>{rules}</dd>\
             <dt>Most Recent Event:</dt><dd>{recent}</dd>\
             <dt>Next Event:</dt><dd>{next}</dd>\
             </dl></div></div>",
            enc = enc(sname),
            name = esc(sname),
            inactive = if s["active"].as_i64() == Some(1) { "" } else { " <span class=\"meta-line\">(inactive)</span>" },
            orgs = if orgs.is_empty() { "—".to_string() } else { esc(&orgs) },
            fmt = esc(s["this_season_format"].as_str().unwrap_or("—")),
            day = esc(s["start_day"].as_str().unwrap_or("—")),
            time = esc(&format_time(s["start_time"].as_str().unwrap_or(""))),
            rules = if master.is_empty() { "—".to_string() } else { format!("<a href=\"{}\">Season rules</a>", esc(master)) },
            recent = recent_html,
            next = next_html
        ));
    }
    page_shell("Series Events", "events", &body)
}

async fn page_standings_php(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let name = q.get("event").or_else(|| q.get("name")).cloned().unwrap_or_default();
    page_event(State(state), AxPath(name)).await
}

fn select_options(items: &[String], selected: &str) -> String {
    let mut out = format!("<option value=\"\">All</option>");
    for it in items {
        let sel = if it == selected { " selected" } else { "" };
        out.push_str(&format!("<option value=\"{}\"{sel}>{}</option>", esc(it), esc(it)));
    }
    out
}

async fn page_decksearch_php(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let get = |k: &str| q.get(k).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let player = get("player");
    let card = get("card");
    let format = get("format");
    let archetype = get("archetype");
    let series = get("series");
    let medal = get("medal");
    let search = match core::deck_search(
        &conn,
        player.as_deref(),
        card.as_deref(),
        format.as_deref(),
        archetype.as_deref(),
        series.as_deref(),
        medal.as_deref(),
        100,
    ) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let mut formats: Vec<String> = Vec::new();
    if let Ok(mut stmt) = conn.prepare("SELECT name FROM formats ORDER BY lower(name)") {
        if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
            formats = rows.flatten().collect();
        }
    }
    let mut series_names: Vec<String> = Vec::new();
    if let Ok(sl) = core::series_list(&conn) {
        if let Some(arr) = sl["series"].as_array() {
            for s in arr {
                if let Some(n) = s["name"].as_str() {
                    series_names.push(n.to_string());
                }
            }
        }
    }
    let mut archetypes: Vec<String> = Vec::new();
    if let Ok(mut stmt) = conn.prepare("SELECT DISTINCT archetype FROM decks WHERE archetype != '' ORDER BY lower(archetype)") {
        if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
            archetypes = rows.flatten().collect();
        }
    }
    let medals = vec!["1st".to_string(), "2nd".to_string(), "T4".to_string(), "T8".to_string()];
    let mut body = format!(
        "<div class=\"panel\"><div class=\"panel-head\"><h2>Deck Search</h2></div><div class=\"panel-body\">\
         <form method=\"get\" action=\"/decksearch.php\" class=\"form-grid\">\
         <div class=\"field\"><label for=\"dsPlayer\">Player Name</label><input id=\"dsPlayer\" name=\"player\" value=\"{}\"></div>\
         <div class=\"field\"><label for=\"dsCard\">Card Name</label><input id=\"dsCard\" name=\"card\" value=\"{}\"></div>\
         <div class=\"field\"><label for=\"dsFormat\">Format</label><select id=\"dsFormat\" name=\"format\">{}</select></div>\
         <div class=\"field\"><label for=\"dsArchetype\">Archetype</label><select id=\"dsArchetype\" name=\"archetype\">{}</select></div>\
         <div class=\"field\"><label for=\"dsSeries\">Series</label><select id=\"dsSeries\" name=\"series\">{}</select></div>\
         <div class=\"field\"><label for=\"dsMedal\">Medals</label><select id=\"dsMedal\" name=\"medal\">{}</select></div>\
         <div class=\"form-actions\"><button type=\"submit\" class=\"primary\">Submit</button> <a class=\"btn\" href=\"/decksearch.php\">Reset</a></div>\
         </form></div></div>",
        esc(player.as_deref().unwrap_or("")),
        esc(card.as_deref().unwrap_or("")),
        select_options(&formats, format.as_deref().unwrap_or("")),
        select_options(&archetypes, archetype.as_deref().unwrap_or("")),
        select_options(&series_names, series.as_deref().unwrap_or("")),
        select_options(&medals, medal.as_deref().unwrap_or(""))
    );
    let filtered = player.is_some() || card.is_some() || format.is_some() || archetype.is_some() || series.is_some() || medal.is_some();
    body.push_str(&format!(
        "<div class=\"panel\"><div class=\"panel-head\"><h2>{}</h2></div><div class=\"panel-body\"><div class=\"table-wrap\"><table><tr><th>Played</th><th>Player Name</th><th>Deck Name</th><th>Archetype</th><th>Format</th><th>Created</th></tr>",
        if filtered { "Search Results" } else { "Most Played Decks" }
    ));
    if let Some(decks) = search["decks"].as_array() {
        for d in decks {
            let p = d["playername"].as_str().unwrap_or("");
            let id = d["id"].as_i64().unwrap_or(0);
            body.push_str(&format!(
                "<tr><td>{}</td><td><a href=\"/profile.php?player={}\">{}</a></td><td><a href=\"/deck.php?id={id}\">{}</a></td><td>{}</td><td>{}</td><td>{}</td></tr>",
                d["played"],
                enc(p),
                esc(p),
                esc(d["name"].as_str().unwrap_or("")),
                esc(d["archetype"].as_str().unwrap_or("")),
                esc(d["format"].as_str().unwrap_or("")),
                esc(d["created_date"].as_str().unwrap_or(""))
            ));
        }
    }
    if search["decks"].as_array().map(|a| a.is_empty()).unwrap_or(true) {
        body.push_str("<tr><td colspan=\"6\" class=\"empty\">No decks match those filters.</td></tr>");
    }
    body.push_str(&format!(
        "</table></div><p class=\"meta-line\">{} deck(s) shown.</p></div></div>",
        search["count"]
    ));
    page_shell("Deck Search", "decksearch", &body)
}

async fn page_ratings_php(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let fmt = q.get("format").cloned().filter(|s| !s.is_empty()).unwrap_or_else(|| "Composite".to_string());
    let lb = match core::ratings_leaderboard(&conn, Some(&fmt)) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let mut formats = vec!["Composite".to_string()];
    if let Ok(mut stmt) = conn.prepare("SELECT name FROM formats ORDER BY lower(name)") {
        if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
            for n in rows.flatten() {
                if !formats.contains(&n) {
                    formats.push(n);
                }
            }
        }
    }
    let mut opts = String::new();
    for f in &formats {
        let sel = if *f == fmt { " selected" } else { "" };
        opts.push_str(&format!("<option value=\"{}\"{sel}>{}</option>", esc(f), esc(f)));
    }
    let updated = lb["updated"].as_str().unwrap_or("—");
    let mut body = format!(
        "<div class=\"panel\"><div class=\"panel-body\">\
         <form method=\"get\" action=\"/ratings.php\" class=\"form-grid\">\
         <div class=\"field\"><label for=\"ratingFormat\">Select a rating to display:</label><select id=\"ratingFormat\" name=\"format\">{opts}</select></div>\
         <div class=\"form-actions\"><button type=\"submit\" class=\"primary\">Show ratings</button></div>\
         </form><p class=\"meta-line\">Ratings current through {} - ratings are stored in the local database.</p>\
         <p class=\"meta-line\">Only players with a rating in the local database are shown.</p></div></div>",
        esc(updated)
    );
    body.push_str("<div class=\"panel\"><div class=\"panel-head\"><h2>Ratings</h2></div><div class=\"panel-body\"><div class=\"table-wrap\"><table><tr><th>Rank</th><th>Player</th><th>Rating</th><th>Record</th></tr>");
    if let Some(rows) = lb["rows"].as_array() {
        for r in rows {
            let p = r["player"].as_str().unwrap_or("");
            body.push_str(&format!(
                "<tr><td>{}</td><td><a href=\"/profile.php?player={}\">{}</a></td><td>{}</td><td>{}-{}</td></tr>",
                r["rank"],
                enc(p),
                esc(p),
                r["rating"],
                r["wins"],
                r["losses"]
            ));
        }
    }
    if lb["rows"].as_array().map(|a| a.is_empty()).unwrap_or(true) {
        body.push_str("<tr><td colspan=\"4\" class=\"empty\">No ratings recorded for this format yet.</td></tr>");
    }
    body.push_str("</table></div></div></div>");
    page_shell(&format!("Ratings — {fmt}"), "ratings", &body)
}

async fn page_register_php() -> Response {
    let body = format!(
        "<div class=\"panel\"><div class=\"panel-head\"><h2>Register</h2></div><div class=\"panel-body\">\
         <p class=\"form-note\">Passwords are required to be at least 8 characters long. Please use your MTGO username if you have one.</p>\
         <form id=\"registerForm\" class=\"form-grid\">\
         <div class=\"field\"><label for=\"regUsername\">Username</label><input id=\"regUsername\" autocomplete=\"username\" required></div>\
         <div class=\"field\"><label for=\"regPassword\">Password</label><input id=\"regPassword\" type=\"password\" minlength=\"8\" autocomplete=\"new-password\" required></div>\
         <div class=\"field\"><label for=\"regConfirm\">Confirm Password</label><input id=\"regConfirm\" type=\"password\" minlength=\"8\" autocomplete=\"new-password\" required></div>\
         <div class=\"field\"><label for=\"regEmail\">Email</label><input id=\"regEmail\" type=\"email\" autocomplete=\"email\"></div>\
         <div class=\"field\"><span class=\"checkline\"><input id=\"regPublic\" type=\"checkbox\"><label for=\"regPublic\">Show email publicly</label></span></div>\
         <div class=\"field\"><label for=\"regTimezone\">Time Zone</label><select id=\"regTimezone\">{}</select></div>\
         <div class=\"form-actions\"><button type=\"submit\" class=\"primary\">Register</button> <a class=\"btn\" href=\"/login.php\">Login</a></div>\
         </form><p class=\"out\" id=\"registerOut\" role=\"status\" hidden></p>\
         <p class=\"form-note\">Registration writes to the local port database via the REST API.</p></div></div>\
         <script>document.getElementById('registerForm').onsubmit=async e=>{{e.preventDefault();\
         const box=document.getElementById('registerOut');box.hidden=false;\
         const pw=document.getElementById('regPassword').value,cf=document.getElementById('regConfirm').value;\
         if(pw.length<8){{box.textContent='Password must be at least 8 characters long.';return;}}\
         if(pw!==cf){{box.textContent='Passwords do not match.';return;}}\
         const r=await fetch('/api/players',{{method:'POST',headers:{{'Content-Type':'application/json'}},\
         body:JSON.stringify({{name:document.getElementById('regUsername').value,password:pw,email:document.getElementById('regEmail').value,\
         email_public:document.getElementById('regPublic').checked?'true':'false',timezone:parseFloat(document.getElementById('regTimezone').value)}})}});\
         const t=await r.text();box.textContent=t;\
         if(r.ok){{const a=document.createElement('a');a.href='/profile.php?player='+encodeURIComponent(document.getElementById('regUsername').value);a.textContent=' View profile';box.appendChild(a);}}}};</script>",
        tz_options(0.0)
    );
    page_shell("Register", "register", &body)
}

async fn page_login_php() -> Response {
    let body = "<div class=\"panel\"><div class=\"panel-head\"><h2>Login</h2></div><div class=\"panel-body\">\
         <form id=\"loginForm\" class=\"form-grid\">\
         <div class=\"field\"><label for=\"loginUser\">Gatherling Username</label><input id=\"loginUser\" autocomplete=\"username\" required></div>\
         <div class=\"field\"><label for=\"loginKey\">Gatherling API Key</label><input id=\"loginKey\" type=\"password\" autocomplete=\"off\" required></div>\
         <div class=\"form-actions\"><button type=\"submit\" class=\"primary\">Log In</button></div>\
         </form><p class=\"out\" id=\"loginOut\" role=\"status\" hidden></p>\
         <p class=\"form-note\">Local clean-room port: authenticate with a player API key generated by the <code>player-api-key</code> CLI command. \
         <a href=\"/register.php\">Click here if you need to register.</a> <a href=\"/forgot.php\">Forgot your password?</a></p></div></div>\
         <script>document.getElementById('loginForm').onsubmit=async e=>{e.preventDefault();\
         const box=document.getElementById('loginOut');box.hidden=false;\
         const r=await fetch('/api.php?action=whoami&username='+encodeURIComponent(document.getElementById('loginUser').value)+'&apikey='+encodeURIComponent(document.getElementById('loginKey').value));\
         const data=await r.json();\
         if(!r.ok||!data.name){box.textContent='Login failed: '+(data.error||'invalid credentials');return;}\
         box.textContent='Logged in as '+data.name+(data.super?' (super)':'');\
         const a=document.createElement('a');a.href='/profile.php?player='+encodeURIComponent(data.name);a.textContent=' View profile';box.appendChild(a);};</script>";
    page_shell("Login", "login", body)
}

async fn page_forgot_php() -> Response {
    let body = "<div class=\"panel\"><div class=\"panel-head\"><h2>Forgot Password</h2></div><div class=\"panel-body\">\
         <p>The local clean-room port does not send email or offer password recovery by mail (SMTP delivery is out of scope for this port).</p>\
         <p>To regain access, ask an organizer to generate a fresh player API key from the local CLI:</p>\
         <pre class=\"out\">port-p10-gatherling --data-dir &lt;data-dir&gt; --headless player-api-key &lt;player&gt;</pre>\
         <p><a href=\"/login.php\">Back to Login</a> · <a href=\"/register.php\">Register</a></p></div></div>";
    page_shell("Forgot Password", "login", body)
}

async fn page_report_php(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let match_id = q.get("match_id").and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
    let conn = state.db.lock().unwrap();
    let exists: i64 = conn
        .query_row("SELECT COUNT(*) FROM matches WHERE id=?1", rusqlite::params![match_id], |r| r.get(0))
        .unwrap_or(0);
    if match_id > 0 && exists == 0 {
        return PortErr::not_found(format!("Match {match_id} not found")).into_response();
    }
    let body = format!(
        "<div class=\"panel\"><div class=\"panel-head\"><h2>Submit match result</h2></div><div class=\"panel-body\">\
         <form id=\"reportForm\" class=\"form-grid\">\
         <div class=\"field\"><label for=\"matchId\">Match id</label><input id=\"matchId\" type=\"number\" value=\"{match_id}\" placeholder=\"match id\" required></div>\
         <div class=\"field\"><label for=\"player\">Reported player</label><select id=\"player\"><option value=\"a\">player a</option><option value=\"b\">player b</option></select></div>\
         <div class=\"field\"><label for=\"result\">Match result</label><select id=\"result\"><option value=\"W20\">W20</option><option value=\"W21\">W21</option><option value=\"L20\">L20</option><option value=\"L21\">L21</option><option value=\"D\">D</option></select></div>\
         <div class=\"form-actions\"><button type=\"submit\" class=\"primary\">Report result</button></div></form>\
         <pre id=\"out\" class=\"out\"></pre></div></div>\
         <script>document.getElementById('reportForm').onsubmit=async e=>{{e.preventDefault();\
         const id=document.getElementById('matchId').value;\
         const r=await fetch('/api/match/'+id+'/report',{{method:'POST',headers:{{'Content-Type':'application/json'}},\
         body:JSON.stringify({{player:document.getElementById('player').value,result:document.getElementById('result').value}})}});\
         document.getElementById('out').textContent=await r.text();}};</script>"
    );
    page_shell("Report Match Result", "metagame", &body)
}

async fn http_stats(State(state): State<AppState>) -> Response {
    let conn = state.db.lock().unwrap();
    respond(core::site_stats(&conn))
}

async fn http_decks(State(state): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Response {
    let conn = state.db.lock().unwrap();
    let get = |k: &str| q.get(k).map(|s| s.as_str()).filter(|s| !s.is_empty());
    respond(core::deck_search(
        &conn,
        get("player"),
        get("card"),
        get("format"),
        get("archetype"),
        get("series"),
        get("medal"),
        100,
    ))
}
