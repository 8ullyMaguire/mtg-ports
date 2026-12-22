//! P13 — HTTP JSON API, legacy Best-MTG-Deck page routes and embedded UI.

use crate::core::{self, FormatOpts};
use crate::{PortErr, UiAssets, PORT_ID};
use axum::body::Bytes;
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, HeaderValue, StatusCode, Uri};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use port_core::health_payload;
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap};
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
    eprintln!("port-p13-best-mtg-deck listening on http://{bound}");
    axum::serve(listener, router(state)).await?;
    Ok(())
}

fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/", get(ui_index))
        .route("/assets/{*path}", get(ui_asset))
        .route("/api/formats", get(http_formats))
        .route("/api/formats/{format}", get(http_format))
        .route("/api/formats/{format}/decks/{deck}", get(http_deck))
        .route("/api/formats/{format}/decks/{deck}/mtga", get(http_deck_mtga))
        .route("/api/collection/parse", post(http_collection_parse))
        .route("/api/collection/value", post(http_collection_value))
        .route("/api/collection/complete", post(http_collection_complete))
        .route("/api/collections", get(http_collections).post(http_collection_save))
        .route("/api/collections/{id}", get(http_collection_get))
        .route("/api/collections/{id}/complete", get(http_collection_complete_get))
        .route("/api/deck/parse", post(http_deck_parse))
        .route("/api/deck/format", post(http_deck_format))
        .route("/api/cards", get(http_cards).post(http_cards_import))
        .route("/api/cards/{name}", get(http_card_show))
        .route("/api/provenance", get(http_provenance))
        .route("/api", any(api_not_found))
        .route("/api/{*rest}", any(api_not_found))
        // Legacy Best-MTG-Deck page routes.
        .route("/sign", get(page_sign))
        .route("/value", get(page_value))
        .route("/value_result", post(page_value_result))
        .route("/decklist_formatter", get(page_formatter).post(page_formatter_post))
        .route("/calc", get(page_calc_query))
        .route("/calc/{format}/{deck}/{currency}", get(page_calc_path))
        .route("/download1.3", get(page_download))
        .route("/{format}/{currency}", get(page_format).post(page_format_post))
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
        HeaderValue::from_str(content_type)
            .unwrap_or(HeaderValue::from_static("text/plain; charset=utf-8")),
    );
    resp
}

fn json_body(body: &Bytes) -> Result<Map<String, Value>, PortErr> {
    if body.is_empty() {
        return Ok(Map::new());
    }
    let v: Value =
        serde_json::from_slice(body).map_err(|e| PortErr::bad(format!("invalid json body: {e}")))?;
    match v {
        Value::Object(m) => Ok(m),
        _ => Err(PortErr::bad("json body must be an object")),
    }
}

fn req_str(m: &Map<String, Value>, key: &str) -> Result<String, PortErr> {
    m.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| PortErr::bad(format!("bad_request: missing string field '{key}'")))
}

fn opt_str(m: &Map<String, Value>, key: &str) -> Option<String> {
    m.get(key).and_then(|v| v.as_str()).map(|s| s.to_string())
}

fn opt_bool(m: &Map<String, Value>, key: &str, default: bool) -> bool {
    m.get(key).and_then(|v| v.as_bool()).unwrap_or(default)
}

fn form_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
                if let Some(h) = hex.and_then(|s| u8::from_str_radix(s, 16).ok()) {
                    out.push(h);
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
    String::from_utf8_lossy(&out).to_string()
}

fn parse_form(bytes: &[u8]) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let text = String::from_utf8_lossy(bytes);
    for pair in text.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        map.insert(form_decode(k), form_decode(v));
    }
    map
}

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char)
            }
            b => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn page(title: &str, body: &str) -> Html<String> {
    Html(format!(
        "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>{}</title><style>body{{max-width:1040px;margin:0 auto;padding:1rem;font-family:system-ui,sans-serif;line-height:1.4}}textarea{{width:100%;min-height:8rem}}table{{border-collapse:collapse;width:100%}}th,td{{border:1px solid #8886;padding:.35rem .5rem;text-align:left}}pre{{white-space:pre-wrap;background:#8881;padding:.7rem}}.small{{font-size:.9em;opacity:.8}}</style></head><body><nav><a href=\"/\">P13 Best-MTG-Deck</a> · <a href=\"/sign\">Collection</a> · <a href=\"/value\">Value</a> · <a href=\"/decklist_formatter\">Formatter</a> · <a href=\"/api/formats\">API</a> · <a href=\"/healthz\">health</a></nav><h1>{}</h1>{}<footer class=\"small\">Fixtures only · clean-room Best-MTG-Deck (Apache-2.0) parity port · <a href=\"/api/provenance\">provenance</a></footer></body></html>",
        html_escape(title),
        html_escape(title),
        body
    ))
}

