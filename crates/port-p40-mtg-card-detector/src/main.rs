//! P40 — mtg-card-detector parity port binary (headless CLI + HTTP + embedded UI).

use anyhow::{anyhow, bail, Context, Result};
use axum::body::Bytes;
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, StatusCode, Uri};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use port_core::{health_payload, resolve_data_dir};
use port_p40_mtg_card_detector::{fixture_catalog, fixture_png, App, PORT_ID};
use rust_embed::RustEmbed;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

type Shared = Arc<Mutex<App>>;

#[derive(RustEmbed)]
#[folder = "assets/"]
struct OwnAssets;

#[derive(ClapParser)]
#[command(
    name = "port-p40-mtg-card-detector",
    version,
    about = "Local clean-room mtg_card_detector parity port (card box detection, perceptual-hash index matching, CLI/HTTP/UI)"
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
    Serve {
        #[arg(long, default_value = "127.0.0.1:18140")]
        addr: String,
    },
    Status,
    Index {
        #[arg(long)]
        q: Option<String>,
    },
    Detect {
        image: PathBuf,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    Identify {
        image: PathBuf,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    CardImage {
        id: i64,
        #[arg(long)]
        out: PathBuf,
    },
    Import {
        file: PathBuf,
        #[arg(long)]
        source: Option<String>,
    },
    Export {
        #[arg(long, default_value = "json")]
        format: String,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    Dataset,
    TransformData {
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value_t = 40)]
        seed: u64,
    },
    YoloConfig {
        #[arg(long)]
        path: Option<PathBuf>,
    },
    YoloInfer {
        image: PathBuf,
    },
    Limitations,
}

fn main() {
    if let Err(err) = run() {
        eprintln!("error: {err:#}");
        std::process::exit(1);
    }
}

fn print_json(value: &Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".into())
    );
}

fn read_text(path: &Path) -> Result<String> {
    fs::read_to_string(path).with_context(|| format!("read {}", path.display()))
}

fn read_bytes(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).with_context(|| format!("read {}", path.display()))
}

