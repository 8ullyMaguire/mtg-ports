//! P10 — HTTP API, legacy page routes and embedded UI.

use crate::core::{self, EventSpec};
use crate::{PortErr, UiAssets, PORT_ID};
use axum::body::Bytes;
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use port_core::health_payload;
use rusqlite::Connection;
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
        // Legacy Gatherling PHP page routes.
        .route("/event.php", get(page_event_php))
        .route("/eventreport.php", get(page_eventreport_php))
        .route("/deck.php", get(page_deck_php))
        .route("/deckdl.php", get(page_deckdl_php))
        .route("/player.php", get(page_player_php))
        .route("/profile.php", get(page_profile_php))
        .route("/series.php", get(page_series_php))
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

fn page_shell(title: &str, body: &str) -> Response {
    let html = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>{}</title>\
         <style>body{{font-family:system-ui,sans-serif;margin:1.5rem;background:#14151a;color:#e8e8ee}}a{{color:#8fb7ff}}\
         table{{border-collapse:collapse;margin:.6rem 0}}td,th{{border:1px solid #33384a;padding:.25rem .5rem}}\
         form{{margin:.6rem 0}}input,button,select{{font:inherit;padding:.25rem;margin:.15rem}}</style></head>\
         <body><nav><a href=\"/\">Home</a> · <a href=\"/eventreport.php\">Events</a> · <a href=\"/api?action=active_events\">API</a></nav>\
         <h1>{}</h1>{}</body></html>",
        esc(title), esc(title), body
    );
    Html(html).into_response()
}

fn event_page_body(ev: &Value) -> String {
    let name = ev["name"].as_str().unwrap_or("");
    let mut body = format!(
        "<p><b>Series:</b> {} · <b>Format:</b> {} · <b>Host:</b> {} · <b>Rounds:</b> {} {} + {} {}</p>\
         <p><b>Status:</b> active={} finalized={} current_round={} client={}</p>",
        esc(ev["series"].as_str().unwrap_or("")),
        esc(ev["format"].as_str().unwrap_or("")),
        esc(ev["host"].as_str().unwrap_or("")),
        ev["mainrounds"], esc(ev["mainstruct"].as_str().unwrap_or("")),
        ev["finalrounds"], esc(ev["finalstruct"].as_str().unwrap_or("")),
        ev["active"], ev["finalized"], ev["current_round"],
        esc(ev["client"].as_str().unwrap_or(""))
    );
    body.push_str(&format!(
        "<h2>Schedule and Rules</h2><p>Start: <b>{}</b> · Format: <b>{}</b> · Main rounds: <b>{}</b> ({}) · Final rounds: <b>{}</b> ({}) · Client: <b>{}</b> · Room: <b>{}</b></p>\
         <p>Pairings are generated by standings with rematch avoidance; an odd player receives a BYE worth 3 points.\
         Report results as 2-0/2-1/1-2/0-2 or draw; both players must agree before a match verifies.\
         Tiebreaks: OMW% (opponent match win %), PGW% (game win %), OGW% (opponent game win %); BYEs excluded, opponents under 33% counted as 33%.</p>",
        esc(ev["start"].as_str().unwrap_or("")), esc(ev["format"].as_str().unwrap_or("")),
        ev["mainrounds"], esc(ev["mainstruct"].as_str().unwrap_or("")),
        ev["finalrounds"], esc(ev["finalstruct"].as_str().unwrap_or("")),
        esc(ev["client"].as_str().unwrap_or("")), esc(ev["mtgo_room"].as_str().unwrap_or(""))
    ));
    body.push_str("<h2>Standings</h2><table><tr><th>Rank</th><th>Player</th><th>Points</th><th>OMW%</th><th>PGW%</th><th>OGW%</th><th>MP</th><th>Byes</th></tr>");
    if let Some(st) = ev["standings"].as_array() {
        for s in st {
            body.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                s["rank"], esc(s["player"].as_str().unwrap_or("")), s["score"], s["OP_Match"], s["PL_Game"], s["OP_Game"],
                s["matches_played"], s["byes"]
            ));
        }
    }
    body.push_str("</table>");
    body.push_str("<h2>Pairings / Matches</h2><table><tr><th>Round</th><th>Table/Match</th><th>Player A</th><th>Player B</th><th>Result</th><th>Verification</th></tr>");
    if let Some(ms) = ev["matches"].as_array() {
        for m in ms {
            body.push_str(&format!(
                "<tr><td>{}</td><td>#{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                m["round"], m["id"], esc(m["playera"].as_str().unwrap_or("")), esc(m["playerb"].as_str().unwrap_or("")),
                esc(m["result"].as_str().unwrap_or("")), esc(m["verification"].as_str().unwrap_or(""))
            ));
        }
    }
    body.push_str("</table>");
    body.push_str("<h2>Entries and Decks</h2><table><tr><th>Player</th><th>Medal</th><th>Deck</th><th>Drop round</th></tr>");
    if let Some(es) = ev["entries"].as_array() {
        for e in es {
            let deck = e["deck"].as_i64();
            let deck_link = match deck {
                Some(id) => format!("<a href=\"/deck.php?id={id}\">deck {id}</a>"),
                None => "no deck".to_string(),
            };
            body.push_str(&format!(
                "<tr><td><a href=\"/player.php?player={}\">{}</a></td><td>{}</td><td>{}</td><td>{}</td></tr>",
                esc(e["player"].as_str().unwrap_or("")), esc(e["player"].as_str().unwrap_or("")),
                esc(e["medal"].as_str().unwrap_or("")), deck_link, e["drop_round"]
            ));
        }
    }
    body.push_str("</table>");
    body.push_str(&format!(
        "<p><a href=\"/api/events/{0}\">JSON</a> · <a href=\"/api/events/{0}/standings\">Standings JSON</a> · \
         <a href=\"/eventreport.php?event={0}\">Event report</a> · <a href=\"/api/events/{0}/export?kind=standings&format=csv\">Standings CSV</a></p>",
        esc(name)
    ));
    body
}

async fn page_event(State(state): State<AppState>, AxPath(name): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    match core::repr_event(&conn, &name) {
        Ok(ev) => {
            let title = format!("Event {}", ev["name"].as_str().unwrap_or(""));
            page_shell(&title, &event_page_body(&ev))
        }
        Err(e) => e.into_response(),
    }
}

async fn page_event_php(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let name = q.get("name").or_else(|| q.get("event")).cloned().unwrap_or_default();
    let conn = state.db.lock().unwrap();
    match core::repr_event(&conn, &name) {
        Ok(ev) => {
            let title = format!("Event {}", ev["name"].as_str().unwrap_or(""));
            page_shell(&title, &event_page_body(&ev))
        }
        Err(e) => e.into_response(),
    }
}

async fn page_eventreport_php(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let conn = state.db.lock().unwrap();
    if let Some(ev_name) = q.get("event").or_else(|| q.get("name")) {
        if let Ok(ev) = core::repr_event(&conn, ev_name) {
            let title = format!("Event report — {}", ev["name"].as_str().unwrap_or(""));
            return page_shell(&title, &event_page_body(&ev));
        }
    }
    let format = q.get("format").map(|s| s.as_str());
    let series = q.get("series").map(|s| s.as_str());
    let season = q.get("season").and_then(|s| s.parse().ok());
    match core::event_list(&conn, series, format, season) {
        Ok(list) => {
            let mut body = String::from("<table><tr><th>Event</th><th>Format</th><th>Host</th><th>Players</th><th>Status</th></tr>");
            if let Some(evs) = list["events"].as_array() {
                for ev in evs {
                    let n = ev["name"].as_str().unwrap_or("");
                    body.push_str(&format!(
                        "<tr><td><a href=\"/event.php?name={}\">{}</a></td><td>{}</td><td>{}</td><td>{}</td><td>active={} finalized={}</td></tr>",
                        esc(n), esc(n), esc(ev["format"].as_str().unwrap_or("")), esc(ev["host"].as_str().unwrap_or("")),
                        ev["entries"].as_array().map(|a| a.len()).unwrap_or(0), ev["active"], ev["finalized"]
                    ));
                }
            }
            body.push_str("</table>");
            page_shell("Event Report / Metagame", &body)
        }
        Err(e) => e.into_response(),
    }
}

fn deck_page_body(d: &Value) -> String {
    let mut body = format!(
        "<p><b>Player:</b> <a href=\"/player.php?player={0}\">{0}</a> · <b>Event:</b> {1} · <b>Archetype:</b> {2} · <b>Format:</b> {3} · <b>Valid:</b> {4}</p>\
         <p><a href=\"/deckdl.php?id={5}\">Download .txt</a> · <a href=\"/api/decks/{5}\">JSON</a></p>",
        esc(d["playername"].as_str().unwrap_or("")),
        esc(d["eventname"].as_str().unwrap_or("")),
        esc(d["archetype"].as_str().unwrap_or("")),
        esc(d["format"].as_str().unwrap_or("")),
        d["valid"],
        d["id"]
    );
    if let Some(errs) = d["errors"].as_array() {
        if !errs.is_empty() {
            body.push_str("<h2>Deck errors</h2><ul>");
            for e in errs { body.push_str(&format!("<li>{}</li>", esc(e.as_str().unwrap_or("")))); }
            body.push_str("</ul>");
        }
    }
    body.push_str(&format!("<h2>Maindeck ({} cards)</h2><table><tr><th>Qty</th><th>Card</th></tr>", d["maindeck_count"]));
    if let Some(m) = d["maindeck"].as_object() {
        for (c, q) in m { body.push_str(&format!("<tr><td>{}</td><td>{}</td></tr>", q, esc(c))); }
    }
    body.push_str("</table>");
    body.push_str(&format!("<h2>Sideboard ({} cards)</h2><table><tr><th>Qty</th><th>Card</th></tr>", d["sideboard_count"]));
    if let Some(s) = d["sideboard"].as_object() {
        for (c, q) in s { body.push_str(&format!("<tr><td>{}</td><td>{}</td></tr>", q, esc(c))); }
    }
    body.push_str("</table>");
    body
}

async fn page_deck(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    let conn = state.db.lock().unwrap();
    match core::repr_deck(&conn, id) {
        Ok(d) if d["found"].as_i64() == Some(1) => {
            page_shell(&format!("Deck — {}", d["name"].as_str().unwrap_or("")), &deck_page_body(&d))
        }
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
    match core::repr_deck(&conn, id) {
        Ok(d) if d["found"].as_i64() == Some(1) => {
            let event = q.get("event").cloned().unwrap_or_default();
            let body = if !event.is_empty() {
                // Event deck view (1st place) when event= is supplied without id.
                match core::repr_event(&conn, &event) {
                    Ok(ev) => {
                        let finalists = ev["finalists"].as_array().cloned().unwrap_or_default();
                        let first = finalists.iter().find(|f| f["medal"] == json!("1st")).and_then(|f| f["deck"].as_i64());
                        match first {
                            Some(did) => match core::repr_deck(&conn, did) {
                                Ok(dd) => deck_page_body(&dd),
                                Err(e) => return e.into_response(),
                            },
                            None => "<p>No 1st-place deck for this event.</p>".to_string(),
                        }
                    }
                    Err(e) => return e.into_response(),
                }
            } else {
                deck_page_body(&d)
            };
            page_shell(&format!("Deck — {}", d["name"].as_str().unwrap_or("")), &body)
        }
        Ok(_) => {
            // event= may have been supplied with no id.
            if let Some(ev) = q.get("event") {
                if let Ok(evj) = core::repr_event(&conn, ev) {
                    let finalists = evj["finalists"].as_array().cloned().unwrap_or_default();
                    if let Some(did) = finalists.iter().find(|f| f["medal"] == json!("1st")).and_then(|f| f["deck"].as_i64()) {
                        if let Ok(dd) = core::repr_deck(&conn, did) {
                            return page_shell(&format!("Deck — {}", dd["name"].as_str().unwrap_or("")), &deck_page_body(&dd));
                        }
                    }
                }
            }
            PortErr::not_found(format!("Deck {id} not found")).into_response()
        }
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

fn player_page_body(conn: &Connection, name: &str) -> Result<String, PortErr> {
    let p = core::player_json(conn, name, None)?;
    let mut body = format!(
        "<p><b>Name:</b> {} · verified={} · super={} · mtgo={} · mtga={} · discord={}</p>",
        esc(p["name"].as_str().unwrap_or("")), p["verified"], p["super"],
        esc(p["mtgo_username"].as_str().unwrap_or("")), esc(p["mtga_username"].as_str().unwrap_or("")),
        esc(p["discord_handle"].as_str().unwrap_or(""))
    );
    // Events entered by player.
    body.push_str("<h2>Events</h2><table><tr><th>Event</th><th>Format</th><th>Medal</th><th>Deck</th></tr>");
    let mut stmt = conn.prepare(
        "SELECT e.name, e.format, en.medal, en.deck_id FROM entries en JOIN events e ON e.id=en.event_id
          WHERE lower(en.player)=lower(?1) ORDER BY e.start DESC",
    )?;
    let rows = stmt.query_map(rusqlite::params![name], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<i64>>(3)?))
    })?;
    for row in rows {
        let (ev, fmt, medal, deck) = row?;
        let deck_html = match deck {
            Some(id) => format!("<a href=\"/deck.php?id={id}\">deck {id}</a>"),
            None => "no deck".into(),
        };
        body.push_str(&format!(
            "<tr><td><a href=\"/event.php?name={}\">{}</a></td><td>{}</td><td>{}</td><td>{}</td></tr>",
            esc(&ev), esc(&ev), esc(&fmt), esc(&medal), deck_html
        ));
    }
    body.push_str("</table><h2>Ratings</h2>");
    let ratings = core::ratings_rows(conn, Some(name), None, None)?;
    if ratings.is_empty() {
        body.push_str("<p>No ratings history yet.</p>");
    } else {
        body.push_str("<table><tr><th>Format</th><th>Rating</th><th>Event</th><th>Updated</th><th>W-L</th></tr>");
        for r in ratings {
            body.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}-{}</td></tr>",
                esc(r["format"].as_str().unwrap_or("")), r["rating"], esc(r["event"].as_str().unwrap_or("")),
                esc(r["updated"].as_str().unwrap_or("")), r["wins"], r["losses"]
            ));
        }
        body.push_str("</table>");
    }
    body.push_str("<p><a href=\"/api/players/");
    body.push_str(&esc(&p["name"].as_str().unwrap_or("").to_string()));
    body.push_str("\">JSON profile</a></p>");
    Ok(body)
}