fn not_found_page(message: &str) -> Response {
    let body = format!(
        "<p>The requested URL was not found on the server</p><p>{}</p><p><a href=\"/\">home</a></p>",
        html_escape(message)
    );
    (StatusCode::NOT_FOUND, page("Not found", &body)).into_response()
}

fn page_error(message: &str) -> Response {
    not_found_page(message)
}

fn page_currency(raw: &str) -> Option<(&'static str, &'static str)> {
    match raw {
        "€" | "eur" => Some(("eur", "€")),
        "$" | "usd" => Some(("usd", "$")),
        "mtga" => Some(("eur", "mtga")),
        _ => None,
    }
}

fn collection_for_query(
    conn: &Connection,
    q: &HashMap<String, String>,
) -> Result<BTreeMap<String, i64>, PortErr> {
    let key = q
        .get("collection")
        .or_else(|| q.get("collection_id"))
        .cloned();
    if let Some(id_str) = key {
        if let Ok(id) = id_str.trim().parse::<i64>() {
            return core::collection_cards_by_id(conn, id);
        }
    }
    Ok(core::basic_lands_collection())
}

// ---------------------------------------------------------------------------
// Embedded UI and health
// ---------------------------------------------------------------------------

async fn healthz(State(state): State<AppState>) -> Json<Value> {
    let conn = state.db.lock().unwrap();
    Json(health_payload(
        PORT_ID,
        json!({
            "cards": core::card_count(&conn),
            "formats": core::format_count(&conn),
            "decks": core::deck_count(&conn),
            "collections": core::collection_count(&conn),
            "ui_assets": UiAssets::iter().count(),
            "shared_ui_assets": port_ui::asset_count(),
            "api": "/api",
            "currencies": ["usd", "eur"],
            "fixtures": "embedded",
        }),
    ))
}

async fn ui_index() -> Response {
    match UiAssets::get_asset("index.html") {
        Some((mime, bytes)) => {
            let mut resp = (StatusCode::OK, bytes).into_response();
            resp.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_str(&mime).unwrap_or(HeaderValue::from_static("text/html")),
            );
            resp
        }
        None => (StatusCode::INTERNAL_SERVER_ERROR, "embedded UI missing").into_response(),
    }
}

async fn ui_asset(AxPath(path): AxPath<String>) -> Response {
    match UiAssets::get_asset(&path) {
        Some((mime, bytes)) => {
            let mut resp = (StatusCode::OK, bytes).into_response();
            resp.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_str(&mime).unwrap_or(HeaderValue::from_static("application/octet-stream")),
            );
            resp
        }
        None => (StatusCode::NOT_FOUND, "not_found").into_response(),
    }
}

// ---------------------------------------------------------------------------
// JSON API
// ---------------------------------------------------------------------------

async fn http_formats(State(state): State<AppState>) -> Response {
    let conn = state.db.lock().unwrap();
    respond(core::list_formats(&conn))
}

async fn http_format(
    State(state): State<AppState>,
    AxPath(format): AxPath<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let result = (|| -> Result<Value, PortErr> {
        let conn = state.db.lock().unwrap();
        let collection = collection_for_query(&conn, &q)?;
        let currency = core::normalize_currency(q.get("currency").map(String::as_str).unwrap_or("eur"))?;
        let sort = q.get("sort").map(String::as_str).unwrap_or("value");
        core::complete_format(&conn, &format, &collection, currency, sort)
    })();
    respond(result)
}

async fn http_deck(
    State(state): State<AppState>,
    AxPath((format, deck)): AxPath<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let result = (|| -> Result<Value, PortErr> {
        let conn = state.db.lock().unwrap();
        let collection = collection_for_query(&conn, &q)?;
        let currency = core::normalize_currency(q.get("currency").map(String::as_str).unwrap_or("eur"))?;
        core::deck_detail(&conn, &format, &deck, &collection, currency)
    })();
    respond(result)
}

