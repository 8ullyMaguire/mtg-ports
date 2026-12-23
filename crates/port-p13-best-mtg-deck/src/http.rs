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

/// Visual shell for the legacy Best-MTG-Deck pages: dark slate navbar, centered
/// container, white body, teal table headers and light panels, matching the
/// rendered look of the original site (clean-room CSS, no external requests).
const SITE_CSS: &str = r#"
*{box-sizing:border-box}
html{scroll-behavior:smooth}
body{margin:0;font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",Roboto,"Helvetica Neue",Arial,sans-serif;font-size:14px;line-height:1.5;color:#333;background:#fff}
a{color:#286090;text-decoration:none}
a:hover{text-decoration:underline}
.skip-link{position:absolute;left:-9999px;top:0;background:#fff;padding:8px;z-index:100}
.skip-link:focus{left:8px}
.navbar{background:#5f788a;padding:8px 0;position:sticky;top:0;z-index:10}
.navbar .container{display:flex;align-items:center;flex-wrap:wrap;gap:2px}
.navbar-brand{color:#fff;font-size:18px;line-height:1.5;padding:8px 15px 8px 0;margin-right:16px}
.navbar-brand:hover{color:#fff;text-decoration:none}
.nav-link{color:#fff;padding:8px 12px}
.nav-link:hover,.nav-link.active{color:#fff;text-decoration:none}
.container{max-width:1100px;margin:0 auto;padding:0 15px}
main.container{padding-top:20px;padding-bottom:20px}
h1{font-size:60px;font-weight:500;line-height:1.1;margin:0 0 12px}
h2{font-size:1.5rem;font-weight:500;margin:0 0 10px}
h3{font-size:1.2rem;font-weight:500;margin:1rem 0 .5rem}
h4{font-size:1.1rem;font-weight:500;margin:1rem 0 .5rem}
h5{font-size:1rem;font-weight:600;margin:.8rem 0 .4rem}
p{margin:0 0 .9rem}
.jumbotron{background:#eee;border-radius:4px;padding:32px 32px;margin:16px 0}
.jumbo-cta a{margin-right:1rem}
.panel{background:#f8f9fa;border:1px solid #dee2e6;border-radius:4px;padding:1rem;margin:1rem 0}
.panel h2{font-size:1.25rem;font-weight:700}
fieldset{border:1px solid #dee2e6;border-radius:4px;padding:10px;margin:0}
legend{padding:0 6px;width:auto;font-size:1.1rem}
.form-group{margin-bottom:1rem}
label{display:block;margin-bottom:.4rem;font-weight:600}
.form-control{display:block;width:100%;padding:6px 12px;font-size:14px;line-height:1.5;color:#555;background:#fff;border:1px solid #ccc;border-radius:4px;box-shadow:inset 0 1px 1px rgba(0,0,0,.075);font-family:inherit}
textarea.form-control{min-height:8rem;resize:vertical}
.form-signin{max-width:420px;margin:0 auto}
.form-signin h2{text-align:center}
.check{font-weight:400;margin-top:.5rem}
.sr-only{position:absolute;width:1px;height:1px;padding:0;margin:-1px;overflow:hidden;clip:rect(0,0,0,0);white-space:nowrap;border:0}
.btn{display:inline-block;padding:6px 12px;font-size:14px;line-height:1.5;border-radius:4px;border:1px solid transparent;color:#fff;cursor:pointer;font-family:inherit;text-align:center}
.btn:hover{text-decoration:none;filter:brightness(.95)}
.btn-primary{background:#286090;border-color:#2e6da4}
.btn-warning{background:#f0ad4e;border-color:#eea236;color:#333}
.btn-success{background:#2d7a2d;border-color:#256825}
.btn-block{display:block;width:100%}
table{width:100%;border-collapse:collapse;margin:12px 0;word-break:break-word}
th,td{border:1px solid #ddd;padding:8px;text-align:left;vertical-align:top}
th{background:#4d7278;color:#fff;padding:12px 8px;font-weight:700}
tbody tr:nth-child(even){background:#f2f2f2}
tbody tr:hover{background:#ddd}
.title-table th{font-size:15px}
.table-wrap{max-width:100%;overflow-x:auto}
.well{background:#f5f5f5;border:1px solid #e3e3e3;border-radius:4px;padding:19px;margin:1rem 0}
.flex-wrap{display:flex;flex-wrap:wrap;gap:16px;padding:16px}
.flex-item{flex:1 1 280px;min-width:0}
.center{text-align:center}
.formatter-form{background:#f8f9fa;border:1px solid #dee2e6;border-radius:4px;box-shadow:0 0 .5rem rgba(0,0,0,.08);padding-bottom:1rem}
.formatter-form h2{padding:1rem 1rem 0;margin:0}
.formatter-form h2 a{color:#286090}
.result-card{background:#f8f9fa;border:1px solid #dee2e6;border-radius:4px;padding:1rem;margin-top:1rem}
.parsed-box{border:1px solid #ccc;border-radius:4px;padding:6px 12px;min-height:12.5rem;max-height:20rem;overflow-y:auto;background:#fff}
.parsed-box p{margin:0}
.text-danger{color:#b02a37}
.mb-0{margin:0}
.deck-links{padding:1rem 0}
.deck-links a{margin:0 .15rem}
.deck-links .active{font-weight:700}
.wc-list{line-height:1.7}
.card-items p{margin:0 0 .35rem}
footer{border-top:1px solid #eee;padding:1rem 15px;margin-top:2rem;font-size:12px;color:#666}
.small{font-size:.9em}
:focus-visible{outline:3px solid #1a5fb4;outline-offset:2px}
@media (max-width:768px){
  h1{font-size:40px}
  .jumbotron{padding:20px}
  .navbar-brand{font-size:16px;padding:6px 8px 6px 0;margin-right:0}
  .nav-link{padding:6px 8px}
  th,td{padding:5px 4px;font-size:12px}
  th{padding:8px 4px}
  .flex-wrap{padding:10px}
  .table-wrap{overflow-x:auto}
}
"#;

fn render_nav(active: &str) -> String {
    let link = |href: &str, label: &str, key: &str| {
        let cls = if active == key { "nav-link active" } else { "nav-link" };
        let cur = if active == key { " aria-current=\"page\"" } else { "" };
        format!("<a class=\"{cls}\" href=\"{href}\"{cur}>{label}</a>")
    };
    format!(
        "<a class=\"skip-link\" href=\"#main\">Skip to content</a><header class=\"site-header\"><nav class=\"navbar\" aria-label=\"Main navigation\"><div class=\"container\"><a class=\"navbar-brand\" href=\"/\">Best MTG Deck for You</a>{}{}{}{}</div></nav></header>",
        link("/", "Home", "home"),
        link("/sign", "Find Decks", "find"),
        link("/value", "Price Cards", "value"),
        link("/decklist_formatter", "Format Decklist", "formatter")
    )
}

const SORT_JS: &str = r#"
function initSortableTables(){
  document.querySelectorAll('table.sortable').forEach(function(table){
    var rows = Array.prototype.slice.call(table.querySelectorAll('tr'));
    var header = rows.find(function(r){ return r.querySelectorAll('th').length > 0; });
    if(!header) return;
    var idx = 0;
    Array.prototype.forEach.call(header.querySelectorAll('th'), function(th, i){
      th.style.cursor = 'pointer';
      th.title = 'Sort by this column';
      th.addEventListener('click', function(){
        var body = Array.prototype.slice.call(table.querySelectorAll('tr')).filter(function(r){
          return r !== header && r.querySelectorAll('td').length > 0;
        });
        var asc = header.dataset[ 'sort' + i ] !== 'asc';
        header.dataset[ 'sort' + i ] = asc ? 'asc' : 'desc';
        body.sort(function(a,b){
          var av = (a.querySelectorAll('td')[i] || {}).textContent || '';
          var bv = (b.querySelectorAll('td')[i] || {}).textContent || '';
          var an = parseFloat(av.replace(/[^0-9.\-]/g,''));
          var bn = parseFloat(bv.replace(/[^0-9.\-]/g,''));
          var cmp = (!isNaN(an) && !isNaN(bn)) ? an - bn : av.localeCompare(bv);
          return asc ? cmp : -cmp;
        });
        var tbody = table.querySelector('tbody') || table;
        body.forEach(function(r){ tbody.appendChild(r); });
      });
    });
  });
}
document.addEventListener('DOMContentLoaded', initSortableTables);
"#;

fn page_with_nav(title: &str, active: &str, body: &str) -> Html<String> {
    Html(format!(
        "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>{}</title><style>{}</style></head><body>{}<main role=\"main\" class=\"container\" id=\"main\"><h1 class=\"sr-only\">{}</h1>{}</main><footer>Fixtures only &middot; clean-room Best-MTG-Deck (Apache-2.0) parity port &middot; <a href=\"/api/formats\">API</a> &middot; <a href=\"/healthz\">health</a> &middot; <a href=\"/api/provenance\">provenance</a></footer><script>{}</script></body></html>",
        html_escape(title),
        SITE_CSS,
        render_nav(active),
        html_escape(title),
        body,
        SORT_JS
    ))
}

fn page(title: &str, body: &str) -> Html<String> {
    page_with_nav(title, "", body)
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum PageMode {
    Eur,
    Usd,
    Mtga,
}

/// Returns (view mode, price currency code, displayed currency symbol).
fn page_currency(raw: &str) -> Option<(PageMode, &'static str, &'static str)> {
    match raw {
        "€" | "eur" => Some((PageMode::Eur, "eur", "€")),
        "$" | "usd" => Some((PageMode::Usd, "usd", "$")),
        "mtga" => Some((PageMode::Mtga, "eur", "")),
        _ => None,
    }
}

fn currency_href_symbol(mode: PageMode) -> &'static str {
    match mode {
        PageMode::Eur => "€",
        PageMode::Usd => "$",
        PageMode::Mtga => "mtga",
    }
}

fn is_basic_land_name(name: &str) -> bool {
    matches!(
        name.trim().to_lowercase().as_str(),
        "island" | "mountain" | "swamp" | "plains" | "forest"
    )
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
    let body = r#"<form class="form-signin" id="myForm" method="post" action="/Standard/%E2%82%AC">
<h2>Insert Collection</h2>
<button class="btn btn-primary btn-block" type="submit">Submit</button>
<div class="form-group" style="margin-top:1rem">
<label for="comment" class="sr-only">Insert Collection:</label>
<textarea class="form-control" name="comment" rows="10" id="comment" placeholder="1 teferi, hero of dominaria" required></textarea>
</div>
<label class="check"><input type="checkbox" name="dollars" id="dollars" value="/Standard/$" onclick="formaction(this)"> Prices in USD</label>
<label class="check"><input type="checkbox" name="mtga" id="mtga" value="/Standard/mtga" onclick="formaction(this)"> MTGA</label>
</form>
<script>
function formaction(el){
  var f = document.getElementById('myForm');
  var usd = document.getElementById('dollars');
  var mtga = document.getElementById('mtga');
  if (mtga && mtga.checked) { f.action = mtga.value; }
  else if (usd && usd.checked) { f.action = usd.value; }
  else if (el && el.checked && el.value) { f.action = el.value; }
  else { f.action = '/Standard/%E2%82%AC'; }
}
</script>"#;
    page_with_nav("Best MTG Deck For You — Find Decks", "find", body)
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
    let Some((mode, cur_code, symbol)) = page_currency(currency_raw) else {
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

    // Format tier tabs as in the original page; MTGA mode only lists Arena tiers.
    let mut tabs = String::new();
    if let Ok(list) = core::list_formats(&conn) {
        for f in list["formats"].as_array().cloned().unwrap_or_default() {
            let arena = f["arena"].as_bool().unwrap_or(false);
            if mode == PageMode::Mtga && !arena {
                continue;
            }
            let name = f["name"].as_str().unwrap_or("");
            let href = format!(
                "/{}/{}",
                url_encode(name),
                url_encode(currency_href_symbol(mode))
            );
            let cls = if name == fmt.name { "active" } else { "" };
            tabs.push_str(&format!(
                "<a class=\"{cls}\" href=\"{href}\">{}</a>",
                html_escape(name)
            ));
            tabs.push_str(" <span aria-hidden=\"true\">|</span> ");
        }
    }

    let mut rows = String::new();
    for d in data["decks"].as_array().cloned().unwrap_or_default() {
        let deck = d["name"].as_str().unwrap_or("");
        let href = format!(
            "/calc?format={}&amp;deck={}&amp;currency={}",
            url_encode(&fmt.name),
            url_encode(deck),
            url_encode(currency_href_symbol(mode))
        );
        let deck_cell = format!("<a href=\"{href}\">{}</a>", html_escape(deck));
        if mode == PageMode::Mtga {
            let wc = d["wc"].as_object();
            let get = |key: &str| {
                wc.and_then(|m| m.get(key))
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0)
            };
            rows.push_str(&format!(
                "<tr><td>{deck_cell}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                get("Mythic"),
                get("Rare"),
                get("Uncommon"),
                get("Common"),
                d["cards_needed"],
                d["cards_total"]
            ));
        } else {
            rows.push_str(&format!(
                "<tr><td>{deck_cell}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                d["value"], d["tot_price"], d["your_price"], d["cards_needed"], d["cards_total"]
            ));
        }
    }

    let (headers, title) = if mode == PageMode::Mtga {
        (
            "<tr><th>Deck:</th><th>Mythics</th><th>Rare</th><th>Uncommon</th><th>Common</th><th>Cards you need</th><th>Tot Cards</th></tr>".to_string(),
            format!("{} Tiers by % Price you already have", html_escape(&fmt.name)),
        )
    } else {
        (
            format!(
                "<tr><th>Deck:</th><th>Value you own %</th><th>Tot price ({s})</th><th>Your Price ({s})</th><th>Cards you need</th><th>Tot Cards</th></tr>",
                s = html_escape(symbol)
            ),
            format!("{} Tiers by % Price you already have", html_escape(&fmt.name)),
        )
    };

    let body = format!(
        r#"<div class="deck-links" aria-label="Format tiers">{tabs}</div><br>
<div class="table-wrap"><table id="customers" class="title-table"><tbody><tr><th>{title}</th></tr></tbody></table></div>
<div class="table-wrap"><table id="customers-rows" class="sortable"><thead>{headers}</thead><tbody>{rows}</tbody></table></div>
<br><br>"#
    );
    page_with_nav(&format!("Best MTG Deck For You — {}", fmt.name), "find", &body).into_response()
}

fn render_calc(
    state: &AppState,
    format_name: &str,
    deck_name: &str,
    currency_raw: &str,
    q: &HashMap<String, String>,
) -> Response {
    let Some((mode, cur_code, symbol)) = page_currency(currency_raw) else {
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
    let arena = detail["arena"].as_bool().unwrap_or(false);
    let card_link = |name: &str| format!(
        "<a class=\"simple\" target=\"_blank\" rel=\"noopener noreferrer\" href=\"https://deckbox.org/mtg/{}\">{}</a>",
        url_encode(name),
        html_escape(name)
    );
    let mut main_rows = String::new();
    for line in detail["list"].as_array().cloned().unwrap_or_default() {
        let name = line["name"].as_str().unwrap_or("");
        let missing = line["copies_missing"].as_i64().unwrap_or(0);
        let wildcard = if arena && !is_basic_land_name(name) && missing > 0 {
            format!(
                "{} {}",
                missing,
                line["rarity"].as_str().unwrap_or("")
            )
        } else {
            String::new()
        };
        main_rows.push_str(&format!(
            "<tr><td>{}</td><td>{} / {}</td><td>{}</td><td>{}</td>{}</tr>",
            card_link(name),
            line["copies_owned"],
            line["copies_total"],
            line["price_for_you"],
            line["tot_price"],
            if arena { format!("<td>{}</td>", html_escape(wildcard.trim())) } else { String::new() }
        ));
    }
    let mut side_rows = String::new();
    let mut missing_items = String::new();
    for line in detail["list"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .chain(detail["list_side"].as_array().cloned().unwrap_or_default())
    {
        let name = line["name"].as_str().unwrap_or("");
        let missing = line["copies_missing"].as_i64().unwrap_or(0);
        if missing > 0 {
            missing_items.push_str(&format!(
                "<p>{} {}</p>",
                missing,
                card_link(name)
            ));
        }
    }
    for line in detail["list_side"].as_array().cloned().unwrap_or_default() {
        let name = line["name"].as_str().unwrap_or("");
        let missing = line["copies_missing"].as_i64().unwrap_or(0);
        let wildcard = if arena && !is_basic_land_name(name) && missing > 0 {
            format!("{} {}", missing, line["rarity"].as_str().unwrap_or(""))
        } else {
            String::new()
        };
        side_rows.push_str(&format!(
            "<tr><td>{}</td><td>{} / {}</td><td>{}</td><td>{}</td>{}</tr>",
            card_link(name),
            line["copies_owned"],
            line["copies_total"],
            line["price_for_you"],
            line["tot_price"],
            if arena { format!("<td>{}</td>", html_escape(wildcard.trim())) } else { String::new() }
        ));
    }
    let side_section = if side_rows.is_empty() {
        String::new()
    } else {
        format!(
            "<h3>Sideboard</h3><div class=\"table-wrap\"><table class=\"sortable\" id=\"customers-side\"><thead><tr><th>Card</th><th># you have / # you need</th><th>Price For You</th><th>Tot Price</th>{}</tr></thead><tbody>{}</tbody></table></div>",
            if arena { "<th>Wildcards</th>" } else { "" },
            side_rows
        )
    };

    let mut mtga_section = String::new();
    if arena {
        let wc = detail["wc"].as_object();
        let mut wc_lines = String::new();
        for rarity in ["Mythic", "Rare", "Uncommon", "Common"] {
            let n = wc.and_then(|m| m.get(rarity)).and_then(|v| v.as_i64()).unwrap_or(0);
            wc_lines.push_str(&format!("{n} {rarity}<br>"));
        }
        let mut list_lines = String::new();
        for raw in detail["mtga"].as_str().unwrap_or("").lines() {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some((qty, name)) = trimmed.split_once(' ') {
                if qty.chars().all(|c| c.is_ascii_digit()) {
                    list_lines.push_str(&format!(
                        "<p>{} {}</p>",
                        qty,
                        card_link(name)
                    ));
                    continue;
                }
            }
            list_lines.push_str(&format!("<p><b>{}</b></p>", html_escape(trimmed)));
        }
        mtga_section = format!(
            "<div class=\"well\"><h3>MTGA:</h3><h5>You need</h5><p class=\"wc-list\">{wc_lines}</p><h4>Wildcards</h4><br><h4>Deck list in plain text</h4><p><b>After MTGA's update, you can now import normal lists: copy the deck list below. Then open MTG Arena, on Decks, click on 'Import Deck'.</b><br>(Arena language must be set to English):</p><div class=\"card-items\">{list_lines}</div></div>"
        );
    }

    let paper_section = if mode != PageMode::Mtga {
        format!(
            "<div class=\"well\"><h3>Paper:</h3><p>Building {} should cost you about {} {} (Prices are calculated as mkm price trend). Here are the missing cards you need to complete it:</p><div class=\"card-items\">{}</div></div>",
            html_escape(deck_name),
            detail["your_price"],
            html_escape(symbol),
            missing_items
        )
    } else {
        String::new()
    };

    let summary_headers = if mode == PageMode::Mtga {
        String::new()
    } else {
        format!(
            "<tr><th>Tot Price ({s})</th><th>Your Price ({s})</th><th>Copies you need</th></tr>",
            s = html_escape(symbol)
        )
    };
    let main_headers = format!(
        "<tr><th>Card</th><th># you have / # you need</th><th>Price For You</th><th>Tot Price</th>{}</tr>",
        if arena { "<th>Wildcards</th>" } else { "" }
    );
    let body = format!(
        r#"<div class="table-wrap"><table class="sortable" id="customers">
<tr><th>{}</th><th>{}</th><th>Value you own: {} %</th></tr>
{}
<tr><td>{}</td><td>{}</td><td>{} / {}</td></tr>
</table></div>
<br>
<div class="table-wrap"><table class="sortable" id="customers-cards"><thead>{}</thead><tbody>{}</tbody></table></div>
<br>
{}<br>
{}
{}"#,
        html_escape(&detail["format"].as_str().unwrap_or("")),
        html_escape(deck_name),
        detail["value"],
        summary_headers,
        detail["tot_price"],
        detail["your_price"],
        detail["cards_needed"],
        detail["cards_total"],
        main_headers,
        main_rows,
        side_section,
        mtga_section,
        paper_section
    );
    page_with_nav(&format!("Best MTG Deck For You — {deck_name}"), "", &body).into_response()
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
    let body = r#"<form class="form-signin" method="post" action="/value_result">
<h2>Price Cards</h2>
<button class="btn btn-primary btn-block" type="submit">Submit</button>
<div class="form-group" style="margin-top:1rem">
<label for="comment" class="sr-only">Insert Collection:</label>
<textarea class="form-control" name="comment" rows="10" id="comment" placeholder="1 teferi, hero of dominaria" required></textarea>
</div>
<label class="check"><input type="checkbox" name="dollars" value="dollar"> Prices in USD</label>
</form>"#;
    page_with_nav("Best MTG Deck For You — Price Cards", "value", body)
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
        let key = r["name"].as_str().unwrap_or("");
        let display = core::get_card(&conn, key)
            .ok()
            .flatten()
            .map(|c| c.name)
            .unwrap_or_else(|| key.to_string());
        rows.push_str(&format!(
            "<tr><td><a class=\"simple\" target=\"_blank\" rel=\"noopener noreferrer\" href=\"https://deckbox.org/mtg/{}\">{}</a></td><td>{}</td><td>{}</td><td>{}</td></tr>",
            url_encode(&display),
            html_escape(&display),
            r["copies"],
            r["price"],
            r["tot_price"]
        ));
    }
    let unrecognized_block = {
        let list = value["unrecognized"].as_array().cloned().unwrap_or_default();
        if list.is_empty() {
            String::new()
        } else {
            let mut rows = String::new();
            for u in list {
                rows.push_str(&format!("<tr><td>{}</td></tr>", html_escape(u.as_str().unwrap_or(""))));
            }
            format!(
                "<div class=\"table-wrap\"><table class=\"sortable\" id=\"customers-unknown\"><tbody><tr><th>Cards Not Recognised</th></tr>{rows}</tbody></table></div><br>"
            )
        }
    };
    let body = format!(
        r#"{unrecognized_block}<div class="table-wrap"><table class="sortable" id="customers-worth"><tbody>
<tr><th>Your Collection is worth</th><th>{value} {symbol}</th></tr>
<tr><td># Different Cards</td><td>{different}</td></tr>
<tr><td>Total # of Copies</td><td>{copies}</td></tr>
</tbody></table></div>
<br>
<div class="table-wrap"><table class="sortable" id="customers-value"><thead><tr><th>Card</th><th>Number of Copies</th><th>Price per Copy</th><th>Total price</th></tr></thead><tbody>{rows}</tbody></table></div>"#,
        value = value["tot_value"],
        symbol = html_escape(symbol),
        different = value["different_cards"],
        copies = value["tot_copies"],
    );
    page_with_nav("Best MTG Deck For You — Collection Value", "value", &body).into_response()
}

fn render_formatter_form(values: &HashMap<String, String>, parsed_lines: Option<&Vec<Value>>) -> String {
    let get = |k: &str| values.get(k).cloned().unwrap_or_default();
    let role = get("player_role");
    let role_opt = |v: &str| {
        if role == v {
            format!("<option selected value=\"{v}\">{v}</option>")
        } else {
            format!("<option value=\"{v}\">{v}</option>")
        }
    };
    let parsed_block = match parsed_lines {
        Some(lines) => {
            let mut items = String::new();
            for l in lines {
                let text = l["line"].as_str().unwrap_or("");
                let incorrect = l["is_correct"].as_bool().map(|b| !b).unwrap_or(false)
                    || text.trim().eq_ignore_ascii_case("sideboard");
                let cls = if incorrect { "mb-0 text-danger" } else { "mb-0" };
                items.push_str(&format!("<p class=\"{cls}\">{}</p>", html_escape(text)));
            }
            format!(
                "<div class=\"flex-item\"><label>Parsed Input</label><div class=\"parsed-box\" aria-label=\"Parsed input\">{items}</div></div>"
            )
        }
        None => String::new(),
    };
    format!(
        r#"<script>
function clearDeck(){{ var d = document.getElementById('deck_list'); if (d) {{ d.value = ''; d.focus(); }} }}
function copyBBDeck(){{ var el = document.getElementById('bbcode_deck'); if (!el) return; if (navigator.clipboard && navigator.clipboard.writeText) {{ navigator.clipboard.writeText(el.value).then(function(){{}}, function(){{}}); }} else {{ el.select(); try {{ document.execCommand('copy'); }} catch (e) {{}} }} }}
</script>
<form method="POST" class="formatter-form">
<h2><a href="/decklist_formatter">Deck Formatter</a></h2>
<div class="flex-wrap">
<fieldset class="flex-item"><legend>Deck Info</legend>
<div class="form-group"><label for="deck_name">Deck Name</label><input class="form-control" id="deck_name" name="deck_name" type="text" value="{deck_name}"></div>
<div class="form-group"><label for="player_name">Player Name</label><input class="form-control" id="player_name" name="player_name" type="text" value="{player_name}"></div>
<div class="form-group"><label for="event_name">Event Name</label><input class="form-control" id="event_name" name="event_name" type="text" value="{event_name}"></div>
<div class="form-group"><label for="player_role">Player Role</label><select class="form-control" id="player_role" name="player_role"><option value=""></option>{o_winner}{o_finalist}{o_top4}{o_top8}{o_top16}</select></div>
<div class="form-group"><label for="note_redazione">Note Redazione</label><input class="form-control" id="note_redazione" name="note_redazione" type="text" value="{note}"></div>
</fieldset>
<div class="flex-item"><label for="deck_list">Deck List</label><textarea class="form-control" id="deck_list" name="deck_list" rows="8">{deck_list}</textarea>
<div class="center"><button type="button" class="btn btn-warning btn-block" onclick="clearDeck()">Clear Deck</button></div>
</div>
{parsed_block}
</div>
<div class="center" style="padding:0 16px 8px"><button type="submit" class="btn btn-primary btn-block" style="max-width:420px;margin:0 auto">Translate &amp; Format</button></div>
</form>"#,
        deck_name = html_escape(&get("deck_name")),
        player_name = html_escape(&get("player_name")),
        event_name = html_escape(&get("event_name")),
        o_winner = role_opt("Winner"),
        o_finalist = role_opt("Finalist"),
        o_top4 = role_opt("Top 4"),
        o_top8 = role_opt("Top 8"),
        o_top16 = role_opt("Top 16"),
        note = html_escape(&get("note_redazione")),
        deck_list = html_escape(&get("deck_list")),
        parsed_block = parsed_block,
    )
}

async fn page_formatter() -> Html<String> {
    let body = render_formatter_form(&HashMap::new(), None);
    page_with_nav("Best MTG Deck For You — Deck Formatter", "formatter", &body)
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
    let lines = out["lines"].as_array().cloned().unwrap_or_default();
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
    let form_html = render_formatter_form(&form, Some(&lines));
    let body = format!(
        r#"{form_html}
<div class="result-card">
<div class="form-group"><label for="bbcode_deck">BBCode Deck:</label><textarea id="bbcode_deck" name="bbcode_deck" class="form-control" rows="8">{bbcode}</textarea></div>
<div class="center"><button type="button" class="btn btn-success btn-block" style="max-width:420px;margin:0 auto" onclick="copyBBDeck()">Copy BBCode</button></div>
</div>
<div class="panel"><details><summary>Local clean-room extras (HTML preview &amp; mistakes)</summary>
<h3>HTML preview</h3><div id="html_out">{html_deck}</div>
<h3>Mistakes ({mistake_count})</h3><ul>{mistakes}</ul>
<h3>Parsed lines</h3><pre>{lines_json}</pre></details></div>"#,
        form_html = form_html,
        bbcode = html_escape(bbcode),
        html_deck = html_deck,
        mistake_count = out["mistakes"].as_array().map(|a| a.len()).unwrap_or(0),
        mistakes = mistakes,
        lines_json = html_escape(&serde_json::to_string_pretty(&lines).unwrap_or_default())
    );
    page_with_nav("Best MTG Deck For You — Deck Formatter", "formatter", &body).into_response()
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
