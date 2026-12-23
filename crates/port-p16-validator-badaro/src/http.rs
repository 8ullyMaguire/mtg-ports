//! P16 — HTTP API, embedded UI and shared port-ui assets.

use crate::core;
use crate::{ui_asset_count, PortErr, UiAssets, PORT_ID};
use axum::body::Bytes;
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, HeaderValue, Method, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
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
    eprintln!("{PORT_ID} listening on http://{bound}");
    axum::serve(listener, router(state)).await?;
    Ok(())
}

fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/api/formats", get(http_formats))
        .route("/api/formats/{id}", get(http_format_show))
        .route("/api/formats/{id}/legality", get(http_card_check))
        .route("/api/cards", get(http_cards))
        .route("/api/validate", post(http_validate))
        .route("/api/validate/cardlist", post(http_validate_cardlist))
        .route("/api/import/format", post(http_import_format))
        .route("/api/import/cards", post(http_import_cards))
        .route("/api/export", get(http_export))
        .route("/api/provenance", get(http_provenance))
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

fn body_map(body: &Bytes) -> Result<Map<String, Value>, PortErr> {
    if body.is_empty() {
        return Ok(Map::new());
    }
    let v: Value = serde_json::from_slice(body)
        .map_err(|e| PortErr::bad_code("bad_request", format!("invalid json body: {e}")))?;
    match v {
        Value::Object(m) => Ok(m),
        _ => Err(PortErr::bad_code("bad_request", "json body must be an object")),
    }
}

fn param(m: &Map<String, Value>, q: &HashMap<String, String>, key: &str) -> Option<String> {
    if let Some(v) = m.get(key) {
        match v {
            Value::String(s) => return Some(s.clone()),
            Value::Null => return None,
            other => return Some(other.to_string()),
        }
    }
    q.get(key).cloned()
}

async fn healthz(State(state): State<AppState>) -> Json<Value> {
    let conn = state.db.lock().unwrap();
    Json(core::healthz_payload(&conn, &state.data_dir, ui_asset_count()))
}

async fn http_formats(State(state): State<AppState>) -> Response {
    let conn = state.db.lock().unwrap();
    respond(core::formats_list(&conn))
}

async fn http_format_show(State(state): State<AppState>, AxPath(id): AxPath<String>) -> Response {
    let conn = state.db.lock().unwrap();
    respond(core::format_show(&conn, &id))
}

async fn http_card_check(
    State(state): State<AppState>,
    AxPath(id): AxPath<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let conn = state.db.lock().unwrap();
    let card = match q.get("card").filter(|s| !s.is_empty()) {
        Some(c) => c.clone(),
        None => return PortErr::bad_code("bad_request", "missing argument 'card'").into_response(),
    };
    let quantity = match q.get("quantity") {
        Some(raw) => match raw.parse::<i64>() {
            Ok(n) => n,
            Err(_) => return PortErr::bad_code("bad_request", "invalid quantity").into_response(),
        },
        None => 1,
    };
    respond(core::card_check(&conn, &id, &card, quantity, q.get("set").map(|s| s.as_str())))
}

async fn http_cards(State(state): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Response {
    let conn = state.db.lock().unwrap();
    respond(core::cards_list(
        &conn,
        q.get("q").map(|s| s.as_str()),
        q.get("format").map(|s| s.as_str()),
    ))
}

async fn http_validate(State(state): State<AppState>, body: Bytes) -> Response {
    let conn = state.db.lock().unwrap();
    let m = match body_map(&body) {
        Ok(m) => m,
        Err(e) => return e.into_response(),
    };
    let q = HashMap::new();
    let r = (|| {
        let format = param(&m, &q, "format")
            .or_else(|| param(&m, &q, "format_id"))
            .filter(|s| !s.is_empty())
            .ok_or_else(|| PortErr::bad_code("bad_request", "missing argument 'format'"))?;
        let deck = if let Some(d) = param(&m, &q, "decklist") {
            d
        } else {
            let main = param(&m, &q, "maindeck");
            let side = param(&m, &q, "sideboard");
            if main.is_none() && side.is_none() {
                return Err(PortErr::bad_code("bad_request", "missing argument 'decklist'"));
            }
            let mut text = main.unwrap_or_default();
            if let Some(sb) = side {
                if !sb.trim().is_empty() {
                    text.push_str("\nSideboard\n");
                    text.push_str(&sb);
                }
            }
            text
        };
        core::validate_deck(&conn, &format, &deck)
    })();
    respond(r)
}

async fn http_validate_cardlist(State(state): State<AppState>, body: Bytes) -> Response {
    let conn = state.db.lock().unwrap();
    let m = match body_map(&body) {
        Ok(m) => m,
        Err(e) => return e.into_response(),
    };
    let q = HashMap::new();
    let r = (|| {
        let format = param(&m, &q, "format")
            .or_else(|| param(&m, &q, "format_id"))
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| PortErr::bad_code("bad_request", "missing argument 'format'"))?;
        let decklist = param(&m, &q, "decklist")
            .ok_or_else(|| PortErr::bad_code("bad_request", "missing argument 'decklist'"))?;
        core::validate_cardlist(&conn, &format, &decklist)
    })();
    respond(r)
}