fn write_parent(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(path, bytes).with_context(|| format!("write {}", path.display()))
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    let _ = cli.headless;
    let data_dir = resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let mut app = App::open(&data_dir)?;

    if let Some(path) = &cli.import {
        let raw = read_text(path)?;
        let label = format!("cli:--import:{}", path.display());
        let base = path.parent().map(|p| p.to_path_buf());
        let res = app.import_manifest(&raw, base.as_deref(), &label)?;
        print_json(&res);
    }
    if let Some(path) = &cli.export {
        let manifest = app.export_manifest()?;
        if path.as_os_str() == "-" {
            print_json(&manifest);
        } else {
            let bytes = serde_json::to_vec_pretty(&manifest)?;
            write_parent(path, &bytes)?;
            print_json(&json!({
                "exported": true,
                "format": "json",
                "file": path.display().to_string(),
                "cards": manifest["count"],
                "bytes": bytes.len(),
                "sha256": port_core::sha256_hex(&bytes)
            }));
        }
    }

    match &cli.command {
        None => {}
        Some(Command::Serve { addr }) => {
            let shared = Arc::new(Mutex::new(app));
            let runtime = tokio::runtime::Runtime::new()?;
            runtime.block_on(async move {
                let listener = tokio::net::TcpListener::bind(addr)
                    .await
                    .with_context(|| format!("bind {addr}"))?;
                println!("listening on http://{addr}");
                axum::serve(listener, build_router(shared)).await?;
                Ok::<(), anyhow::Error>(())
            })?;
        }
        Some(Command::Status) => {
            print_json(&app.status_summary()?);
        }
        Some(Command::Index { q }) => {
            print_json(&app.list_cards(q.as_deref())?);
        }
        Some(Command::Detect { image, out }) => {
            let bytes = read_bytes(image)?;
            match out {
                Some(path) => {
                    let (png, mut meta) = app.annotate_bytes(&bytes, "detect")?;
                    write_parent(path, &png)?;
                    if let Some(obj) = meta.as_object_mut() {
                        obj["annotated"]["out"] = json!(path.display().to_string());
                        obj["annotated"]["sha256"] = json!(port_core::sha256_hex(&png));
                    }
                    print_json(&meta);
                }
                None => print_json(&app.detect_bytes(&bytes)?),
            }
        }
        Some(Command::Identify { image, out }) => {
            let bytes = read_bytes(image)?;
            match out {
                Some(path) => {
                    let (png, mut meta) = app.annotate_bytes(&bytes, "identify")?;
                    write_parent(path, &png)?;
                    if let Some(obj) = meta.as_object_mut() {
                        obj["annotated"]["out"] = json!(path.display().to_string());
                        obj["annotated"]["sha256"] = json!(port_core::sha256_hex(&png));
                    }
                    print_json(&meta);
                }
                None => print_json(&app.identify_bytes(&bytes)?),
            }
        }
        Some(Command::CardImage { id, out }) => {
            let (bytes, _mime) = app.card_image(*id)?;
            write_parent(out, &bytes)?;
            print_json(&json!({
                "card": id,
                "out": out.display().to_string(),
                "bytes": bytes.len(),
                "sha256": port_core::sha256_hex(&bytes)
            }));
        }
        Some(Command::Import { file, source }) => {
            let raw = read_text(file)?;
            let label = source
                .clone()
                .unwrap_or_else(|| format!("cli:import:{}", file.display()));
            let base = file.parent().map(|p| p.to_path_buf());
            print_json(&app.import_manifest(&raw, base.as_deref(), &label)?);
        }
        Some(Command::Export { format, out }) => match format.as_str() {
            "json" => {
                let manifest = app.export_manifest()?;
                match out {
                    Some(path) if path.as_os_str() != "-" => {
                        let bytes = serde_json::to_vec_pretty(&manifest)?;
                        write_parent(path, &bytes)?;
                        print_json(&json!({
                            "exported": true,
                            "format": "json",
                            "file": path.display().to_string(),
                            "cards": manifest["count"],
                            "bytes": bytes.len(),
                            "sha256": port_core::sha256_hex(&bytes)
                        }));
                    }
                    _ => print_json(&manifest),
                }
            }
            "dir" => {
                let out = out
                    .as_ref()
                    .ok_or_else(|| anyhow!("bad_query: --out is required for --format dir"))?;
                print_json(&app.export_dir(out)?);
            }
            other => bail!("bad_query: format must be json or dir (got '{other}')"),
        },
        Some(Command::Dataset) => {
            print_json(&app.dataset_summary()?);
        }
        Some(Command::TransformData { out, seed }) => {
            print_json(&app.transform_execute(*seed, out)?);
        }
        Some(Command::YoloConfig { path }) => {
            let cfg = match path {
                Some(p) => read_text(p)?,
                None => String::from_utf8_lossy(
                    port_p40_mtg_card_detector::EMBEDDED_FIXTURES
                        .iter()
                        .find(|(p, _)| *p == "fixtures/yolo_tiny.cfg")
                        .map(|(_, b)| *b)
                        .unwrap_or(b""),
                )
                .into_owned(),
            };
            print_json(&app.yolo_status(&cfg)?);
        }
        Some(Command::YoloInfer { image }) => {
            let bytes = read_bytes(image)?;
            print_json(&app.yolo_infer(&bytes)?);
        }
        Some(Command::Limitations) => {
            print_json(&app.limitations()?);
        }
    }
    Ok(())
}

fn lock_app(state: &Shared) -> Result<std::sync::MutexGuard<'_, App>> {
    state
        .lock()
        .map_err(|_| anyhow!("internal_error: app lock poisoned"))
}

fn api_response(res: Result<Value>) -> Response {
    match res {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err(err) => error_response(err),
    }
}

fn error_response(err: anyhow::Error) -> Response {
    let msg = format!("{err:#}");
    let (status, code, message) = if let Some(rest) = msg.strip_prefix("bad_query:") {
        (
            StatusCode::BAD_REQUEST,
            "bad_query",
            rest.trim().to_string(),
        )
    } else if let Some(rest) = msg.strip_prefix("bad_request:") {
        (
            StatusCode::BAD_REQUEST,
            "bad_request",
            rest.trim().to_string(),
        )
    } else if let Some(rest) = msg.strip_prefix("bad_png:") {
        (StatusCode::BAD_REQUEST, "bad_png", rest.trim().to_string())
    } else if let Some(rest) = msg.strip_prefix("not_found:") {
        (StatusCode::NOT_FOUND, "not_found", rest.trim().to_string())
    } else if let Some(rest) = msg.strip_prefix("blocked_missing_weights:") {
        (
            StatusCode::NOT_IMPLEMENTED,
            "blocked_missing_weights",
            rest.trim().to_string(),
        )
    } else {
        (StatusCode::INTERNAL_SERVER_ERROR, "internal_error", msg)
    };
    (status, Json(json!({"error": code, "message": message}))).into_response()
}