async fn http_deck_mtga(
    State(state): State<AppState>,
    AxPath((format, deck)): AxPath<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let result = (|| -> Result<String, PortErr> {
        let conn = state.db.lock().unwrap();
        let collection = collection_for_query(&conn, &q)?;
        let detail = core::deck_detail(&conn, &format, &deck, &collection, "eur")?;
        Ok(detail["mtga"].as_str().unwrap_or("").to_string())
    })();
    match result {
        Ok(content) => {
            let mut resp = text_response(content, "text/plain; charset=utf-8");
            resp.headers_mut().insert(
                header::CONTENT_DISPOSITION,
                HeaderValue::from_static("inline; filename=\"deck-mtga.txt\""),
            );
            resp
        }
        Err(e) => e.into_response(),
    }
}

async fn http_collection_parse(State(_state): State<AppState>, body: Bytes) -> Response {
    let result = (|| -> Result<Value, PortErr> {
        let m = json_body(&body)?;
        let text = req_str(&m, "text")?;
        let add_basics = opt_bool(&m, "add_basics", true);
        let map = core::parse_collection(&text, add_basics).map_err(PortErr::bad)?;
        let (total, different) = core::collection_totals(&map);
        Ok(json!({
            "collection": map,
            "cards": map,
            "total_copies": total,
            "different_cards": different,
            "add_basics": add_basics,
        }))
    })();
    respond(result)
}

async fn http_collection_value(State(state): State<AppState>, body: Bytes) -> Response {
    let result = (|| -> Result<Value, PortErr> {
        let m = json_body(&body)?;
        let text = req_str(&m, "text")?;
        let add_basics = opt_bool(&m, "add_basics", true);
        let currency = core::normalize_currency(opt_str(&m, "currency").as_deref().unwrap_or("eur"))?;
        let map = core::parse_collection(&text, add_basics).map_err(PortErr::bad)?;
        let conn = state.db.lock().unwrap();
        core::value_collection(&conn, &map, currency)
    })();
    respond(result)
}

async fn http_collection_complete(State(state): State<AppState>, body: Bytes) -> Response {
    let result = (|| -> Result<Value, PortErr> {
        let m = json_body(&body)?;
        let text = req_str(&m, "text")?;
        let add_basics = opt_bool(&m, "add_basics", true);
        let currency = core::normalize_currency(opt_str(&m, "currency").as_deref().unwrap_or("eur"))?;
        let sort = opt_str(&m, "sort").unwrap_or_else(|| "value".into());
        let format = opt_str(&m, "format");
        let map = core::parse_collection(&text, add_basics).map_err(PortErr::bad)?;
        let conn = state.db.lock().unwrap();
        core::complete_option(&conn, &map, format.as_deref(), currency, &sort)
    })();
    respond(result)
}

async fn http_collections(State(state): State<AppState>) -> Response {
    let conn = state.db.lock().unwrap();
    respond(core::list_collections(&conn))
}