async fn http_import_format(State(state): State<AppState>, body: Bytes) -> Response {
    let conn = state.db.lock().unwrap();
    let m = match body_map(&body) {
        Ok(m) => m,
        Err(e) => return e.into_response(),
    };
    let r = (|| {
        if let Some(path) = m.get("path").and_then(|v| v.as_str()) {
            return core::import_formats_file(&conn, &state.data_dir, std::path::Path::new(path));
        }
        if let Some(def) = m.get("definition") {
            return core::import_formats_value(&conn, &state.data_dir, def);
        }
        if m.contains_key("id") && m.contains_key("sets") {
            return core::import_formats_value(&conn, &state.data_dir, &Value::Object(m));
        }
        Err(PortErr::bad_code(
            "bad_request",
            "provide 'path' or a format 'definition' object/array",
        ))
    })();
    respond(r)
}

async fn http_import_cards(State(state): State<AppState>, body: Bytes) -> Response {
    let conn = state.db.lock().unwrap();
    let m = match body_map(&body) {
        Ok(m) => m,
        Err(e) => return e.into_response(),
    };
    let r = (|| {
        if let Some(path) = m.get("path").and_then(|v| v.as_str()) {
            return core::import_cards_file(&conn, &state.data_dir, std::path::Path::new(path));
        }
        if let Some(cards) = m.get("cards") {
            return core::import_cards_value(&conn, &state.data_dir, cards);
        }
        Err(PortErr::bad_code("bad_request", "provide 'path' or a 'cards' array"))
    })();
    respond(r)
}

async fn http_export(State(state): State<AppState>) -> Response {
    let conn = state.db.lock().unwrap();
    respond(core::export_snapshot(&conn))
}

async fn http_provenance(State(state): State<AppState>) -> Response {
    respond(core::provenance_records(&state.data_dir))
}

async fn ui_index() -> Response {
    let html = UiAssets::get_asset("index.html")
        .map(|(_, b)| String::from_utf8_lossy(&b).to_string())
        .unwrap_or_else(|| "<h1>Badaro validator port (P16)</h1>".to_string());
    Html(html).into_response()
}

async fn ui_asset(AxPath(path): AxPath<String>) -> Response {
    if let Some((mime, bytes)) = UiAssets::get_asset(&path) {
        let mut resp = (StatusCode::OK, bytes).into_response();
        resp.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_str(&mime).unwrap_or(HeaderValue::from_static("application/octet-stream")),
        );
        return resp;
    }
    if let Some((mime, bytes)) = port_ui::get(&path) {
        let mut resp = (StatusCode::OK, bytes).into_response();
        resp.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_str(&mime).unwrap_or(HeaderValue::from_static("application/octet-stream")),
        );
        return resp;
    }
    (StatusCode::NOT_FOUND, Json(json!({"error": "not_found"}))).into_response()
}

async fn fallback(method: Method, uri: axum::http::Uri) -> Response {
    let path = uri.path();
    if path.starts_with("/api") {
        (
            StatusCode::NOT_FOUND,
            Json(json!({
                "error": "not_found",
                "message": format!("no route for {method} {path}"),
                "path": path,
                "method": method.to_string(),
                "success": false
            })),
        )
            .into_response()
    } else {
        (
            StatusCode::NOT_FOUND,
            Html(format!(
                "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>404</title></head>\
                 <body><h1>404 not found</h1><p>No route for {path}</p><p><a href=\"/\">Validator</a></p></body></html>"
            )),
        )
            .into_response()
    }
}