async fn healthz(State(state): State<Shared>) -> Response {
    let result = (|| -> Result<Value> {
        let app = lock_app(&state)?;
        let mut payload = health_payload(PORT_ID, app.health_extra()?);
        if let Some(obj) = payload.as_object_mut() {
            obj.insert(
                "ui_assets".to_string(),
                json!(port_ui::asset_count() + OwnAssets::iter().count()),
            );
        }
        Ok(payload)
    })();
    api_response(result)
}

async fn api_status(State(state): State<Shared>) -> Response {
    api_response((|| lock_app(&state)?.status_summary())())
}

async fn api_index(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response((|| {
        lock_app(&state)?.list_cards(query.get("q").map(String::as_str))
    })())
}

async fn api_card(State(state): State<Shared>, AxPath(id): AxPath<String>) -> Response {
    let result = (|| -> Result<Value> {
        let id_num: i64 = id
            .parse()
            .map_err(|_| anyhow!("bad_query: card id must be an integer"))?;
        let app = lock_app(&state)?;
        let cards = app.list_cards(None)?;
        let found = cards["cards"]
            .as_array()
            .and_then(|arr| arr.iter().find(|c| c["id"].as_i64() == Some(id_num)))
            .cloned();
        found.ok_or_else(|| anyhow!("not_found: card {id_num} not found"))
    })();
    api_response(result)
}

async fn api_card_image(State(state): State<Shared>, AxPath(id): AxPath<String>) -> Response {
    let result = (|| -> Result<(Vec<u8>, String)> {
        let id_num: i64 = id
            .parse()
            .map_err(|_| anyhow!("bad_query: card id must be an integer"))?;
        lock_app(&state)?.card_image(id_num)
    })();
    match result {
        Ok((bytes, mime)) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, mime),
                (
                    header::CONTENT_DISPOSITION,
                    format!("inline; filename=\"card-{id}.png\""),
                ),
            ],
            bytes,
        )
            .into_response(),
        Err(err) => error_response(err),
    }
}

async fn api_identify(State(state): State<Shared>, body: Bytes) -> Response {
    api_response((|| lock_app(&state)?.identify_bytes(&body))())
}

async fn api_detect(State(state): State<Shared>, body: Bytes) -> Response {
    api_response((|| lock_app(&state)?.detect_bytes(&body))())
}

async fn api_annotate(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    let mode = query
        .get("mode")
        .map(String::as_str)
        .unwrap_or("identify")
        .to_string();
    let result = (|| lock_app(&state)?.annotate_bytes(&body, &mode))();
    match result {
        Ok((png, _meta)) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, "image/png"),
                (
                    header::CONTENT_DISPOSITION,
                    "inline; filename=\"annotated.png\"",
                ),
            ],
            png,
        )
            .into_response(),
        Err(err) => error_response(err),
    }
}

async fn api_fixtures() -> Response {
    api_response(Ok(fixture_catalog()))
}

async fn api_fixture_file(AxPath(path): AxPath<String>) -> Response {
    match fixture_png(&path) {
        Some(bytes) => {
            (StatusCode::OK, [(header::CONTENT_TYPE, "image/png")], bytes).into_response()
        }
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({
                "error": "not_found",
                "message": format!("fixture {path} not found")
            })),
        )
            .into_response(),
    }
}

async fn api_import(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    let result = (|| -> Result<Value> {
        let raw = std::str::from_utf8(&body)
            .map_err(|_| anyhow!("bad_request: manifest must be UTF-8 JSON"))?;
        let source = query
            .get("source")
            .cloned()
            .unwrap_or_else(|| "http:import".to_string());
        let cwd = std::env::current_dir().ok();
        let mut app = lock_app(&state)?;
        app.import_manifest(raw, cwd.as_deref(), &source)
    })();
    api_response(result)
}