async fn http_collection_save(State(state): State<AppState>, body: Bytes) -> Response {
    let result = (|| -> Result<Value, PortErr> {
        let m = json_body(&body)?;
        let name = req_str(&m, "name")?;
        let text = req_str(&m, "text")?;
        let add_basics = opt_bool(&m, "add_basics", true);
        let conn = state.db.lock().unwrap();
        core::save_collection(&conn, &name, &text, add_basics)
    })();
    match result {
        Ok(v) => (StatusCode::CREATED, Json(v)).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn http_collection_get(
    State(state): State<AppState>,
    AxPath(id): AxPath<i64>,
) -> Response {
    let conn = state.db.lock().unwrap();
    respond(core::get_collection(&conn, id))
}

async fn http_collection_complete_get(
    State(state): State<AppState>,
    AxPath(id): AxPath<i64>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let result = (|| -> Result<Value, PortErr> {
        let conn = state.db.lock().unwrap();
        let collection = core::collection_cards_by_id(&conn, id)?;
        let currency = core::normalize_currency(q.get("currency").map(String::as_str).unwrap_or("eur"))?;
        let sort = q.get("sort").map(String::as_str).unwrap_or("value");
        core::complete_option(&conn, &collection, q.get("format").map(String::as_str), currency, sort)
    })();
    respond(result)
}

async fn http_deck_parse(State(state): State<AppState>, body: Bytes) -> Response {
    let result = (|| -> Result<Value, PortErr> {
        let m = json_body(&body)?;
        let text = req_str(&m, "text")?;
        let conn = state.db.lock().unwrap();
        core::parse_deck_json(&conn, &text)
    })();
    respond(result)
}

async fn http_deck_format(State(state): State<AppState>, body: Bytes) -> Response {
    let result = (|| -> Result<Value, PortErr> {
        let m = json_body(&body)?;
        let text = req_str(&m, "text")?;
        let opts = FormatOpts {
            deck_name: opt_str(&m, "deck_name").unwrap_or_default(),
            player_name: opt_str(&m, "player_name").unwrap_or_default(),
            event_name: opt_str(&m, "event_name").unwrap_or_default(),
            role: opt_str(&m, "role").unwrap_or_default(),
            note: opt_str(&m, "note").unwrap_or_default(),
        };
        let conn = state.db.lock().unwrap();
        core::format_deck(&conn, &text, &opts)
    })();
    respond(result)
}

async fn http_cards(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let conn = state.db.lock().unwrap();
    respond(core::list_cards(&conn, q.get("q").map(String::as_str)))
}

async fn http_cards_import(State(state): State<AppState>, body: Bytes) -> Response {
    let result = (|| -> Result<Value, PortErr> {
        let conn = state.db.lock().unwrap();
        core::import_cards_payload(&conn, &state.data_dir, "http:/api/cards", &body)
    })();
    respond(result)
}

async fn http_card_show(State(state): State<AppState>, AxPath(name): AxPath<String>) -> Response {
    let result = (|| -> Result<Value, PortErr> {
        let conn = state.db.lock().unwrap();
        let card = core::get_card(&conn, &name)?
            .ok_or_else(|| PortErr::not_found(format!("not_found: card '{name}' does not exist")))?;
        Ok(card.to_json())
    })();
    respond(result)
}

async fn http_provenance(State(state): State<AppState>) -> Json<Value> {
    Json(core::list_provenance(&state.data_dir))
}

// ---------------------------------------------------------------------------
// Legacy page routes
// ---------------------------------------------------------------------------

async fn page_sign() -> Html<String> {
    let body = r#"<p>Insert a collection list (one card per line: <code>4 Lightning Bolt</code>, <code>1x Island</code>, <code>1 Name (MTGA) 333</code>). Basic lands are added automatically unless disabled in the API.</p>
<form method="post" action="/Standard/%E2%82%AC"><label for="comment">Collection</label><textarea id="comment" name="comment">4 Lightning Bolt
4 Mountain</textarea><button type="submit">Show decks</button></form>
<p class="small">Supported format tiers: Standard, Modern, Pioneer, Pauper, Legacy, Vintage, Commander, Commander 1v1, Historic, Brawl, Historic Brawl, Penny, Cube.</p>"#;
    page("Best-MTG-Deck — insert collection", body)
}

async fn page_format(
    State(state): State<AppState>,
    AxPath((format_name, currency_raw)): AxPath<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    render_format_page(&state, &format_name, &currency_raw, None, &q)
}

async fn page_format_post(
    State(state): State<AppState>,
    AxPath((format_name, currency_raw)): AxPath<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    let form = parse_form(&body);
    let comment = form.get("comment").cloned().unwrap_or_default();
    render_format_page(&state, &format_name, &currency_raw, Some(&comment), &q)
}

fn render_format_page(
    state: &AppState,
    format_name: &str,
    currency_raw: &str,
    posted_comment: Option<&str>,
    q: &HashMap<String, String>,
) -> Response {
    let Some((cur_code, symbol)) = page_currency(currency_raw) else {
        return not_found_page("The url you inserted does not exist.");
    };
    let conn = state.db.lock().unwrap();
    let fmt = match core::resolve_format(&conn, format_name) {
        Ok(f) => f,
        Err(e) => return not_found_page(&format!("{format_name} does not exist. {}", e.message)),
    };
    let collection = if let Some(comment) = posted_comment {
        match core::parse_collection(comment, true) {
            Ok(c) => c,
            Err(e) => return page_error(&e.replace('\n', " ")),
        }
    } else {
        match collection_for_query(&conn, q) {
            Ok(c) => c,
            Err(e) => return e.into_response(),
        }
    };
    let data = match core::complete_format(&conn, &fmt.name, &collection, cur_code, "value") {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let (total, different) = core::collection_totals(&collection);
    let mut rows = String::new();
    for d in data["decks"].as_array().cloned().unwrap_or_default() {
        let deck = d["name"].as_str().unwrap_or("");
        let href = format!(
            "/calc/{}/{}/{}",
            url_encode(&fmt.name),
            url_encode(deck),
            url_encode(currency_raw)
        );
        let wc = d["wc"]
            .as_object()
            .map(|m| {
                m.iter()
                    .map(|(k, v)| format!("{k}: {}", v.as_i64().unwrap_or(0)))
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_else(|| "-".into());
        rows.push_str(&format!(
            "<tr><td><a href=\"{}\">{}</a></td><td>{}%</td><td>{}</td><td>{}</td><td>{}/{} {}</td><td>{}</td></tr>",
            href,
            html_escape(deck),
            d["value"],
            d["tot_price"],
            d["your_price"],
            d["cards_needed"],
            d["cards_total"],
            symbol,
            html_escape(&wc)
        ));
    }
    let post_note = if posted_comment.is_some() {
        format!("<p>Collection parsed: {total} cards, {different} different cards.</p>")
    } else {
        String::new()
    };
    let action = format!("/{}/{}", url_encode(&fmt.name), url_encode(currency_raw));
    let body = format!(
        r#"{}<p>Format: <strong>{}</strong> {}</p>
<form method="post" action="{}"><label for="comment">Collection</label><textarea id="comment" name="comment" placeholder="4 Lightning Bolt&#10;1x Island"></textarea><button type="submit">Recalculate costs</button></form>
<table><thead><tr><th>Deck</th><th>Value owned</th><th>Total price ({})</th><th>Cost to complete ({})</th><th>Cards needed</th><th>Wildcards needed</th></tr></thead><tbody>{}</tbody></table>
<p class="small">Sorted by value owned (upstream get_db default). Use the JSON API for cheapest-first ranking.</p>"#,
        post_note,
        html_escape(&fmt.name),
        if fmt.arena { "(MTGA Arena wildcards)" } else { "" },
        action,
        symbol,
        symbol,
        rows
    );
    page(&format!("Best-MTG-Deck — {}", fmt.name), &body).into_response()
}

fn render_calc(
    state: &AppState,
    format_name: &str,
    deck_name: &str,
    currency_raw: &str,
    q: &HashMap<String, String>,
) -> Response {
    let Some((cur_code, symbol)) = page_currency(currency_raw) else {
        return not_found_page("The url you inserted does not exist.");
    };
    let conn = state.db.lock().unwrap();
    let collection = match collection_for_query(&conn, q) {
        Ok(c) => c,
        Err(e) => return e.into_response(),
    };
    let detail = match core::deck_detail(&conn, format_name, deck_name, &collection, cur_code) {
        Ok(d) => d,
        Err(e) => return page_error(&format!("{} does not contain {} or does not exist. {}", format_name, deck_name, e.message)),
    };
    let mut main_rows = String::new();
    for line in detail["list"].as_array().cloned().unwrap_or_default() {
        main_rows.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            html_escape(line["name"].as_str().unwrap_or("")),
            line["copies_total"],
            line["copies_owned"],
            line["copies_missing"],
            line["price_for_you"],
            line["tot_price"]
        ));
    }
    let mut side_rows = String::new();
    for line in detail["list_side"].as_array().cloned().unwrap_or_default() {
        side_rows.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            html_escape(line["name"].as_str().unwrap_or("")),
            line["copies_total"],
            line["copies_owned"],
            line["copies_missing"],
            line["price_for_you"],
            line["tot_price"]
        ));
    }
    let side_section = if side_rows.is_empty() {
        String::new()
    } else {
        format!(
            "<h3>Sideboard</h3><table><thead><tr><th>Card</th><th>Copies</th><th>Owned</th><th>Missing</th><th>Cost for you ({})</th><th>Total ({})</th></tr></thead><tbody>{}</tbody></table>",
            symbol, symbol, side_rows
        )
    };
    let mtga_section = if detail["arena"].as_bool().unwrap_or(false) {
        let wc = detail["wc"]
            .as_object()
            .map(|m| {
                m.iter()
                    .map(|(k, v)| format!("{} {}", v.as_i64().unwrap_or(0), k))
                    .collect::<Vec<_>>()
                    .join("<br>")
            })
            .unwrap_or_default();
        format!(
            "<section><h3>MTGA</h3><h4>You need wildcards</h4><p>{}</p><h4>Deck list in plain text</h4><pre>{}</pre></section>",
            wc,
            html_escape(detail["mtga"].as_str().unwrap_or(""))
        )
    } else {
        format!(
            "<section><h3>Plain-text deck list</h3><pre>{}</pre></section>",
            html_escape(detail["mtga"].as_str().unwrap_or(""))
        )
    };
    let body = format!(
        r#"<p><a href="/{}/{}">← {}</a></p>
<p>Format: <strong>{}</strong> · Value owned: <strong>{}%</strong> · Total: <strong>{}</strong> · Cost to complete: <strong>{}</strong> · Cards needed: <strong>{}/{}</strong></p>
<h3>Main Deck</h3>
<table><thead><tr><th>Card</th><th>Copies</th><th>Owned</th><th>Missing</th><th>Cost for you ({})</th><th>Total ({})</th></tr></thead><tbody>{}</tbody></table>
{}{}"#,
        url_encode(&detail["format"].as_str().unwrap_or("")),
        url_encode(currency_raw),
        html_escape(&detail["format"].as_str().unwrap_or("")),
        html_escape(&detail["format"].as_str().unwrap_or("")),
        detail["value"],
        detail["tot_price"],
        detail["your_price"],
        detail["cards_needed"],
        detail["cards_total"],
        symbol,
        symbol,
        main_rows,
        side_section,
        mtga_section
    );
    page(&format!("Best-MTG-Deck — {}", deck_name), &body).into_response()
}

async fn page_calc_path(
    State(state): State<AppState>,
    AxPath((format, deck, currency)): AxPath<(String, String, String)>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    render_calc(&state, &format, &deck, &currency, &q)
}

async fn page_calc_query(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let format = q.get("format").cloned().unwrap_or_default();
    let deck = q.get("deck").cloned().unwrap_or_default();
    let currency = q.get("currency").cloned().unwrap_or_else(|| "€".into());
    if format.is_empty() || deck.is_empty() {
        return not_found_page("The requested URL was not found on the server");
    }
    render_calc(&state, &format, &deck, &currency, &q)
}

async fn page_value() -> Html<String> {
    let body = r#"<p>Calculate the value of a collection. Basic lands are not auto-added on this page (upstream /value_result behavior).</p>
<form method="post" action="/value_result"><label for="comment">Collection</label><textarea id="comment" name="comment">4 Lightning Bolt
1 Unknown Card</textarea><label><input type="checkbox" name="dollars" value="on"> USD ($) instead of EUR (€)</label><button type="submit">Evaluate</button></form>"#;
    page("Best-MTG-Deck — collection value", body)
}

async fn page_value_result(State(state): State<AppState>, body: Bytes) -> Response {
    let form = parse_form(&body);
    let comment = form.get("comment").cloned().unwrap_or_default();
    let collection = match core::parse_collection(&comment, false) {
        Ok(c) => c,
        Err(e) => return page_error(&e.replace('\n', " ")),
    };
    let currency = if form.contains_key("dollars") { "usd" } else { "eur" };
    let symbol = if currency == "usd" { "$" } else { "€" };
    let conn = state.db.lock().unwrap();
    let value = match core::value_collection(&conn, &collection, currency) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let mut rows = String::new();
    for r in value["recognized"].as_array().cloned().unwrap_or_default() {
        rows.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            html_escape(r["name"].as_str().unwrap_or("")),
            r["copies"],
            r["price"],
            r["tot_price"]
        ));
    }
    let unrec = value["unrecognized"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str())
                .map(html_escape)
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    let body = format!(
        r#"<p>Total copies: <strong>{}</strong> · Different cards: <strong>{}</strong> · Total value: <strong>{}{}</strong></p>
<table><thead><tr><th>Card</th><th>Copies</th><th>Price ({})</th><th>Total ({})</th></tr></thead><tbody>{}</tbody></table>
<p>Unrecognized: {}</p>"#,
        value["tot_copies"],
        value["different_cards"],
        symbol,
        value["tot_value"],
        symbol,
        symbol,
        rows,
        if unrec.is_empty() { "-".to_string() } else { unrec }
    );
    page("Best-MTG-Deck — collection value result", &body).into_response()
}

