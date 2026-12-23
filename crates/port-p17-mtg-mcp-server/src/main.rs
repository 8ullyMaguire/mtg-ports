//! port-p17-mtg-mcp-server: single-binary clean-room parity port of
//! j4th/mtg-mcp-server. MCP stdio + streamable HTTP JSON-RPC, tools, prompts,
//! resources, local fixture-backed providers and a CLI for headless use.

// Parity helper surface shared with fixtures/tests; not every helper is called from main.
#![allow(dead_code)]

mod app;
mod defs;
mod engine;
mod providers;
mod store;
mod tools;
mod util;
mod workflows;

use anyhow::{Context, Result};
use app::{Config, App, PORT_ID};
use axum::extract::{Path as AxPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use port_core::{health_payload, open_db, resolve_data_dir};
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::PathBuf;

const MIGRATION: (&str, &str) = ("0001_init", include_str!("../migrations/0001_init.sql"));
const ATTRIBUTION: &str = "Clean-room parity port of j4th/mtg-mcp-server (MIT) running entirely on embedded/local fixtures; no Python runtime, no network calls, no scraping, no copied upstream code.";
const NOTICE_TEXT: &str = include_str!("../NOTICE.md");
const SERVER_INSTRUCTIONS: &str = "Local MTG MCP server parity port. Tools, prompts and resources mirror the j4th/mtg-mcp-server catalogue (69 tools, 19 prompts, 2 static resources, 19 provider-prefixed resource templates) using embedded fixtures and SQLite under --data-dir. Live provider data is not fetched; responses include provenance and clearly labelled sample fixtures.";

#[derive(rust_embed::RustEmbed)]
#[folder = "assets/"]
struct CrateAssets;

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

#[derive(ClapParser)]
#[command(
    name = "port-p17-mtg-mcp-server",
    version,
    about = "Local single-binary clean-room parity port of mtg-mcp-server (MCP stdio/HTTP)"
)]
struct Cli {
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    #[arg(long, global = true)]
    headless: bool,
    #[arg(long, global = true)]
    import: Option<PathBuf>,
    #[arg(long, global = true)]
    export: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Run the MCP JSON-RPC server over stdio (default upstream transport).
    Stdio,
    /// Run the HTTP server: POST /mcp JSON-RPC, /healthz, /provenance and embedded UI.
    Serve {
        #[arg(long, default_value = "127.0.0.1:18117")]
        addr: String,
    },
    /// List the MCP tool catalogue.
    Tools {
        #[arg(long)]
        provider: Option<String>,
    },
    /// Call one MCP tool and print its envelope.
    Call {
        tool: String,
        #[arg(long, default_value = "{}")]
        args: String,
    },
    /// List the MCP prompt catalogue.
    Prompts,
    /// Render one MCP prompt by name.
    Prompt {
        name: String,
        #[arg(long, default_value = "{}")]
        args: String,
    },
    /// List the MCP resource templates.
    Resources,
    /// Read one MCP resource by mtg:// URI.
    Resource { uri: String },
    /// Print the /healthz payload.
    Health,
    /// Print the effective configuration and feature flags.
    Config,
    /// Print embedded fixture and import provenance.
    Provenance,
    /// Print database row counts and cache statistics.
    Stats,
    /// Export the local database bundle to a JSON file.
    Export { file: PathBuf },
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
    let mut conn = open_db(&data_dir, &[MIGRATION])?;
    store::seed_if_empty(&mut conn, &data_dir)?;
    if let Some(path) = &cli.import {
        let raw = std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
        let summary = store::import_bundle(&mut conn, &data_dir, &raw, &format!("file:{}", path.display()))?;
        eprintln!("imported bundle from {}: {}", path.display(), summary);
    }
    if let Some(path) = &cli.export {
        let bundle = store::export_bundle(&conn)?;
        std::fs::write(path, format!("{}\n", serde_json::to_string_pretty(&bundle)?))?;
        eprintln!("exported local bundle to {}", path.display());
    }
    let config = Config::from_env(data_dir.clone());
    let app = App::new(conn, config);
    let command = cli.command.unwrap_or(Command::Stdio);
    match command {
        Command::Stdio => run_stdio(&app)?,
        Command::Serve { addr } => {
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(async move {
                let router = router(app);
                let listener = tokio::net::TcpListener::bind(&addr).await?;
                eprintln!("port-p17-mtg-mcp-server listening on http://{addr}");
                axum::serve(listener, router).await?;
                Ok::<(), anyhow::Error>(())
            })?;
        }
        Command::Tools { provider } => {
            let mut catalog = tools::tools_catalog();
            if let Some(p) = provider {
                if let Some(arr) = catalog["tools"].as_array_mut() {
                    arr.retain(|t| t["_meta"]["provider"].as_str() == Some(p.as_str()));
                }
            }
            print_json(&catalog);
        }
        Command::Call { tool, args } => {
            let parsed: Value = serde_json::from_str(&args).context("parse --args JSON")?;
            let outcome = app.run_tool(&tool, &parsed);
            print_json(&json!({
                "tool": tool,
                "is_error": outcome.is_error,
                "text": outcome.text,
                "structured": outcome.structured,
            }));
        }
        Command::Prompts => print_json(&tools::prompts_catalog()),
        Command::Prompt { name, args } => {
            let parsed: Value = serde_json::from_str(&args).context("parse --args JSON")?;
            let rendered = tools::render_prompt(&name, &parsed)?;
            print_json(&rendered);
        }
        Command::Resources => {
            let mut out = tools::resources_list();
            out["resourceTemplates"] = tools::resource_templates_list()["resourceTemplates"].clone();
            print_json(&out);
        }
        Command::Resource { uri } => {
            let value = tools::read_resource(&app, &uri)?;
            let parsed: Value = value["contents"][0]["text"]
                .as_str()
                .map(|t| serde_json::from_str(t).unwrap_or(Value::Null))
                .unwrap_or(Value::Null);
            print_json(&json!({"uri": uri, "resource": parsed}));
        }
        Command::Health => print_json(&health_value(&app)?),
        Command::Config => print_json(&app.config.as_value()),
        Command::Provenance => print_json(&provenance_full(&app)?),
        Command::Stats => {
            let conn = app.db.lock().unwrap();
            print_json(&json!({
                "port": PORT_ID,
                "counts": store::db_counts(&conn),
                "cache": app.cache_stats(),
                "tool_calls": app.tool_call_count(),
                "tools": tools::catalog_counts().0,
                "prompts": tools::catalog_counts().1,
                "resources": tools::catalog_counts().2,
            }));
        }
        Command::Export { file } => {
            let conn = app.db.lock().unwrap();
            let bundle = store::export_bundle(&conn)?;
            std::fs::write(&file, format!("{}\n", serde_json::to_string_pretty(&bundle)?))?;
            print_json(&json!({
                "exported": bundle["cards"].as_array().map(|a| a.len()).unwrap_or(0),
                "file": file.display().to_string(),
            }));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Health / provenance
// ---------------------------------------------------------------------------

fn health_value(app: &App) -> Result<Value> {
    let counts = {
        let conn = app.db.lock().unwrap();
        store::db_counts(&conn)
    };
    let (tool_count, prompt_count, resource_count) = tools::catalog_counts();
    Ok(health_payload(
        PORT_ID,
        json!({
            "cards": counts["cards"],
            "sets": counts["sets"],
            "combos": counts["combos"],
            "rules": counts["rules"],
            "draft_ratings": counts["draft_ratings"],
            "tools": tool_count,
            "prompts": prompt_count,
            "resources": resource_count,
            "routes": ROUTE_COUNT,
            "ui_assets": port_ui::asset_count() + CrateAssets::iter().count(),
            "fixture_sha256": store::fixture_sha("cards.jsonl").unwrap_or_default(),
            "feature_flags": app.config.as_value()["feature_flags"],
            "network": false,
        }),
    ))
}

fn provenance_full(app: &App) -> Result<Value> {
    let conn = app.db.lock().unwrap();
    let mut value = store::provenance_value(&conn)?;
    if let Some(m) = value.as_object_mut() {
        m.insert("attribution".into(), json!(ATTRIBUTION));
        m.insert("licence".into(), json!("GPL-3.0-only"));
        m.insert("upstream".into(), json!("j4th/mtg-mcp-server (MIT, behaviour reference only)"));
        m.insert("notice_sha256".into(), json!(port_core::sha256_hex(NOTICE_TEXT.as_bytes())));
        m.insert("cards_fixture_sha256".into(), json!(store::fixture_sha("cards.jsonl").unwrap_or_default()));
        m.insert("provenance_file".into(), json!("provenance.jsonl"));
        m.insert("data_dir".into(), json!(app.data_dir.display().to_string()));
    }
    Ok(value)
}

// ---------------------------------------------------------------------------
// MCP JSON-RPC
// ---------------------------------------------------------------------------

fn rpc_result(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    let mut error = json!({"code": code, "message": message});
    if message == "Invalid request parameters" {
        error["data"] = json!("");
    }
    json!({"jsonrpc": "2.0", "id": id, "error": error})
}

fn handle_rpc(app: &App, req: &Value) -> Option<Value> {
    let id = req.get("id").cloned();
    let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or(json!({}));
    if id.is_none() {
        // Notification (initialized, cancelled, ...) — no response.
        return None;
    }
    let id = id.unwrap();
    let result: std::result::Result<Value, (i64, String)> = match method {
        "initialize" => {
            let protocol = params
                .get("protocolVersion")
                .and_then(|v| v.as_str())
                .unwrap_or("2025-06-18");
            Ok(json!({
                "protocolVersion": protocol,
                "capabilities": {
                    "experimental": {},
                    "tools": {"listChanged": true},
                    "prompts": {"listChanged": true},
                    "resources": {"subscribe": false, "listChanged": true},
                    "logging": {}
                },
                "serverInfo": {
                    "name": "port-p17-mtg-mcp-server",
                    "title": "MTG MCP Server (local parity port)",
                    "version": port_core::VERSION,
                    "websiteUrl": "https://github.com/j4th/mtg-mcp-server",
                },
                "instructions": SERVER_INSTRUCTIONS,
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(tools::tools_catalog()),
        "tools/call" => {
            let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            if name.is_empty() {
                Err((-32602, "tools/call requires params.name".to_string()))
            } else if !defs::tool_defs().iter().any(|d| d.name == name) {
                Ok(json!({
                    "content": [{"type": "text", "text": format!("Unknown tool: '{name}'")}],
                    "isError": true,
                }))
            } else {
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                let outcome = app.run_tool(name, &args);
                if outcome.is_error {
                    // Provider-disabled and validation errors keep structured details.
                    if outcome.structured.get("code").and_then(|v| v.as_str()) == Some("provider_disabled") {
                        Err((-32001, outcome.structured["error"].as_str().unwrap_or("provider disabled").to_string()))
                    } else {
                        Ok(json!({
                            "content": [{"type": "text", "text": outcome.text}],
                            "structuredContent": outcome.structured,
                            "isError": true,
                        }))
                    }
                } else {
                    Ok(json!({
                        "content": [{"type": "text", "text": outcome.text}],
                        "structuredContent": outcome.structured,
                        "isError": false,
                    }))
                }
            }
        }
        "prompts/list" => Ok(tools::prompts_catalog()),
        "prompts/get" => {
            let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            if name.is_empty() {
                Err((-32602, "prompts/get requires params.name".to_string()))
            } else {
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                match tools::render_prompt(name, &args) {
                    Ok(v) => Ok(v),
                    Err(e) => Err((-32602, e.to_string())),
                }
            }
        }
        "resources/list" => Ok(tools::resources_list()),
        "resources/templates/list" => Ok(tools::resource_templates_list()),
        "resources/read" => {
            let uri = params.get("uri").and_then(|v| v.as_str()).unwrap_or("");
            if uri.is_empty() {
                Err((-32602, "resources/read requires params.uri".to_string()))
            } else {
                match tools::read_resource(app, uri) {
                    Ok(v) => Ok(v),
                    Err(e) => Err((-32002, format!("Resource not found or unavailable: {e}"))),
                }
            }
        }
        "logging/setLevel" => Ok(json!({})),
        "completion/complete" => Ok(json!({"completion": {"values": [], "total": 0, "hasMore": false}})),
        _other => Err((-32602, "Invalid request parameters".to_string())),
    };
    Some(match result {
        Ok(v) => rpc_result(id, v),
        Err((code, msg)) => rpc_error(id, code, &msg),
    })
}

fn handle_rpc_payload(app: &App, payload: &Value) -> Option<Value> {
    if let Some(arr) = payload.as_array() {
        let responses: Vec<Value> = arr.iter().filter_map(|r| handle_rpc(app, r)).collect();
        if responses.is_empty() {
            None
        } else {
            Some(Value::Array(responses))
        }
    } else {
        handle_rpc(app, payload)
    }
}

fn run_stdio(app: &App) -> Result<()> {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    for line in stdin.lock().lines() {
        let line = line?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<Value>(trimmed) {
            Ok(payload) => handle_rpc_payload(app, &payload)
                .unwrap_or_else(|| Value::Null),
            Err(e) => rpc_error(Value::Null, -32700, &format!("Parse error: {e}")),
        };
        if response.is_null() {
            continue;
        }
        writeln!(out, "{}", serde_json::to_string(&response)?)?;
        out.flush()?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// HTTP server
// ---------------------------------------------------------------------------

const ROUTE_COUNT: usize = 9;

fn router(app: App) -> Router {
    Router::new()
        .route("/healthz", get(http_healthz))
        .route("/provenance", get(http_provenance))
        .route("/config", get(http_config))
        .route("/stats", get(http_stats))
        .route("/mcp", post(http_mcp))
        .route("/api/tools", get(http_tools))
        .route("/api/prompts", get(http_prompts))
        .route("/api/resources", get(http_resources))
        .route("/", get(http_ui))
        .route("/{*path}", get(http_ui_asset))
        .with_state(app)
}

fn json_status(status: StatusCode, value: Value) -> Response {
    (status, Json(value)).into_response()
}

fn bytes_response(mime: &str, bytes: Vec<u8>) -> Response {
    ([(axum::http::header::CONTENT_TYPE, mime.to_string())], bytes).into_response()
}

async fn http_healthz(State(app): State<App>) -> Json<Value> {
    Json(health_value(&app).unwrap_or_else(|e| json!({"status": "error", "error": e.to_string()})))
}

async fn http_provenance(State(app): State<App>) -> Response {
    match provenance_full(&app) {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => json_status(StatusCode::INTERNAL_SERVER_ERROR, json!({"error": e.to_string()})),
    }
}

async fn http_config(State(app): State<App>) -> Json<Value> {
    Json(app.config.as_value())
}

async fn http_stats(State(app): State<App>) -> Json<Value> {
    let counts = {
        let conn = app.db.lock().unwrap();
        store::db_counts(&conn)
    };
    Json(json!({
        "port": PORT_ID,
        "counts": counts,
        "cache": app.cache_stats(),
        "tool_calls": app.tool_call_count(),
        "tools": tools::catalog_counts().0,
        "prompts": tools::catalog_counts().1,
        "resources": tools::catalog_counts().2,
    }))
}

async fn http_tools(State(app): State<App>) -> Json<Value> {
    let _ = app;
    Json(tools::tools_catalog())
}

async fn http_prompts(State(app): State<App>) -> Json<Value> {
    let _ = app;
    Json(tools::prompts_catalog())
}

async fn http_resources(State(app): State<App>) -> Json<Value> {
    let _ = app;
    let mut out = tools::resources_list();
    out["resourceTemplates"] = tools::resource_templates_list()["resourceTemplates"].clone();
    Json(out)
}

async fn http_mcp(State(app): State<App>, _headers: HeaderMap, body: String) -> Response {
    let payload: Value = match serde_json::from_str(&body) {
        Ok(v) => v,
        Err(e) => {
            return json_status(StatusCode::BAD_REQUEST, rpc_error(Value::Null, -32700, &format!("Parse error: {e}")));
        }
    };
    match handle_rpc_payload(&app, &payload) {
        Some(response) => json_status(StatusCode::OK, response),
        None => StatusCode::ACCEPTED.into_response(),
    }
}

async fn http_ui() -> Response {
    ui_response("")
}

async fn http_ui_asset(AxPath(path): AxPath<String>) -> Response {
    ui_response(&path)
}

fn ui_response(path: &str) -> Response {
    let normalized = path.trim_start_matches('/');
    let normalized = if normalized.is_empty() { "index.html" } else { normalized };
    if let Some((mime, bytes)) = port_ui::get(path) {
        return bytes_response(&mime, bytes);
    }
    if let Some(asset) = CrateAssets::get(normalized) {
        let mime = match normalized.rsplit('.').next().unwrap_or("") {
            "html" => "text/html; charset=utf-8",
            "css" => "text/css; charset=utf-8",
            "js" => "application/javascript; charset=utf-8",
            "json" => "application/json",
            "svg" => "image/svg+xml",
            _ => "application/octet-stream",
        };
        return bytes_response(mime, asset.data.to_vec());
    }
    json_status(StatusCode::NOT_FOUND, json!({"object": "error", "code": "not_found", "status": 404, "details": format!("no route or asset for /{normalized}")}))
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp_app() -> (App, tempfile::TempDir) {
        let dir = tempfile::TempDir::new().unwrap();
        let mut conn = open_db(dir.path(), &[MIGRATION]).unwrap();
        store::seed_if_empty(&mut conn, dir.path()).unwrap();
        let config = Config::from_env(dir.path().to_path_buf());
        (App::new(conn, config), dir)
    }

    fn call(app: &App, tool: &str, args: Value) -> Value {
        let out = app.run_tool(tool, &args);
        assert!(!out.is_error, "{tool} returned error: {} {}", out.text, out.structured);
        out.structured
    }

    #[test]
    fn p17_catalogue_counts_and_unique_names() {
        let (tc, pc, rc) = tools::catalog_counts();
        assert_eq!(tc, 69, "69 tools");
        assert_eq!(pc, 19, "19 prompts");
        assert_eq!(rc, 21, "21 resource entries (2 static + 19 templates)");
        let defs = defs::tool_defs();
        let mut names: Vec<&str> = defs.iter().map(|d| d.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 69, "tool names must be unique");
        let cat = tools::tools_catalog();
        for t in cat["tools"].as_array().unwrap() {
            let ann = t["annotations"].as_object().unwrap();
            assert_eq!(ann["readOnlyHint"], true, "{}", t["name"]);
            assert_eq!(ann["idempotentHint"], true, "{}", t["name"]);
            assert!(ann.get("title").is_none(), "title is not part of upstream annotations: {}", t["name"]);
            assert!(ann.get("destructiveHint").is_none(), "destructiveHint is not part of upstream annotations: {}", t["name"]);
            assert!(t["_meta"]["fastmcp"]["tags"].is_array(), "{}", t["name"]);
            assert_eq!(t["_meta"]["fastmcp"]["tags"], t["_meta"]["tags"], "{}", t["name"]);
            assert!(t["inputSchema"]["type"] == "object");
        }
        let ping = defs.iter().find(|d| d.name == "ping").unwrap();
        assert_eq!(ping.open_world, false);
        assert!(defs.iter().filter(|d| d.name != "ping").all(|d| d.open_world));
        let mut prompts: Vec<&str> = defs::prompt_defs().iter().map(|p| p.name).collect();
        prompts.sort();
        prompts.dedup();
        assert_eq!(prompts.len(), 19);
        let mut resources: Vec<&str> = defs::resource_defs().iter().map(|r| r.uri_template).collect();
        resources.sort();
        resources.dedup();
        assert_eq!(resources.len(), 19, "19 provider-prefixed resource templates");
        assert_eq!(defs::static_resources().len(), 2, "2 static resources");
    }

    #[test]
    fn p17_input_schemas_and_annotations_match_observed_upstream() {
        let cat = tools::tools_catalog();
        let tools = cat["tools"].as_array().unwrap();
        let find = |name: &str| tools.iter().find(|t| t["name"] == name).unwrap();
        let props = |name: &str| -> Vec<String> {
            let mut v: Vec<String> = find(name)["inputSchema"]["properties"].as_object().unwrap().keys().cloned().collect();
            v.sort();
            v
        };
        let required = |name: &str| -> Vec<String> {
            find(name)["inputSchema"].get("required").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
        };
        assert_eq!(props("bulk_format_legality"), vec!["cards", "format"]);
        assert_eq!(required("bulk_format_legality"), vec!["cards", "format"]);
        assert_eq!(find("bulk_format_legality")["inputSchema"]["properties"]["cards"]["type"], "array");
        assert_eq!(props("bulk_format_search"), vec!["color_identity", "format", "limit", "max_price", "query", "rarity", "response_format"]);
        assert_eq!(props("bulk_random_card"), vec!["card_type", "color_identity", "format", "rarity"]);
        assert_eq!(props("bulk_similar_cards"), vec!["card_name", "format", "limit", "max_price", "response_format"]);
        assert_eq!(props("color_identity_staples"), vec!["category", "color_identity", "limit", "response_format"]);
        assert_eq!(props("tribal_staples"), vec!["color_identity", "format", "limit", "response_format", "tribe"]);
        assert_eq!(props("scryfall_whats_new"), vec!["days", "format", "limit", "response_format", "set_code"]);
        assert_eq!(props("rules_lookup"), vec!["query", "response_format", "section"]);
        assert_eq!(required("rules_lookup"), vec!["query"]);
        assert_eq!(props("spicerack_tournament_results"), vec!["format", "num_days", "response_format", "top_n", "tournament_id"]);
        assert_eq!(props("draft_archetype_stats"), vec!["end_date", "event_type", "set_code", "start_date"]);
        assert!(required("draft_archetype_stats").iter().all(|k| k != "response_format"));
        for n in ["moxfield_decklist", "spellbook_combo_details", "spellbook_find_combos", "spellbook_find_decklist_combos"] {
            assert!(!props(n).contains(&"response_format".to_string()), "{n} should not expose response_format");
        }
        assert_eq!(find("draft_card_ratings")["inputSchema"]["properties"]["event_type"]["default"], "PremierDraft");
        assert_eq!(find("draft_card_ratings")["inputSchema"]["properties"]["sort_by"]["default"], "gih_wr");
        assert!(find("draft_card_ratings")["inputSchema"]["properties"]["sort_by"].get("enum").is_none());
        assert_eq!(find("moxfield_search_decks")["inputSchema"]["properties"]["sort"]["default"], "Updated");
        assert!(find("moxfield_search_decks")["inputSchema"]["properties"]["sort"].get("enum").is_none());
        assert_eq!(find("precon_upgrade")["inputSchema"]["properties"]["budget"]["default"], 50.0);
        assert_eq!(find("set_overview")["inputSchema"]["properties"]["event_type"]["default"], "PremierDraft");
        assert_eq!(find("bulk_format_search")["inputSchema"]["properties"]["color_identity"]["default"], Value::Null);
        assert!(find("rotation_check")["inputSchema"].get("required").is_none());
    }

    #[test]
    fn p17_every_tool_is_dispatchable_not_unknown() {
        let (app, _d) = temp_app();
        for d in defs::tool_defs() {
            let out = app.run_tool(d.name, &json!({}));
            if out.is_error {
                let msg = out.structured["error"].as_str().unwrap_or("");
                assert!(!msg.starts_with("unknown tool"), "{} not dispatched: {msg}", d.name);
            }
        }
    }

    #[test]
    fn p17_seed_counts_and_provenance() {
        let (app, dir) = temp_app();
        let conn = app.db.lock().unwrap();
        let counts = store::db_counts(&conn);
        assert_eq!(counts["cards"], 11);
        assert_eq!(counts["sets"], 8);
        assert_eq!(counts["combos"], 3);
        assert_eq!(counts["draft_ratings"], 8);
        assert_eq!(counts["rules"], 10);
        assert_eq!(counts["keywords"], 6);
        assert_eq!(counts["glossary"], 5);
        drop(conn);
        let prov = provenance_full(&app).unwrap();
        assert_eq!(prov["port"], "p17-mtg-mcp-server");
        assert_eq!(prov["fixtures"].as_array().unwrap().len(), 10);
        let prov_line = std::fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap();
        assert!(prov_line.contains("embedded:fixtures/cards.jsonl"));
        let sha = store::fixture_sha("cards.jsonl").unwrap();
        assert!(prov_line.contains(&sha));
    }

    #[test]
    fn p17_ping_and_mcp_rpc_handshake() {
        let (app, _d) = temp_app();
        let out = app.run_tool("ping", &json!({}));
        assert!(!out.is_error);
        assert_eq!(out.text.lines().next().unwrap(), "pong");
        assert_eq!(out.structured["result"], "pong");
        assert_eq!(out.structured["pong"], true);

        let init = handle_rpc(&app, &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}})).unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], "port-p17-mtg-mcp-server");
        assert_eq!(init["result"]["capabilities"]["tools"]["listChanged"], true);
        assert_eq!(init["result"]["capabilities"]["prompts"]["listChanged"], true);
        assert_eq!(init["result"]["capabilities"]["resources"]["listChanged"], true);
        assert_eq!(init["result"]["capabilities"]["resources"]["subscribe"], false);
        assert!(init["result"]["capabilities"]["experimental"].is_object());
        assert!(handle_rpc(&app, &json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).is_none());
        let list = handle_rpc(&app, &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})).unwrap();
        assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 69);
        let callv = handle_rpc(&app, &json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "ping", "arguments": {}}})).unwrap();
        assert_eq!(callv["result"]["isError"], false);
        assert!(callv["result"]["content"][0]["text"].as_str().unwrap().starts_with("pong"));
        let unknown = handle_rpc(&app, &json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "nope"}})).unwrap();
        assert_eq!(unknown["result"]["isError"], true, "unknown tool returns an isError result like upstream FastMCP");
        assert_eq!(unknown["result"]["content"][0]["text"], "Unknown tool: 'nope'");
        assert!(unknown.get("error").is_none());
        let bad_method = handle_rpc(&app, &json!({"jsonrpc": "2.0", "id": 5, "method": "bogus/thing"})).unwrap();
        assert_eq!(bad_method["error"]["code"], -32602);
        assert_eq!(bad_method["error"]["message"], "Invalid request parameters");
        assert_eq!(bad_method["error"]["data"], "");
    }

    #[test]
    fn p17_scryfall_and_bulk_local_fixtures() {
        let (app, _d) = temp_app();
        let search = call(&app, "scryfall_search_cards", json!({"query": "t:land"}));
        assert!(search["total_cards"].as_i64().unwrap() >= 1);
        assert_eq!(search["object"], "list");
        assert!(search["data"][0].get("oracle_text").is_some(), "detailed payload includes full fields");
        let concise = call(&app, "scryfall_search_cards", json!({"query": "t:land", "response_format": "concise"}));
        assert!(concise["data"][0].get("oracle_text").is_none(), "concise payload uses slim fields");
        assert!(concise["data"][0].get("mana_cost").is_some());
        let bad_fmt = app.run_tool("scryfall_search_cards", &json!({"query": "t:land", "response_format": "tiny"}));
        assert!(bad_fmt.is_error);
        let tags = tools::tools_catalog();
        let detail_def = tags["tools"].as_array().unwrap().iter().find(|t| t["name"] == "scryfall_card_details").unwrap();
        assert!(detail_def["_meta"]["tags"].as_array().unwrap().contains(&json!("lookup")));
        assert_eq!(detail_def["_meta"]["provider"], "scryfall");
        let details = call(&app, "scryfall_card_details", json!({"name": "The Darkhold"}));
        assert_eq!(details["name"], "The Darkhold");
        assert_eq!(details["object"], "card");
        let fuzzy = call(&app, "scryfall_card_details", json!({"name": "darkhol", "fuzzy": true}));
        assert_eq!(fuzzy["name"], "The Darkhold");
        let price = call(&app, "scryfall_card_price", json!({"name": "The Darkhold"}));
        assert_eq!(price["usd"], "99.99");
        let rulings = call(&app, "scryfall_card_rulings", json!({"name": "The Darkhold"}));
        assert_eq!(rulings["total_rulings"], 0);
        let set = call(&app, "scryfall_set_info", json!({"set_code": "MDD"}));
        assert_eq!(set["code"], "mdd");
        let new = call(&app, "scryfall_whats_new", json!({"days": 30}));
        assert_eq!(new["reference_date"], "2027-04-09");
        assert!(new["total_cards"].as_i64().unwrap() >= 1);

        let lookup = call(&app, "bulk_card_lookup", json!({"name": "Swarmyard"}));
        assert_eq!(lookup["name"], "Swarmyard");
        assert_eq!(lookup["rate_limit_free"], true);
        let bsearch = call(&app, "bulk_card_search", json!({"query": "dragon", "search_field": "type"}));
        assert_eq!(bsearch["total_matches"], 0);
        let bsearch2 = call(&app, "bulk_card_search", json!({"query": "pteramander", "search_field": "name"}));
        assert_eq!(bsearch2["total_matches"], 1);
        let legality = call(&app, "bulk_format_legality", json!({"cards": ["Abrupt Decay", "Not A Real Card"], "format": "modern"}));
        assert_eq!(legality["total_cards"], 2);
        assert_eq!(legality["results"][0]["legal"], true);
        assert_eq!(legality["results"][0]["card_name"], "Abrupt Decay");
        assert_eq!(legality["results"][1]["found"], false);
        assert_eq!(legality["results"][1]["legality"], "not_found");
        let filtered = call(&app, "bulk_format_search", json!({"format": "modern", "query": "abrupt", "rarity": "rare", "color_identity": "BG", "max_price": 50.0}));
        assert_eq!(filtered["total_cards"], 1);
        let empty_filtered = call(&app, "bulk_format_search", json!({"format": "modern", "query": "abrupt", "rarity": "common"}));
        assert_eq!(empty_filtered["total_cards"], 0);
        let rnd = call(&app, "bulk_random_card", json!({"format": "modern", "rarity": "rare", "color_identity": "BG"}));
        assert_eq!(rnd["random"], true);
        assert!(rnd["candidate_count"].as_i64().unwrap() >= 1);
        let whats = call(&app, "scryfall_whats_new", json!({"days": 3650, "set_code": "mdd"}));
        assert!(whats["data"].as_array().unwrap().iter().all(|c| c["set"] == "mdd"));
        let whats_limited = call(&app, "scryfall_whats_new", json!({"days": 3650, "limit": 1}));
        assert_eq!(whats_limited["data"].as_array().unwrap().len(), 1);
        let banned = call(&app, "bulk_ban_list", json!({"format": "standard"}));
        assert_eq!(banned["total"], 0);
        assert!(banned["banned"].as_array().unwrap().is_empty());
        let formats = call(&app, "bulk_card_in_formats", json!({"card_name": "Abrupt Decay"}));
        assert!(formats["formats"].as_object().unwrap().len() == 10);
        let similar = call(&app, "bulk_similar_cards", json!({"card_name": "Pteramander", "limit": 5, "format": "modern", "max_price": 50.0}));
        assert!(similar["total"].as_i64().unwrap() >= 1);
        let random = call(&app, "bulk_random_card", json!({"format": "modern"}));
        assert_eq!(random["random"], true);
        let staples = call(&app, "bulk_format_staples", json!({"format": "commander", "color": "ubr", "limit": 5}));
        assert_eq!(staples["total_cards"], 4);
        let tour = call(&app, "bulk_format_staples", json!({"format": "modern", "ranking_mode": "tournament"}));
        assert_eq!(tour["ranking_mode"], "tournament");
    }

    #[test]
    fn p17_spellbook_combos_and_bracket() {
        let (app, _d) = temp_app();
        let combos = call(&app, "spellbook_find_combos", json!({"card_name": "Pteramander"}));
        assert_eq!(combos["total"], 1);
        assert_eq!(combos["data"][0]["id"], "combo-1");
        let none = call(&app, "spellbook_find_combos", json!({"card_name": "Swarmyard"}));
        assert_eq!(none["total"], 0);
        let by_id = call(&app, "spellbook_combo_details", json!({"combo_id": "combo-3"}));
        assert_eq!(by_id["bracket"], 4);
        let deck = call(&app, "spellbook_find_decklist_combos", json!({
            "commanders": ["Doctor Doom, King of Latveria"],
            "decklist": ["Whir of Invention", "Pteramander", "Abrupt Decay"]
        }));
        assert_eq!(deck["total_included"], 1);
        assert_eq!(deck["included"][0]["id"], "combo-1");
        assert!(deck["total_almost"].as_i64().unwrap() >= 1);
        let br = call(&app, "spellbook_estimate_bracket", json!({
            "commanders": ["Doctor Doom, King of Latveria"],
            "decklist": ["Whir of Invention", "Pteramander", "Mesa Enchantress", "Abrupt Decay"]
        }));
        assert_eq!(br["bracket"], 4, "bracket 4 combo present: {br}");
        let low = call(&app, "spellbook_estimate_bracket", json!({
            "commanders": ["Doctor Doom, King of Latveria"],
            "decklist": ["Temple of Khonshu", "Swarmyard"]
        }));
        assert_eq!(low["bracket"], 1);
    }

    #[test]
    fn p17_draft_edhrec_moxfield_spicerack_goldfish() {
        let (app, _d) = temp_app();
        let ratings = call(&app, "draft_card_ratings", json!({"set_code": "demo", "limit": 3}));
        assert_eq!(ratings["total_cards"], 8);
        assert_eq!(ratings["data"].as_array().unwrap().len(), 3);
        assert_eq!(ratings["data"][0]["name"], "Doctor Doom, King of Latveria");
        let arch = call(&app, "draft_archetype_stats", json!({"set_code": "demo", "start_date": "2026-01-01", "end_date": "2026-12-31"}));
        assert_eq!(arch["data"].as_array().unwrap().len(), 4);
        assert_eq!(arch["data"][0]["colors"], "UB");

        let staples = call(&app, "edhrec_commander_staples", json!({"commander_name": "Doctor Doom, King of Latveria", "limit": 2}));
        assert_eq!(staples["total_cards"], 7);
        assert_eq!(staples["data"].as_array().unwrap().len(), 2);
        let synergy = call(&app, "edhrec_card_synergy", json!({"card_name": "Abrupt Decay", "commander_name": "Doctor Doom, King of Latveria"}));
        assert_eq!(synergy["synergy"], 0.375);

        let deck = call(&app, "moxfield_decklist", json!({"deck_id": "https://www.moxfield.com/decks/demo-deck-1?x=1"}));
        assert_eq!(deck["deck"]["id"], "demo-deck-1");
        assert!(deck["total_cards"].as_i64().unwrap() >= 4);
        let info = call(&app, "moxfield_deck_info", json!({"deck_id": "demo-deck-2"}));
        assert_eq!(info["format"], "modern");
        let dsearch = call(&app, "moxfield_search_decks", json!({"query": "doom"}));
        assert_eq!(dsearch["total"], 1);
        let user = call(&app, "moxfield_user_decks", json!({"username": "fixture-user"}));
        assert_eq!(user["total"], 2);

        let tour = call(&app, "spicerack_recent_tournaments", json!({"format": "modern", "num_days": 30}));
        assert_eq!(tour["total"], 2);
        let res = call(&app, "spicerack_tournament_results", json!({"tournament_id": "t-1"}));
        assert_eq!(res["tournament"]["id"], "t-1");
        assert!(res["total_standings"].as_i64().unwrap() >= 2);
        let lists = call(&app, "spicerack_format_decklists", json!({"format": "modern", "num_days": 30}));
        assert_eq!(lists["total"], 3);

        let meta = call(&app, "goldfish_metagame", json!({"format": "modern"}));
        assert_eq!(meta["total_archetypes"], 3);
        assert_eq!(meta["archetypes"][0]["tier"], "T1");
        let arche = call(&app, "goldfish_archetype_list", json!({"format": "modern", "archetype": "doom control"}));
        assert_eq!(arche["archetype"], "Doom Control");
        assert!(arche["mainboard"].as_array().unwrap().len() >= 2);
        let gstaples = call(&app, "goldfish_format_staples", json!({"format": "modern"}));
        assert!(gstaples["total"].as_i64().unwrap() >= 2);
        let gprice = call(&app, "goldfish_deck_price", json!({"format": "modern", "archetype": "Doom Control"}));
        assert!(gprice["estimated_total_usd"].as_f64().unwrap() > 0.0);
        assert_eq!(gprice["card_count"], 9);
    }

    #[test]
    fn p17_commander_workflows() {
        let (app, _d) = temp_app();
        let overview = call(&app, "commander_overview", json!({"commander_name": "Doctor Doom, King of Latveria"}));
        assert_eq!(overview["commander"]["name"], "Doctor Doom, King of Latveria");
        assert_eq!(overview["sources"], json!(["scryfall", "spellbook", "edhrec"]));
        assert!(overview["staples"].as_array().unwrap().len() >= 3);
        let upgrade = call(&app, "evaluate_upgrade", json!({"card_name": "Abrupt Decay", "commander_name": "Doctor Doom, King of Latveria"}));
        assert_eq!(upgrade["synergy"]["synergy"], 0.375);
        assert!(upgrade["combos_enabled"].as_array().unwrap().len() >= 1);

        let cuts = call(&app, "suggest_cuts", json!({
            "commander_name": "Doctor Doom, King of Latveria",
            "decklist": ["Whir of Invention", "Pteramander", "Abrupt Decay", "Mesa Enchantress"],
            "num_cuts": 2
        }));
        let cut_names: Vec<&str> = cuts["cuts"].as_array().unwrap().iter().filter_map(|c| c["name"].as_str()).collect();
        assert_eq!(cut_names.len(), 2);
        assert!(!cut_names.contains(&"Whir of Invention"), "combo piece protected: {cut_names:?}");
        assert!(!cut_names.contains(&"Pteramander"));
        assert!(cuts["protected_combo_pieces"].as_array().unwrap().iter().any(|v| v == "whir of invention"));

        let cmp = call(&app, "card_comparison", json!({"cards": ["Abrupt Decay", "Mesa Enchantress"], "commander_name": "Doctor Doom, King of Latveria"}));
        assert_eq!(cmp["cards"].as_array().unwrap().len(), 2);
        let err = app.run_tool("card_comparison", &json!({"cards": ["Abrupt Decay"], "commander_name": "Doctor Doom, King of Latveria"}));
        assert!(err.is_error);

        let budget = call(&app, "budget_upgrade", json!({"commander_name": "Doctor Doom, King of Latveria", "budget": 20.0}));
        let sugg = budget["suggestions"].as_array().unwrap();
        assert!(!sugg.is_empty());
        assert!(sugg.iter().all(|s| s["price_usd"].as_f64().unwrap() <= 20.0), "{sugg:?}");
        let mut seen = false;
        let mut prev_value = f64::INFINITY;
        for s in sugg {
            let n = s["name"].as_str().unwrap();
            let c = call(&app, "scryfall_card_price", json!({"name": n}));
            let price = ["usd", "usd_foil", "usd_etched", "eur", "eur_foil", "tix"].iter()
                .find_map(|k| c["prices"].get(*k).and_then(|v| v.as_str()).and_then(|s| s.parse::<f64>().ok())).unwrap();
            assert!(price > 0.0 && price <= 20.0, "{n} price {price}");
            let syn = s["synergy"].as_f64().unwrap();
            let expected_value = (syn / price * 10000.0).round() / 10000.0;
            let got_value = s["synergy_per_dollar"].as_f64().unwrap();
            assert!((got_value - expected_value).abs() < 0.0002, "{n}: value {got_value} != {expected_value}");
            assert!(got_value <= prev_value + 1e-9, "suggestions must be sorted by synergy per dollar descending");
            prev_value = got_value;
            seen = true;
        }
        assert!(seen);
        let err_missing = app.run_tool("budget_upgrade", &json!({"commander_name": "Doctor Doom, King of Latveria"}));
        assert!(err_missing.is_error);

        let analysis = call(&app, "deck_analysis", json!({
            "commander_name": "Doctor Doom, King of Latveria",
            "decklist": ["1 Whir of Invention", "1 Pteramander", "1 Abrupt Decay", "1 Mesa Enchantress", "1 Unknown Card"]
        }));
        assert_eq!(analysis["card_count"], 5);
        assert_eq!(analysis["unresolved"], json!(["Unknown Card"]));
        assert_eq!(analysis["bracket"], 4);
        assert!(analysis["average_cmc"].as_f64().unwrap() > 0.0);
        assert!(analysis["total_price_usd"].as_f64().unwrap() > 0.0);

        let comps = call(&app, "commander_comparison", json!({"commanders": ["Doctor Doom, King of Latveria", "Pteramander"]}));
        assert_eq!(comps["commanders"].as_array().unwrap().len(), 2);
        let tribal = call(&app, "tribal_staples", json!({"tribe": "Kavu", "limit": 20}));
        assert_eq!(tribal["total"], 1);
        assert_eq!(tribal["cards"][0]["name"], "Mine Security");
        let ci = call(&app, "color_identity_staples", json!({"color_identity": "WUBRG"}));
        assert_eq!(ci["total"], 11);
        let ci_limited = call(&app, "color_identity_staples", json!({"color_identity": "WUBRG", "limit": 2}));
        assert_eq!(ci_limited["total"], 11);
        assert_eq!(ci_limited["cards"].as_array().unwrap().len(), 2);
        let cid = call(&app, "color_identity_staples", json!({"color_identity": "U"}));
        assert!(cid["cards"].as_array().unwrap().iter().all(|c| c["edhrec_rank"].is_null() || c["edhrec_rank"].as_i64().unwrap() > 0));
        let precon = call(&app, "precon_upgrade", json!({
            "commander": "Doctor Doom, King of Latveria",
            "decklist": ["1 Whir of Invention", "1 Pteramander", "1 Abrupt Decay", "1 Mesa Enchantress"],
            "budget": 60.0,
            "num_upgrades": 2
        }));
        assert!(precon["swaps"].as_array().unwrap().len() <= 2);
        let them = call(&app, "theme_search", json!({"theme": "graveyard"}));
        assert!(them["total_matches"].as_i64().unwrap() >= 1);
        let ba = call(&app, "build_around", json!({"cards": ["Pteramander"], "format": "modern"}));
        assert!(ba["candidates"].as_array().unwrap().len() >= 1);
        let cd = call(&app, "complete_deck", json!({"decklist": ["4 Abrupt Decay", "4 Pteramander"], "format": "modern", "budget": 10.0}));
        assert_eq!(cd["current_size"], 8);
        assert_eq!(cd["missing"], 52);
    }

    #[test]
    fn p17_limited_workflows() {
        let (app, _d) = temp_app();
        let pick = call(&app, "draft_pack_pick", json!({
            "set_code": "demo",
            "pack": ["Pteramander", "Mesa Enchantress", "Mine Security", "Unknown"],
            "current_picks": ["Whir of Invention"]
        }));
        assert_eq!(pick["no_data"], json!(["Unknown"]));
        assert_eq!(pick["pick_order"][0]["name"], "Pteramander");
        assert_eq!(pick["pick_order"][0]["on_color"], true);
        assert_eq!(pick["pick_order"][1]["name"], "Mesa Enchantress");
        assert_eq!(pick["pick_order"][1]["on_color"], false);

        let ov = call(&app, "set_overview", json!({"set_code": "demo"}));
        assert_eq!(ov["cards_with_data"], 8);
        assert_eq!(ov["top_commons"][0]["name"], "Temple of Khonshu");
        assert_eq!(ov["top_uncommons"][0]["name"], "Pteramander");
        assert_eq!(ov["trap_rares"][0]["name"], "Swarmyard");
        assert!(ov["median_gih_wr"].as_f64().unwrap() > 0.5);

        let sig = call(&app, "draft_signal_read", json!({"set_code": "demo", "picks": ["Pteramander", "Whir of Invention"]}));
        assert_eq!(sig["recommended_colors"], "U");
        assert_eq!(sig["color_counts"]["U"], 2);
        assert!(sig["openness"]["G"].as_f64().unwrap() > sig["openness"]["B"].as_f64().unwrap());

        let review = call(&app, "draft_log_review", json!({"set_code": "demo", "picks": ["Doctor Doom, King of Latveria", "Abrupt Decay", "Unknown"]}));
        assert_eq!(review["recognized_picks"], 2);
        assert_eq!(review["grade"], "B");
        let sealed = call(&app, "sealed_pool_build", json!({"set_code": "demo", "pool": ["Pteramander", "Whir of Invention", "Abrupt Decay", "Temple of Khonshu"]}));
        assert_eq!(sealed["builds"][0]["colors"], "WU");
        let rot = call(&app, "rotation_check", json!({"cards": ["Abrupt Decay"]}));
        assert_eq!(rot["card_status"][0]["name"], "Abrupt Decay");
        assert_eq!(rot["card_status"][0]["standard_legality"], "not_legal");
    }

    #[test]
    fn p17_constructed_workflows() {
        let (app, _d) = temp_app();
        let snap = call(&app, "metagame_snapshot", json!({"format": "modern"}));
        assert_eq!(snap["tiers"]["tier1"].as_array().unwrap().len(), 1);
        assert_eq!(snap["tiers"]["tier2"].as_array().unwrap().len(), 1);
        let deck = call(&app, "archetype_decklist", json!({"format": "modern", "archetype": "doom-control"}));
        assert_eq!(deck["archetype"], "Doom Control");
        let comp = call(&app, "archetype_comparison", json!({"format": "modern", "archetypes": ["Doom Control", "Pteramander Tempo"]}));
        assert_eq!(comp["archetypes"].as_array().unwrap().len(), 2);
        assert!(comp["shared_staples"].as_array().unwrap().contains(&json!("Whir of Invention")));
        let guide = call(&app, "format_entry_guide", json!({"format": "modern", "budget": 100.0}));
        assert_eq!(guide["rules"]["max_sideboard"], 15);
        assert_eq!(guide["archetypes"].as_array().unwrap().len(), 1);
        let sb = call(&app, "suggest_sideboard", json!({
            "format": "modern",
            "decklist": ["4 Doctor Doom, King of Latveria"]
        }));
        assert!(sb["total_candidates"].as_i64().unwrap() >= 1);
        let sguide = call(&app, "sideboard_guide", json!({
            "format": "modern",
            "decklist": ["4 Abrupt Decay", "4 Whir of Invention"],
            "sideboard": ["2 Mesa Enchantress", "1 Swarmyard"],
            "matchup": "Dredge graveyard deck"
        }));
        assert!(sguide["strategy"].as_str().unwrap().contains("graveyard"));
        let matrix = call(&app, "sideboard_matrix", json!({
            "format": "modern",
            "decklist": ["4 Abrupt Decay"],
            "sideboard": ["2 Pteramander", "1 Mesa Enchantress"],
            "matchups": ["Doom Control", "Aggro"]
        }));
        assert_eq!(matrix["rows"].as_array().unwrap().len(), 2);
        assert_eq!(matrix["matchups"], json!(["Doom Control", "Aggro"]));

        let valid = call(&app, "deck_validate", json!({
            "format": "modern",
            "decklist": ["4 Pteramander", "4 Whir of Invention", "4 Abrupt Decay", "4 Mesa Enchantress", "4 Swarmyard", "40 Mountain"]
        }));
        assert_eq!(valid["valid"], true, "{valid}");
        assert_eq!(valid["main_count"], 60);
        let invalid = call(&app, "deck_validate", json!({
            "format": "modern",
            "decklist": ["5 Abrupt Decay", "1 Unknown Card"],
            "sideboard": ["20 Mountain"]
        }));
        assert_eq!(invalid["valid"], false);
        let errs = invalid["errors"].as_array().unwrap().iter().filter_map(|e| e.as_str()).collect::<Vec<_>>().join(" | ");
        assert!(errs.contains("too many copies of Abrupt Decay"), "{errs}");
        assert!(errs.contains("unknown card: Unknown Card"), "{errs}");
        assert!(errs.contains("sideboard has 20"), "{errs}");
        let bad_commander = call(&app, "deck_validate", json!({
            "format": "commander",
            "commander": "Doctor Doom, King of Latveria",
            "decklist": ["1 Abrupt Decay", "1 Swarmyard"]
        }));
        assert!(bad_commander["errors"].as_array().unwrap().iter().any(|e| e.as_str().unwrap().contains("at least 100")));
        let mana = call(&app, "suggest_mana_base", json!({
            "format": "commander",
            "decklist": ["1 Abrupt Decay", "1 Swarmyard", "1 Mesa Enchantress"]
        }));
        assert_eq!(mana["recommended_land_count"], 36);
        let prices = call(&app, "price_comparison", json!({"cards": ["The Darkhold", "Abrupt Decay"]}));
        assert!(prices["total_usd"].as_f64().unwrap() > 99.0);
        let cc = call(&app, "combat_calculator", json!({
            "attackers": ["Mine Security"],
            "blockers": ["Tyranid"],
            "keywords": ["trample", "deathtouch"]
        }));
        assert_eq!(cc["assignments"][0]["damage_to_blocker"], 1.0);
        assert_eq!(cc["assignments"][0]["damage_to_player"], 2.0);
        assert_eq!(cc["assignments"][0]["blocker_destroyed"], true);
    }

    #[test]
    fn p17_rules_and_resources_and_prompts() {
        let (app, _d) = temp_app();
        let r = call(&app, "rules_lookup", json!({"query": "702.2"}));
        assert_eq!(r["rule"]["title"], "Deathtouch");
        assert_eq!(r["query"], "702.2");
        assert_eq!(r["section"], Value::Null);
        let by_kw = call(&app, "rules_lookup", json!({"query": "trample"}));
        assert_eq!(by_kw["matched_by"], "702.19");
        let by_section = call(&app, "rules_lookup", json!({"query": "excess", "section": "5"}));
        assert_eq!(by_section["section"], "5");
        assert_eq!(by_section["rule"]["number"], "510.4");
        assert_eq!(by_section["rules"].as_array().unwrap().len(), 1);
        let no_section_hit = app.run_tool("rules_lookup", &json!({"query": "no-such-term", "section": "5"}));
        assert!(no_section_hit.is_error);
        let fallback = call(&app, "rules_lookup", json!({"query": "excess", "section": "5"}));
        assert_eq!(fallback["query"], "excess");
        let kw = call(&app, "keyword_explain", json!({"keyword": "trample"}));
        assert!(kw["example_cards"].as_array().unwrap().iter().any(|c| c["name"] == "Mine Security"));
        let inter = call(&app, "rules_interaction", json!({"mechanic_a": "deathtouch", "mechanic_b": "trample"}));
        assert!(inter["interaction_notes"][0].as_str().unwrap().contains("1 damage"));
        let sc = call(&app, "rules_scenario", json!({"scenario": "My 5/5 trample deathtouch creature is blocked by a 5/5."}));
        let detected: Vec<&str> = sc["detected_keywords"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect();
        assert!(detected.contains(&"Deathtouch") && detected.contains(&"Trample"));

        let resources = tools::resources_list();
        let res_arr = resources["resources"].as_array().unwrap();
        assert_eq!(res_arr.len(), 2, "upstream exposes 2 static resources");
        let uris: Vec<&str> = res_arr.iter().map(|r| r["uri"].as_str().unwrap()).collect();
        assert_eq!(uris, vec!["mtg://rules/keywords", "mtg://rules/sections"]);
        for r in res_arr {
            assert_eq!(r["mimeType"], "text/plain");
            assert_eq!(r["_meta"]["fastmcp"]["tags"], json!([]));
        }
        let templates = tools::resource_templates_list();
        let tmpl_arr = templates["resourceTemplates"].as_array().unwrap();
        assert_eq!(tmpl_arr.len(), 19, "upstream exposes 19 resource templates");
        let mut template_uris: Vec<&str> = tmpl_arr.iter().map(|r| r["uriTemplate"].as_str().unwrap()).collect();
        template_uris.sort();
        let expected_templates = vec![
            "mtg://bulk/card-data/{name}", "mtg://bulk/card/{name}/formats", "mtg://bulk/card/{name}/similar",
            "mtg://bulk/format/{format}/banned", "mtg://bulk/format/{format}/legal-cards",
            "mtg://draft/draft/{set_code}/ratings", "mtg://draft/{set_code}/signals",
            "mtg://edhrec/commander/{name}/staples", "mtg://goldfish/metagame/{format}",
            "mtg://moxfield/moxfield/{deck_id}", "mtg://rules/glossary/{term}", "mtg://rules/{number}",
            "mtg://scryfall/card/{name}", "mtg://scryfall/card/{name}/rulings", "mtg://scryfall/set/{code}",
            "mtg://spellbook/combo/{combo_id}", "mtg://spicerack/tournament/{event_format}/recent",
            "mtg://theme/{theme}", "mtg://tribe/{tribe}/staples",
        ];
        assert_eq!(template_uris, expected_templates);
        for t in tmpl_arr {
            assert_eq!(t["mimeType"], "text/plain");
        }
        let checks: Vec<(&str, &str, Value)> = vec![
            ("mtg://scryfall/card/The%20Darkhold", "name", json!("The Darkhold")),
            ("mtg://bulk/card-data/Swarmyard", "name", json!("Swarmyard")),
            ("mtg://bulk/card/Abrupt%20Decay/formats", "card_name", json!("Abrupt Decay")),
            ("mtg://scryfall/set/mdd", "code", json!("mdd")),
            ("mtg://spellbook/combo/combo-1", "id", json!("combo-1")),
            ("mtg://draft/draft/demo/ratings", "total_cards", json!(8)),
            ("mtg://draft/demo/signals", "set_code", json!("demo")),
            ("mtg://edhrec/commander/Doctor%20Doom%2C%20King%20of%20Latveria/staples", "total_cards", json!(7)),
            ("mtg://moxfield/moxfield/demo-deck-1", "id", json!("demo-deck-1")),
            ("mtg://spicerack/tournament/modern/recent", "format", json!("modern")),
            ("mtg://goldfish/metagame/modern", "total_archetypes", json!(3)),
            ("mtg://bulk/format/modern/legal-cards", "format", json!("modern")),
            ("mtg://bulk/format/modern/banned", "format", json!("modern")),
            ("mtg://bulk/card/Pteramander/similar", "card_name", json!("Pteramander")),
            ("mtg://scryfall/card/The%20Darkhold/rulings", "total_rulings", json!(0)),
            ("mtg://rules/702.19", "number", json!("702.19")),
            ("mtg://rules/glossary/deathtouch", "term", json!("deathtouch")),
            ("mtg://rules/keywords", "total", json!(6)),
            ("mtg://rules/sections", "total_sections", json!(3)),
            ("mtg://theme/graveyard", "theme", json!("graveyard")),
            ("mtg://tribe/Kavu/staples", "total", json!(1)),
        ];
        assert_eq!(checks.len(), 21, "19 templates plus 2 static resources should be exercised");
        for (uri, key, expected) in checks {
            let out = tools::read_resource(&app, uri).unwrap_or_else(|e| panic!("{uri}: {e}"));
            assert_eq!(out["contents"][0]["mimeType"], "text/plain", "{uri}");
            let inner: Value = serde_json::from_str(out["contents"][0]["text"].as_str().unwrap()).unwrap();
            assert_eq!(inner[key], expected, "resource {uri} key {key}: {inner}");
        }
        for legacy in ["mtg://card/The%20Darkhold", "mtg://card-data/Swarmyard", "mtg://format/modern/legal-cards", "mtg://tournament/modern/recent"] {
            let out = tools::read_resource(&app, legacy).unwrap_or_else(|e| panic!("{legacy}: {e}"));
            assert!(out["contents"][0]["text"].is_string());
        }
        let err = tools::read_resource(&app, "mtg://rules/999.9").unwrap_err();
        assert!(err.to_string().contains("rule not found"));
        let err2 = tools::read_resource(&app, "http://nope").unwrap_err();
        assert!(err2.to_string().contains("invalid resource URI"));

        let prompts = tools::prompts_catalog();
        assert_eq!(prompts["prompts"].as_array().unwrap().len(), 19);
        for p in defs::prompt_defs() {
            let mut args = serde_json::Map::new();
            for a in &p.args {
                if a.required {
                    args.insert(a.name.to_string(), json!("test"));
                }
            }
            let rendered = tools::render_prompt(p.name, &Value::Object(args)).unwrap_or_else(|e| panic!("{}: {e}", p.name));
            assert!(rendered["messages"][0]["content"]["text"].as_str().unwrap().contains(p.description));
        }
        let missing = tools::render_prompt("rules_question", &json!({})).unwrap_err();
        assert!(missing.to_string().contains("missing required prompt argument"));
        let unknown = tools::render_prompt("nope", &json!({})).unwrap_err();
        assert!(unknown.to_string().contains("unknown prompt"));
        let rpc_prompt = handle_rpc(&app, &json!({"jsonrpc":"2.0","id":9,"method":"prompts/get","params":{"name":"rules_question","arguments":{"question":"How does trample work?"}}})).unwrap();
        assert!(rpc_prompt["result"]["messages"][0]["content"]["text"].as_str().unwrap().contains("How does trample work?"));
    }

    #[test]
    fn p17_feature_flags_cache_and_http_router() {
        let dir = tempfile::TempDir::new().unwrap();
        let mut conn = open_db(dir.path(), &[MIGRATION]).unwrap();
        store::seed_if_empty(&mut conn, dir.path()).unwrap();
        let mut cfg = Config::from_env(dir.path().to_path_buf());
        cfg.enable_17lands = false;
        cfg.enable_edhrec = false;
        cfg.enable_bulk_data = false;
        cfg.enable_rules = false;
        cfg.disable_cache = false;
        let app = App::new(conn, cfg);
        let disabled = app.run_tool("draft_card_ratings", &json!({"set_code": "demo"}));
        assert!(disabled.is_error);
        assert_eq!(disabled.structured["code"], "provider_disabled");
        let rpc = handle_rpc(&app, &json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"draft_card_ratings","arguments":{"set_code":"demo"}}})).unwrap();
        assert_eq!(rpc["error"]["code"], -32001);
        let wf = app.run_tool("set_overview", &json!({"set_code": "demo"}));
        assert!(wf.is_error, "workflow calling disabled 17Lands should error");
        let rules_res = tools::read_resource(&app, "mtg://rules/702.2").unwrap_err();
        assert!(rules_res.to_string().contains("disabled"));
        let bulk_res = tools::read_resource(&app, "mtg://card-data/Swarmyard").unwrap_err();
        assert!(bulk_res.to_string().contains("disabled"));
        // Scryfall stays available and caching deduplicates calls.
        let a = app.run_tool("scryfall_card_details", &json!({"name": "The Darkhold"}));
        assert!(!a.is_error);
        let b = app.run_tool("scryfall_card_details", &json!({"name": "The Darkhold"}));
        assert!(!b.is_error);
        assert_eq!(app.cache_stats()["hits"], 1);
        assert_eq!(app.tool_call_count(), 3);
        let router = router(app);
        let _ = router;
        assert_eq!(ROUTE_COUNT, 9);
    }

    #[test]
    fn p17_health_value_and_export_import() {
        let (mut app, _d) = temp_app();
        let health = health_value(&app).unwrap();
        assert_eq!(health["status"], "ok");
        assert_eq!(health["port"], "p17-mtg-mcp-server");
        assert_eq!(health["tools"], 69);
        assert_eq!(health["prompts"], 19);
        assert_eq!(health["resources"], 21);
        assert_eq!(health["network"], false);
        assert_eq!(health["feature_flags"]["MTG_MCP_ENABLE_17LANDS"], true);
        assert_eq!(health["ui_assets"], port_ui::asset_count() + CrateAssets::iter().count());
        assert!(health["ui_assets"].as_u64().unwrap() >= 1);
        let bundle = {
            let conn = app.db.lock().unwrap();
            store::export_bundle(&conn).unwrap()
        };
        assert_eq!(bundle["cards"].as_array().unwrap().len(), 11);
        assert_eq!(bundle["combos"].as_array().unwrap().len(), 3);
        let raw = serde_json::to_string(&json!({"cards": [{"name": "Imported Probe", "id": "imp-1", "set": "tst", "mana_cost": "{1}", "type_line": "Artifact", "oracle_text": "", "rarity": "common", "legalities": {"modern": "legal"}}]})).unwrap();
        let dir2 = tempfile::TempDir::new().unwrap();
        let mut conn2 = open_db(dir2.path(), &[MIGRATION]).unwrap();
        store::seed_if_empty(&mut conn2, dir2.path()).unwrap();
        let summary = store::import_bundle(&mut conn2, dir2.path(), &raw, "file:test.json").unwrap();
        assert_eq!(summary["imported"]["cards"], 1);
        let counts = store::db_counts(&conn2);
        assert!(counts["cards"].as_i64().unwrap() >= 12);
        let _ = &mut app;
    }
}