async fn api_export(State(state): State<Shared>) -> Response {
    api_response((|| lock_app(&state)?.export_manifest())())
}

async fn api_dataset(State(state): State<Shared>) -> Response {
    api_response((|| lock_app(&state)?.dataset_summary())())
}

async fn api_transform(
    State(state): State<Shared>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let result = (|| -> Result<Value> {
        let seed: u64 = match query.get("seed") {
            None => 40,
            Some(v) => v
                .parse::<u64>()
                .map_err(|_| anyhow!("bad_query: seed must be a non-negative integer"))?,
        };
        let app = lock_app(&state)?;
        let out = app.data_dir.join("transformed");
        app.transform_execute(seed, &out)
    })();
    api_response(result)
}

async fn api_yolo(State(state): State<Shared>) -> Response {
    api_response((|| {
        let app = lock_app(&state)?;
        let cfg = port_p40_mtg_card_detector::EMBEDDED_FIXTURES
            .iter()
            .find(|(p, _)| *p == "fixtures/yolo_tiny.cfg")
            .map(|(_, b)| String::from_utf8_lossy(b).into_owned())
            .unwrap_or_default();
        app.yolo_status(&cfg)
    })())
}

async fn api_yolo_infer(State(state): State<Shared>, body: Bytes) -> Response {
    api_response((|| lock_app(&state)?.yolo_infer(&body))())
}

async fn api_limitations(State(state): State<Shared>) -> Response {
    api_response((|| lock_app(&state)?.limitations())())
}

async fn ui_index() -> Response {
    match OwnAssets::get("index.html") {
        Some(asset) => {
            let html = String::from_utf8_lossy(&asset.data).into_owned();
            (StatusCode::OK, Html(html)).into_response()
        }
        None => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Html("<h1>P40 UI asset missing</h1>".to_string()),
        )
            .into_response(),
    }
}

fn mime_for(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "css" => "text/css; charset=utf-8",
        "js" => "application/javascript; charset=utf-8",
        "html" => "text/html; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

async fn static_asset(AxPath(path): AxPath<String>) -> Response {
    if let Some(asset) = OwnAssets::get(&path) {
        return (
            StatusCode::OK,
            [(header::CONTENT_TYPE, mime_for(&path))],
            asset.data.into_owned(),
        )
            .into_response();
    }
    if let Some((mime, bytes)) = port_ui::get(&path) {
        return (
            StatusCode::OK,
            [(header::CONTENT_TYPE, mime.as_str())],
            bytes,
        )
            .into_response();
    }
    (
        StatusCode::NOT_FOUND,
        Json(json!({"error": "not_found", "message": format!("asset {path} not found")})),
    )
        .into_response()
}

fn escape_html(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

async fn fallback(uri: Uri) -> Response {
    let path = uri.path();
    if path.starts_with("/api") {
        (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "not_found", "message": format!("route {path} not found")})),
        )
            .into_response()
    } else {
        (
            StatusCode::NOT_FOUND,
            Html(format!(
                "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>404 not found</title></head>\
<body><h1>404 not found</h1><p>No route for {}</p><p><a href=\"/\">Back to card detector</a></p></body></html>",
                escape_html(path)
            )),
        )
            .into_response()
    }
}

fn build_router(state: Shared) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/api/status", get(api_status))
        .route("/api/index", get(api_index))
        .route("/api/index/{id}", get(api_card))
        .route("/api/cards/{id}", get(api_card))
        .route("/api/cards/{id}/image", get(api_card_image))
        .route("/api/identify", post(api_identify))
        .route("/api/detect", post(api_detect))
        .route("/api/annotate", post(api_annotate))
        .route("/api/fixtures", get(api_fixtures))
        .route("/api/fixtures/{*path}", get(api_fixture_file))
        .route("/api/import", post(api_import))
        .route("/api/export", get(api_export))
        .route("/api/dataset", get(api_dataset))
        .route("/api/transform", post(api_transform))
        .route("/api/yolo", get(api_yolo))
        .route("/api/yolo/infer", post(api_yolo_infer))
        .route("/api/limitations", get(api_limitations))
        .route("/", get(ui_index))
        .route("/assets/{*path}", get(static_asset))
        .fallback(fallback)
        .with_state(state)
}