async fn page_formatter() -> Html<String> {
    let body = r#"<p>Parse and format a deck list into forum BBCode + HTML, grouped by card type with upstream ordering.</p>
<form method="post" action="/decklist_formatter">
<label for="deck_list">Deck list</label><textarea id="deck_list" name="deck_list">4 Lightning Bolt
2 Mountain
1 Solitude
Sideboard
1 Lava Spike</textarea>
<label for="deck_name">Deck name</label><input id="deck_name" name="deck_name" value="">
<label for="player_name">Player</label><input id="player_name" name="player_name" value="">
<label for="event_name">Event</label><input id="event_name" name="event_name" value="">
<label for="player_role">Role</label><select id="player_role" name="player_role"><option value="">-</option><option value="Winner">Winner</option><option value="Finalist">Finalist</option><option value="Top 4">Top 4</option><option value="Top 8">Top 8</option><option value="Top 16">Top 16</option></select>
<label for="note_redazione">Note Redazione</label><input id="note_redazione" name="note_redazione" value="">
<button type="submit">Format</button></form>"#;
    page("Best-MTG-Deck — decklist formatter", body)
}

async fn page_formatter_post(State(state): State<AppState>, body: Bytes) -> Response {
    let form = parse_form(&body);
    let text = form.get("deck_list").cloned().unwrap_or_default();
    let opts = FormatOpts {
        deck_name: form.get("deck_name").cloned().unwrap_or_default(),
        player_name: form.get("player_name").cloned().unwrap_or_default(),
        event_name: form.get("event_name").cloned().unwrap_or_default(),
        role: form.get("player_role").cloned().unwrap_or_default(),
        note: form.get("note_redazione").cloned().unwrap_or_default(),
    };
    let conn = state.db.lock().unwrap();
    let out = match core::format_deck(&conn, &text, &opts) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let bbcode = out["bbcode"].as_str().unwrap_or("");
    let html_deck = out["html"].as_str().unwrap_or("");
    let mistakes = out["mistakes"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|m| {
                    format!(
                        "<li>{} — {}</li>",
                        html_escape(m["line"].as_str().unwrap_or("")),
                        html_escape(m["reason"].as_str().unwrap_or("invalid"))
                    )
                })
                .collect::<Vec<_>>()
                .join("")
        })
        .unwrap_or_default();
    let body = format!(
        r#"<p><a href="/decklist_formatter">← formatter</a></p>
<h2>BBCode</h2><pre id="bbcode_out">{}</pre>
<h2>HTML preview</h2><div id="html_out">{}</div>
<h2>Mistakes ({})</h2><ul>{}</ul>
<h2>Parsed lines</h2><pre>{}</pre>"#,
        html_escape(bbcode),
        html_deck,
        out["mistakes"].as_array().map(|a| a.len()).unwrap_or(0),
        mistakes,
        html_escape(&serde_json::to_string_pretty(&out["lines"]).unwrap_or_default())
    );
    page("Best-MTG-Deck — formatted deck", &body).into_response()
}

async fn page_download() -> Response {
    (
        StatusCode::NOT_FOUND,
        page(
            "Not ported",
            "<p>The proprietary Windows exporter executable (OrensMTGA-EasyExporter) is not ported. Use the MTGA plain-text export at <code>/api/formats/{format}/decks/{deck}/mtga</code>.</p>",
        ),
    )
        .into_response()
}

async fn api_not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(json!({"error": "not_found: unknown api route", "success": false})),
    )
        .into_response()
}

async fn fallback(State(_state): State<AppState>, uri: Uri) -> Response {
    let path = uri.path();
    if path.starts_with("/api/") || path == "/api" {
        return api_not_found().await;
    }
    not_found_page(path)
}