async fn page_player(State(state): State<AppState>, AxPath(name): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    match player_page_body(&conn, &name) {
        Ok(body) => page_shell(&format!("Player {name}"), &body),
        Err(e) => e.into_response(),
    }
}

async fn page_player_php(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let name = q.get("player").or_else(|| q.get("name")).cloned().unwrap_or_default();
    let conn = state.db.lock().unwrap();
    match player_page_body(&conn, &name) {
        Ok(body) => page_shell(&format!("Player {name}"), &body),
        Err(e) => e.into_response(),
    }
}

async fn page_profile_php(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let name = q.get("player").or_else(|| q.get("name")).cloned().unwrap_or_default();
    let conn = state.db.lock().unwrap();
    match player_page_body(&conn, &name) {
        Ok(body) => page_shell(&format!("Profile {name}"), &body),
        Err(e) => e.into_response(),
    }
}

async fn page_series(State(state): State<AppState>, AxPath(name): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    match core::repr_series(&conn, &name) {
        Ok(s) => {
            let mut body = format!(
                "<p><b>Series:</b> {} · active={} · day={} · time={} · mtgo_room={} · format={}</p>\
                 <p><b>Organizers:</b> {} · <b>Banned:</b> {}</p>",
                esc(s["name"].as_str().unwrap_or("")), s["active"], esc(s["start_day"].as_str().unwrap_or("")),
                esc(s["start_time"].as_str().unwrap_or("")), esc(s["mtgo_room"].as_str().unwrap_or("")),
                esc(s["this_season_format"].as_str().unwrap_or("")),
                esc(&s["organizers"].to_string()), esc(&s["banned_players"].to_string())
            );
            match core::event_list(&conn, Some(&name), None, None) {
                Ok(list) => {
                    body.push_str("<h2>Events</h2><table><tr><th>Event</th><th>Season</th><th>Number</th><th>Format</th><th>Status</th></tr>");
                    if let Some(evs) = list["events"].as_array() {
                        for ev in evs {
                            let en = ev["name"].as_str().unwrap_or("");
                            body.push_str(&format!(
                                "<tr><td><a href=\"/event.php?name={}\">{}</a></td><td>{}</td><td>{}</td><td>{}</td><td>active={} finalized={}</td></tr>",
                                esc(en), esc(en), ev["season"], ev["number"], esc(ev["format"].as_str().unwrap_or("")), ev["active"], ev["finalized"]
                            ));
                        }
                    }
                    body.push_str("</table>");
                }
                Err(e) => return e.into_response(),
            }
            body.push_str(&format!("<p><a href=\"/api/series/{0}\">JSON</a> · <a href=\"/api/series/{0}/standings\">Season standings</a></p>", esc(&name)));
            page_shell(&format!("Series {}", s["name"].as_str().unwrap_or("")), &body)
        }
        Err(e) => e.into_response(),
    }
}

async fn page_series_php(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let name = q.get("series").or_else(|| q.get("name")).cloned().unwrap_or_default();
    page_series(State(state), AxPath(name)).await
}

async fn page_standings_php(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let name = q.get("event").or_else(|| q.get("name")).cloned().unwrap_or_default();
    page_event(State(state), AxPath(name)).await
}

async fn page_report_php(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let match_id = q.get("match_id").and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
    let conn = state.db.lock().unwrap();
    // Verify the match exists if possible.
    let exists: i64 = conn
        .query_row("SELECT COUNT(*) FROM matches WHERE id=?1", rusqlite::params![match_id], |r| r.get(0))
        .unwrap_or(0);
    if match_id > 0 && exists == 0 {
        return PortErr::not_found(format!("Match {match_id} not found")).into_response();
    }
    let body = format!(
        "<h2>Submit match result</h2>\
         <form id=\"reportForm\"><input id=\"matchId\" type=\"number\" value=\"{match_id}\" placeholder=\"match id\">\
         <select id=\"player\"><option value=\"a\">player a</option><option value=\"b\">player b</option></select>\
         <select id=\"result\"><option value=\"W20\">W20</option><option value=\"W21\">W21</option>\
         <option value=\"L20\">L20</option><option value=\"L21\">L21</option><option value=\"D\">D</option></select>\
         <button>Report result</button></form><pre id=\"out\"></pre>\
         <script>document.getElementById('reportForm').onsubmit=async e=>{{e.preventDefault();\
         const id=document.getElementById('matchId').value;\
         const r=await fetch('/api/match/'+id+'/report',{{method:'POST',headers:{{'Content-Type':'application/json'}},\
         body:JSON.stringify({{player:document.getElementById('player').value,result:document.getElementById('result').value}})}});\
         document.getElementById('out').textContent=await r.text();}};</script>"
    );
    page_shell("Report Match Result", &body)
}

// Needed for the route table's post import style.
use axum::routing::post;
