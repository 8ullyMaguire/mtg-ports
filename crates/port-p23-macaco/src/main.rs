//! P23 — clean-room macaco parity port.
//!
//! File-per-card collection organiser: folder scanning of `[edition.number.language]`
//! files, duplicate-safe naming, user-folder moves/deletes, text import/export
//! (Macaco/ManaBox/Deckstats), Delver Lens backup import, metadata set/printing
//! search with locale/price resolution, filter grammar, statistics, themes,
//! image cache/import and JPEG validation. Embedded SQLite, migrations, fixtures
//! and UI; CLI + HTTP; no Electron/Node and no network scraping.

#![allow(dead_code)] // retained parity helper surface shared with tests/fixtures
mod core;

use anyhow::{anyhow, bail, Context, Result};
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path as AxPath, Query as AxQuery, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use core::{
    b64_decode, cache_paths, card_identifier, card_price, Card, collection_cards, collection_printings,
    deckstats_cards_export, deckstats_export_map, import_text, is_jpeg,
    macaco_cards_export, macaco_export_map, manabox_cards_export, manabox_export_map,
    next_card_filename, owned_counts, parse_cache_name, parse_filename,
    parse_metadata_doc, parse_metadata_value, resolve_theme_mode, scan_collection,
    scryfall_image_url, stats_read, theme_key, theme_label, theme_scheme, theme_tokens,
    valid_cache_name_for_delete, variant_list, FilterState, MetadataDoc, Settings,
    ATTRIBUTION, THEME_LIST,
};
use port_core::{health_payload, open_db, record_provenance, resolve_data_dir, sha256_hex};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const PORT_ID: &str = "p23-macaco";
const MIGRATION: (&str, &str) = (
    "0001_init",
    include_str!("../migrations/0001_init.sql"),
);
const FIXTURE_METADATA: &str = include_str!("../fixtures/metadata.json");
const FIXTURE_SETS: &str = include_str!("../fixtures/sets.json");
const FIXTURE_MANIFEST: &str = include_str!("../fixtures/sample-manifest.json");
const FIXTURE_IMPORT_MACACO: &str = include_str!("../fixtures/import-macaco.txt");
const FIXTURE_IMPORT_MANABOX: &str = include_str!("../fixtures/import-manabox.txt");
const FIXTURE_IMPORT_DECKSTATS: &str = include_str!("../fixtures/import-deckstats.dec");
const BACKSIDE: &[u8] = include_bytes!("../fixtures/backside.jpg");
const NOTICE_TEXT: &str = include_str!("../NOTICE.md");
const ROUTE_COUNT: usize = 34;

const SAMPLE_FILES: &[(&str, &[u8])] = &[
    ("[c21.263.en].jpg", include_bytes!("../fixtures/sample-collection/[c21.263.en].jpg")),
    ("Sol Ring [c21.263.en](2).jpg", include_bytes!("../fixtures/sample-collection/Sol Ring [c21.263.en](2).jpg")),
    ("Binder/[m21.176.en].jpg", include_bytes!("../fixtures/sample-collection/Binder/[m21.176.en].jpg")),
    ("Binder/[m21.176.de].jpg", include_bytes!("../fixtures/sample-collection/Binder/[m21.176.de].jpg")),
    ("Binder/Foil/[eld.60.en.f].jpg", include_bytes!("../fixtures/sample-collection/Binder/Foil/[eld.60.en.f].jpg")),
    ("Binder/Trade/[eld.331.en].jpg", include_bytes!("../fixtures/sample-collection/Binder/Trade/[eld.331.en].jpg")),
    ("Sideboard/[mid.19.en].jpg", include_bytes!("../fixtures/sample-collection/Sideboard/[mid.19.en].jpg")),
    (".hidden/Card [c21.263.en].jpg", include_bytes!("../fixtures/sample-collection/.hidden/Card [c21.263.en].jpg")),
    ("notes.txt", include_bytes!("../fixtures/sample-collection/notes.txt")),
    ("Broken [C21].jpg", include_bytes!("../fixtures/sample-collection/Broken [C21].jpg")),
];

type Db = Arc<Mutex<Connection>>;
type ApiError = (StatusCode, Json<Value>);
type ApiResult = std::result::Result<Value, ApiError>;

#[derive(rust_embed::RustEmbed)]
#[folder = "assets/"]
struct CrateAssets;

#[derive(Clone)]
struct AppState {
    db: Db,
    data_dir: Arc<PathBuf>,
    current_folder: Arc<Mutex<Option<String>>>,
}

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

#[derive(ClapParser)]
#[command(
    name = "port-p23-macaco",
    version,
    about = "Local clean-room macaco file-per-card collection organiser (no Electron/Node, no scraping)"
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
        #[arg(long, default_value = "127.0.0.1:18123")]
        addr: String,
    },
    Scan {
        folder: PathBuf,
        #[arg(long)]
        remember: bool,
        #[arg(long)]
        query: Option<String>,
    },
    Collection {
        #[arg(long)]
        folder: Option<PathBuf>,
        #[arg(long)]
        query: Option<String>,
    },
    Add {
        #[arg(long)]
        edition: String,
        #[arg(long)]
        number: String,
        #[arg(long)]
        language: String,
        #[arg(long, default_value = ".")]
        folder: String,
        #[arg(long)]
        foil: bool,
        #[arg(long)]
        image: Option<PathBuf>,
    },
    Move {
        #[arg(long)]
        fsurl: PathBuf,
        #[arg(long)]
        folder: String,
        #[arg(long = "collection-root")]
        collection_root: Option<PathBuf>,
    },
    Delete {
        #[arg(long)]
        fsurl: PathBuf,
    },
    Preview {
        #[arg(long)]
        edition: String,
        #[arg(long)]
        number: String,
        #[arg(long)]
        language: Option<String>,
        #[arg(long)]
        foil: bool,
    },
    Sets,
    SetCards {
        edition: String,
    },
    Search {
        query: String,
        #[arg(long, default_value_t = 400)]
        limit: usize,
    },
    Card {
        edition: String,
        number: String,
    },
    Mkdir {
        folder: String,
        #[arg(long = "collection-root")]
        collection_root: Option<PathBuf>,
    },
    Cache {
        #[arg(long)]
        check: bool,
        #[arg(long)]
        delete: Vec<String>,
        #[arg(long = "import-file")]
        import_file: Option<PathBuf>,
        #[arg(long)]
        edition: Option<String>,
        #[arg(long)]
        number: Option<String>,
        #[arg(long)]
        language: Option<String>,
        #[arg(long)]
        foil: bool,
        #[arg(long, default_value = "full")]
        variant: String,
    },
    Images {
        edition: String,
        #[arg(long)]
        download: bool,
    },
    ImportText {
        file: PathBuf,
        #[arg(long, default_value = ".")]
        folder: String,
        #[arg(long = "collection-root")]
        collection_root: Option<PathBuf>,
        #[arg(long)]
        format: Option<String>,
    },
    ImportDelver {
        file: PathBuf,
        #[arg(long, default_value = ".")]
        folder: String,
        #[arg(long = "collection-root")]
        collection_root: Option<PathBuf>,
        #[arg(long)]
        mapping: Option<PathBuf>,
    },
    Export {
        file: PathBuf,
        #[arg(long, default_value = "auto")]
        format: String,
        #[arg(long)]
        folder: Option<String>,
        #[arg(long = "collection-root")]
        collection_root: Option<PathBuf>,
    },
    ImportMetadata {
        file: PathBuf,
    },
    Settings,
    SetSettings {
        #[arg(long)]
        language: Option<String>,
        #[arg(long)]
        currency: Option<String>,
        #[arg(long = "ui-language")]
        ui_language: Option<String>,
        #[arg(long)]
        theme: Option<String>,
        #[arg(long = "dark-mode")]
        dark_mode: Option<String>,
        #[arg(long = "empty-folders")]
        empty_folders: Option<bool>,
    },
    Statistics {
        #[arg(long)]
        folder: Option<String>,
        #[arg(long = "collection-root")]
        collection_root: Option<PathBuf>,
    },
    Duplicates {
        #[arg(long = "collection-root")]
        collection_root: Option<PathBuf>,
    },
    Provenance,
    Imports,
    Fixture {
        dir: PathBuf,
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
    let _ = cli.headless;
    let data_dir = resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let conn = open_db(&data_dir, &[MIGRATION])?;
    seed_if_empty(&conn, &data_dir)?;

    let mut global_import_summary: Option<Value> = None;
    if let Some(path) = &cli.import {
        let raw = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
        let source = format!("file:{}", path.display());
        let trimmed = raw.trim_start();
        let is_metadata = trimmed.starts_with('{') && serde_json::from_str::<Value>(&raw).ok().map(|value| {
            let has_wrapper_keys = ["data", "schema", "locales", "sets", "attribution"]
                .iter().any(|key| value.get(key).is_some());
            let looks_like_sets = value.as_object().map(|obj| {
                !obj.is_empty() && obj.values().all(|set| {
                    set.as_object().and_then(|printings| printings.values().next())
                        .and_then(|card| card.get("name")).is_some()
                })
            }).unwrap_or(false);
            has_wrapper_keys || looks_like_sets
        }).unwrap_or(false);
        if is_metadata {
            global_import_summary = Some(import_metadata_text(&conn, &data_dir, &raw, &source)?);
        } else {
            let settings = read_settings(&conn)?;
            let doc = load_metadata(&conn)?;
            let root = if !settings.path.is_empty() {
                PathBuf::from(&settings.path)
            } else {
                data_dir.join("Inbox")
            };
            fs::create_dir_all(&root).ok();
            global_import_summary = Some(import_text_flow(
                &conn, &data_dir, &doc, &settings, &root, &raw, ".", &source,
            )?);
        }
        eprintln!("imported {}", path.display());
    }
    let mut global_export_summary: Option<Value> = None;
    if let Some(path) = &cli.export {
        global_export_summary = Some(export_snapshot_file(&conn, &data_dir, path)?);
        eprintln!("exported state to {}", path.display());
    }

    let command = match cli.command {
        Some(command) => command,
        None => {
            if let Some(summary) = global_import_summary {
                print_json(&summary);
                return Ok(());
            }
            if let Some(summary) = global_export_summary {
                print_json(&summary);
                return Ok(());
            }
            Command::Serve {
                addr: "127.0.0.1:18123".into(),
            }
        }
    };

    match command {
        Command::Serve { addr } => {
            let settings = read_settings(&conn)?;
            let current = if settings.path.is_empty() { None } else { Some(settings.path.clone()) };
            let state = AppState {
                db: Arc::new(Mutex::new(conn)),
                data_dir: Arc::new(data_dir),
                current_folder: Arc::new(Mutex::new(current)),
            };
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(async move {
                let app = router(state);
                let listener = tokio::net::TcpListener::bind(&addr).await?;
                eprintln!("port-p23-macaco listening on http://{addr}");
                axum::serve(listener, app).await?;
                Ok::<(), anyhow::Error>(())
            })?;
        }
        Command::Scan { folder, remember, query } => {
            let settings = read_settings(&conn)?;
            let doc = load_metadata(&conn)?;
            let root = folder.canonicalize().unwrap_or(folder.clone());
            let mut collection = scan_collection(&root)?;
            apply_metadata(&mut collection, &doc, &settings);
            if remember {
                let mut updated = settings.clone();
                updated.path = root.display().to_string();
                write_settings(&conn, &updated)?;
            }
            print_json(&collection_payload(&root, &collection, query.as_deref()));
        }
        Command::Collection { folder, query } => {
            let settings = read_settings(&conn)?;
            let doc = load_metadata(&conn)?;
            let root = resolve_folder(&settings, folder.as_deref().and_then(|p| p.to_str()))?;
            let mut collection = scan_collection(&root)?;
            apply_metadata(&mut collection, &doc, &settings);
            print_json(&collection_payload(&root, &collection, query.as_deref()));
        }
        Command::Add { edition, number, language, folder, foil, image } => {
            let settings = read_settings(&conn)?;
            let doc = load_metadata(&conn)?;
            let root = resolve_root(&settings, None)?;
            let explicit = match &image {
                Some(path) => Some(fs::read(path).with_context(|| format!("read {}", path.display()))?),
                None => None,
            };
            if let Some(bytes) = &explicit {
                if !is_jpeg(bytes) { bail!("invalid_image: supplied file is not a JPEG (ff d8 ff header required)"); }
            }
            validate_folder(&folder)?;
            let mut card = Card::default_from(&edition, &number, &language, &folder, foil, &root);
            write_card_file(&data_dir, &root, &mut card, &doc, &settings, false, false, explicit.as_deref(), None)?;
            print_json(&json!({
                "object": "card",
                "card": card,
                "preview": preview_payload(&data_dir, &card, &doc, &settings)?
            }));
        }
        Command::Move { fsurl, folder, collection_root } => {
            let settings = read_settings(&conn)?;
            let doc = load_metadata(&conn)?;
            let root = resolve_root(&settings, collection_root.as_deref())?;
            validate_folder(&folder)?;
            let card = move_card_file(&data_dir, &root, &fsurl, &folder, &doc, &settings)?;
            print_json(&serde_json::to_value(&card)?);
        }
        Command::Delete { fsurl } => {
            let deleted = delete_card_file(&fsurl)?;
            print_json(&json!({"object":"delete","fsurl":fsurl.display().to_string(),"deleted":deleted}));
        }
        Command::Preview { edition, number, language, foil } => {
            let settings = read_settings(&conn)?;
            let doc = load_metadata(&conn)?;
            let mut card = Card::default_from(&edition, &number, &language.unwrap_or_else(|| settings.language.clone()), ".", foil, Path::new(""));
            card.metadata = doc.query(&mut card, &settings.currency);
            print_json(&preview_payload(&data_dir, &card, &doc, &settings)?);
        }
        Command::Sets => {
            let settings = read_settings(&conn)?;
            let doc = load_metadata(&conn)?;
            let collection = load_collection_if_available(&settings, &doc)?;
            print_json(&sets_payload(&doc, &collection));
        }
        Command::SetCards { edition } => {
            let settings = read_settings(&conn)?;
            let doc = load_metadata(&conn)?;
            let collection = load_collection_if_available(&settings, &doc)?;
            print_json(&json!({
                "object": "set_cards",
                "edition": edition.to_uppercase(),
                "cards": decorate_meta_cards(&doc, &collection, &settings, &data_dir, doc.set_cards(&edition))
            }));
        }
        Command::Search { query, limit } => {
            let settings = read_settings(&conn)?;
            let doc = load_metadata(&conn)?;
            let collection = load_collection_if_available(&settings, &doc)?;
            let results = decorate_meta_cards(&doc, &collection, &settings, &data_dir, doc.search(&query, limit));
            print_json(&json!({"object":"search","query":query,"total":results.len(),"cards":results}));
        }
        Command::Card { edition, number } => {
            let settings = read_settings(&conn)?;
            let doc = load_metadata(&conn)?;
            let collection = load_collection_if_available(&settings, &doc)?;
            if doc.set_cards(&edition).iter().all(|c| !c["number"].as_str().map(|n| n.eq_ignore_ascii_case(&number)).unwrap_or(false)) {
                bail!("not_found: card {edition} {number} not found");
            }
            print_json(&metadata_card_payload(&doc, &settings, &collection, &edition, &number));
        }
        Command::Mkdir { folder, collection_root } => {
            let settings = read_settings(&conn)?;
            let root = resolve_root(&settings, collection_root.as_deref())?;
            validate_folder(&folder)?;
            let path = root.join(&folder);
            fs::create_dir_all(&path).with_context(|| format!("create {}", path.display()))?;
            print_json(&json!({"object":"folder","root":root.display().to_string(),"folder":folder,"created":true,"path":path.display().to_string()}));
        }
        Command::Cache { check, delete, import_file, edition, number, language, foil, variant } => {
            if let Some(file) = import_file {
                let ed = edition.ok_or_else(|| anyhow!("--edition is required with --import"))?;
                let num = number.ok_or_else(|| anyhow!("--number is required with --import"))?;
                let lang = language.unwrap_or_else(|| read_settings(&conn).map(|s| s.language).unwrap_or_else(|_| "en".into()));
                let bytes = fs::read(&file).with_context(|| format!("read {}", file.display()))?;
                print_json(&import_image_bytes(&conn, &data_dir, &ed, &num, &lang, foil, &variant, &bytes)?);
            } else if !delete.is_empty() {
                let settings = read_settings(&conn)?;
                let doc = load_metadata(&conn)?;
                let collection = load_collection_if_available(&settings, &doc)?;
                print_json(&cache_delete_value(&data_dir, &collection, &delete)?);
            } else if check {
                let settings = read_settings(&conn)?;
                let doc = load_metadata(&conn)?;
                let collection = load_collection_if_available(&settings, &doc)?;
                print_json(&cache_check_value(&data_dir, &collection));
            } else {
                let settings = read_settings(&conn)?;
                let doc = load_metadata(&conn)?;
                let collection = load_collection_if_available(&settings, &doc)?;
                print_json(&cache_entries_payload(&data_dir, &collection));
            }
        }
        Command::Images { edition, download } => {
            if download {
                bail!("network_disabled: live Scryfall image download is not permitted in this clean-room local-first port; use cache --import FILE or a user-supplied image fixture");
            }
            let settings = read_settings(&conn)?;
            let doc = load_metadata(&conn)?;
            let collection = load_collection_if_available(&settings, &doc)?;
            print_json(&images_plan_value(&doc, &settings, &collection, &data_dir, &edition));
        }
        Command::ImportText { file, folder, collection_root, format } => {
            let settings = read_settings(&conn)?;
            let doc = load_metadata(&conn)?;
            let root = resolve_root(&settings, collection_root.as_deref())?;
            validate_folder(&folder)?;
            if let Some(fmt) = &format {
                let f = fmt.trim().to_ascii_lowercase();
                if !["auto", "macaco", "text", "manabox", "deckstats"].contains(&f.as_str()) {
                    bail!("bad_query: unknown import format `{fmt}`; expected auto|macaco|manabox|deckstats");
                }
            }
            let raw = fs::read_to_string(&file).with_context(|| format!("read {}", file.display()))?;
            let source = format!("file:{}", file.display());
            print_json(&import_text_flow(&conn, &data_dir, &doc, &settings, &root, &raw, &folder, &source)?);
        }
        Command::ImportDelver { file, folder, collection_root, mapping } => {
            let settings = read_settings(&conn)?;
            let doc = load_metadata(&conn)?;
            let root = resolve_root(&settings, collection_root.as_deref())?;
            validate_folder(&folder)?;
            let mapping_path = mapping.unwrap_or_else(|| data_dir.join("db").join("delverlens.sqlite"));
            let source = format!("file:{}", file.display());
            print_json(&import_delver_flow(&conn, &data_dir, &doc, &settings, &root, &file, &mapping_path, &folder, &source)?);
        }
        Command::Export { file, format, folder, collection_root } => {
            let settings = read_settings(&conn)?;
            let doc = load_metadata(&conn)?;
            let root = resolve_root(&settings, collection_root.as_deref())?;
            let fmt = resolve_export_format(&format, &file.display().to_string())?;
            let mut collection = scan_collection(&root)?;
            apply_metadata(&mut collection, &doc, &settings);
            let exported = export_text_value(&collection, &fmt, folder.as_deref())?;
            let text = exported["text"].as_str().unwrap_or("");
            fs::write(&file, text.as_bytes()).with_context(|| format!("write {}", file.display()))?;
            let _ = fs::set_permissions(&file, fs::Permissions::from_mode(0o600));
            print_json(&json!({
                "object": "export_written",
                "format": fmt,
                "file": file.display().to_string(),
                "bytes": text.len(),
                "sha256": sha256_hex(text.as_bytes())
            }));
        }
        Command::ImportMetadata { file } => {
            let raw = fs::read_to_string(&file).with_context(|| format!("read {}", file.display()))?;
            let source = format!("file:{}", file.display());
            print_json(&import_metadata_text(&conn, &data_dir, &raw, &source)?);
        }
        Command::Settings => {
            print_json(&settings_value(&read_settings(&conn)?));
        }
        Command::SetSettings { language, currency, ui_language, theme, dark_mode, empty_folders } => {
            let mut body = serde_json::Map::new();
            if let Some(v) = language { body.insert("language".into(), json!(v)); }
            if let Some(v) = currency { body.insert("currency".into(), json!(v)); }
            if let Some(v) = ui_language { body.insert("uiLanguage".into(), json!(v)); }
            if let Some(v) = theme { body.insert("theme".into(), json!(v)); }
            if let Some(v) = dark_mode { body.insert("darkMode".into(), json!(v)); }
            if let Some(v) = empty_folders { body.insert("emptyFolders".into(), json!(v)); }
            let (updated, rescan) = update_settings(&conn, &Value::Object(body))?;
            let mut value = settings_value(&updated);
            value["rescan"] = json!(rescan);
            if rescan && !updated.path.is_empty() {
                if let Ok(doc) = load_metadata(&conn) {
                    if let Ok(mut collection) = scan_collection(Path::new(&updated.path)) {
                        apply_metadata(&mut collection, &doc, &updated);
                        value["collection_cards"] = json!(collection_cards(&collection).len());
                    }
                }
            }
            print_json(&value);
        }
        Command::Statistics { folder, collection_root } => {
            let settings = read_settings(&conn)?;
            let doc = load_metadata(&conn)?;
            let root = resolve_root(&settings, collection_root.as_deref())?;
            let mut collection = scan_collection(&root)?;
            apply_metadata(&mut collection, &doc, &settings);
            let (cards, title) = match folder.as_deref() {
                Some(f) => (collection.get(f).cloned().unwrap_or_default(), f.to_string()),
                None => (collection_cards(&collection), ".".to_string()),
            };
            let mut stats = stats_read(&cards, &title);
            stats["object"] = json!("statistics");
            print_json(&stats);
        }
        Command::Duplicates { collection_root } => {
            let settings = read_settings(&conn)?;
            let doc = load_metadata(&conn)?;
            let root = resolve_root(&settings, collection_root.as_deref())?;
            let mut collection = scan_collection(&root)?;
            apply_metadata(&mut collection, &doc, &settings);
            print_json(&duplicates_value(&collection));
        }
        Command::Provenance => {
            print_json(&provenance_value(&conn, &data_dir)?);
        }
        Command::Imports => {
            print_json(&imports_value(&conn)?);
        }
        Command::Fixture { dir } => {
            print_json(&materialize_fixture(&conn, &data_dir, &dir)?);
        }
    }
    Ok(())
}

fn print_json(value: &Value) {
    println!("{}", serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".into()));
}

impl Card {
    fn default_from(edition: &str, number: &str, language: &str, folder: &str, foil: bool, root: &Path) -> Card {
        Card {
            name: String::new(),
            edition: edition.to_string(),
            number: number.to_string(),
            language: language.to_string(),
            foil,
            collection: root.display().to_string(),
            folder: folder.to_string(),
            file: String::new(),
            mtime: 0,
            fsurl: String::new(),
            metadata: json!({}),
        }
    }
}

// ---------------------------------------------------------------------------
// Settings, metadata and SQLite storage
// ---------------------------------------------------------------------------

fn read_settings(conn: &Connection) -> Result<Settings> {
    let raw: Option<String> = conn
        .query_row("SELECT value FROM settings WHERE key = 'settings'", [], |r| r.get(0))
        .optional()?;
    if let Some(raw) = raw {
        if let Ok(value) = serde_json::from_str::<Value>(&raw) {
            return Ok(Settings::from_json(&value));
        }
    }
    Ok(Settings::default())
}

fn write_settings(conn: &Connection, settings: &Settings) -> Result<()> {
    conn.execute(
        "INSERT INTO settings(key, value) VALUES ('settings', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![serde_json::to_string_pretty(settings)?],
    )?;
    Ok(())
}

fn settings_value(settings: &Settings) -> Value {
    let mut value = serde_json::to_value(settings).unwrap_or_else(|_| json!({}));
    value["object"] = json!("settings");
    value["themeResolved"] = json!(resolve_theme_mode(&settings.theme, &settings.dark_mode, false));
    value["themes"] = json!(THEME_LIST);
    value
}

fn update_settings(conn: &Connection, body: &Value) -> Result<(Settings, bool)> {
    let current = read_settings(conn)?;
    let mut updated = current.clone();
    if let Some(v) = body.get("language").and_then(Value::as_str) { updated.language = v.to_string(); }
    if let Some(v) = body.get("currency").and_then(Value::as_str) { updated.currency = v.to_string(); }
    if let Some(v) = body.get("uiLanguage").and_then(Value::as_str) { updated.ui_language = v.to_string(); }
    if let Some(v) = body.get("theme").and_then(Value::as_str) {
        if !v.is_empty() { updated.theme = v.to_string(); }
    }
    if let Some(v) = body.get("darkMode").and_then(Value::as_str) {
        if ["light", "dark", "auto"].contains(&v) { updated.dark_mode = v.to_string(); }
    }
    if let Some(v) = body.get("emptyFolders").and_then(Value::as_bool) {
        updated.empty_folders = v;
    }
    let rescan = updated.language != current.language || updated.currency != current.currency;
    write_settings(conn, &updated)?;
    Ok((updated, rescan))
}

fn seed_if_empty(conn: &Connection, data_dir: &Path) -> Result<()> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM metadata_state", [], |r| r.get(0))?;
    if count == 0 {
        let doc = parse_metadata_doc(FIXTURE_METADATA).context("parse embedded metadata fixture")?;
        let sha = sha256_hex(FIXTURE_METADATA.as_bytes());
        conn.execute(
            "INSERT INTO metadata_state(id, payload_json, sha256, source) VALUES (1, ?1, ?2, 'embedded:fixtures/metadata.json')",
            params![FIXTURE_METADATA, sha],
        )?;
        conn.execute(
            "INSERT INTO imports(kind, source, sha256, bytes, summary_json) VALUES ('metadata', 'embedded:fixtures/metadata.json', ?1, ?2, ?3)",
            params![sha, FIXTURE_METADATA.len() as i64, json!({"sets":doc.data.len(),"cards":doc.total_cards(),"locales":doc.locales.len()}).to_string()],
        )?;
        record_provenance(data_dir, "embedded:fixtures/metadata.json", &sha, FIXTURE_METADATA.len())?;
    }
    Ok(())
}

fn load_metadata(conn: &Connection) -> Result<MetadataDoc> {
    let raw: Option<String> = conn
        .query_row("SELECT payload_json FROM metadata_state WHERE id = 1", [], |r| r.get(0))
        .optional()?;
    let raw = raw.ok_or_else(|| anyhow!("metadata_state is empty"))?;
    parse_metadata_doc(&raw)
}

fn import_metadata_text(conn: &Connection, data_dir: &Path, raw: &str, source: &str) -> Result<Value> {
    let mut doc = parse_metadata_doc(raw)?;
    if doc.sets.is_empty() {
        doc.sets = serde_json::from_str(FIXTURE_SETS).context("parse embedded sets fixture")?;
    }
    let normalized = serde_json::to_string(&doc)?;
    let raw_sha = sha256_hex(raw.as_bytes());
    let stored_sha = sha256_hex(normalized.as_bytes());
    conn.execute(
        "INSERT INTO metadata_state(id, payload_json, sha256, source) VALUES (1, ?1, ?2, ?3)
         ON CONFLICT(id) DO UPDATE SET payload_json = excluded.payload_json, sha256 = excluded.sha256,
           source = excluded.source, imported_at = datetime('now')",
        params![normalized, stored_sha, source],
    )?;
    let summary = json!({
        "object": "metadata_import",
        "sets": doc.data.len(),
        "cards": doc.total_cards(),
        "locales": doc.locales.len(),
        "sha256": raw_sha,
        "source": source
    });
    conn.execute(
        "INSERT INTO imports(kind, source, sha256, bytes, summary_json) VALUES ('metadata', ?1, ?2, ?3, ?4)",
        params![source, raw_sha, raw.len() as i64, summary.to_string()],
    )?;
    record_provenance(data_dir, source, &raw_sha, raw.len())?;
    Ok(summary)
}

fn apply_metadata(collection: &mut BTreeMap<String, Vec<Card>>, doc: &MetadataDoc, settings: &Settings) {
    for cards in collection.values_mut() {
        for card in cards {
            let meta = doc.query(card, &settings.currency);
            card.metadata = meta;
        }
    }
}

fn resolve_folder(settings: &Settings, folder: Option<&str>) -> Result<PathBuf> {
    if let Some(f) = folder {
        return Ok(PathBuf::from(f));
    }
    if !settings.path.is_empty() {
        return Ok(PathBuf::from(&settings.path));
    }
    bail!("no collection folder selected; pass --folder or open one with `scan --remember`")
}

fn resolve_root(settings: &Settings, explicit: Option<&Path>) -> Result<PathBuf> {
    if let Some(root) = explicit {
        return Ok(root.to_path_buf());
    }
    if !settings.path.is_empty() {
        return Ok(PathBuf::from(&settings.path));
    }
    bail!("no collection folder selected; pass --collection-root or open one with `scan --remember`")
}

fn validate_folder(folder: &str) -> Result<()> {
    if folder.trim().is_empty() { bail!("bad_query: folder must not be empty"); }
    let path = Path::new(folder);
    if path.is_absolute() {
        bail!("bad_query: folder must be relative to the collection root");
    }
    for component in path.components() {
        match component {
            Component::Normal(_) | Component::CurDir => {}
            _ => bail!("bad_query: folder must not contain `..` or a root prefix"),
        }
    }
    Ok(())
}

fn load_collection_if_available(settings: &Settings, doc: &MetadataDoc) -> Result<BTreeMap<String, Vec<Card>>> {
    if settings.path.is_empty() {
        return Ok(BTreeMap::new());
    }
    let root = Path::new(&settings.path);
    if !root.is_dir() {
        return Ok(BTreeMap::new());
    }
    let mut collection = scan_collection(root)?;
    apply_metadata(&mut collection, doc, settings);
    Ok(collection)
}

// ---------------------------------------------------------------------------
// Images and cache
// ---------------------------------------------------------------------------

fn now_millis() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn images_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("images")
}

fn cache_paths_buf(data_dir: &Path, card: &Card) -> (PathBuf, PathBuf) {
    let id = card_identifier(card);
    let dir = images_dir(data_dir);
    (dir.join(format!("full_[{id}].jpg")), dir.join(format!("preview_[{id}].jpg")))
}

fn read_valid_jpeg(path: &Path) -> Option<Vec<u8>> {
    fs::read(path).ok().filter(|bytes| is_jpeg(bytes))
}

fn cached_image_path(data_dir: &Path, card: &Card, preview: Option<bool>) -> Option<PathBuf> {
    let (full, preview_path) = cache_paths_buf(data_dir, card);
    match preview {
        Some(true) => if preview_path.exists() { Some(preview_path) } else { None },
        Some(false) => if full.exists() { Some(full) } else { None },
        None => if full.exists() { Some(full) } else if preview_path.exists() { Some(preview_path) } else { None },
    }
}

fn card_image_bytes(data_dir: &Path, card: &Card, preview: bool, force: bool) -> Result<Vec<u8>> {
    let (full, preview_path) = cache_paths_buf(data_dir, card);
    let requested = if preview { &preview_path } else { &full };
    if !force {
        // macaco's image() prefers a valid full variant even when preview was requested
        if let Some(bytes) = read_valid_jpeg(&full) { return Ok(bytes); }
        if let Some(bytes) = read_valid_jpeg(&preview_path) { return Ok(bytes); }
        if card.foil {
            let mut plain = card.clone();
            plain.foil = false;
            let (plain_full, plain_preview) = cache_paths_buf(data_dir, &plain);
            let plain_file = if preview { &plain_preview } else { &plain_full };
            let fallback_file = if preview { &plain_full } else { &plain_preview };
            if let Some(bytes) = read_valid_jpeg(plain_file).or_else(|| read_valid_jpeg(fallback_file)) {
                if let Some(parent) = requested.parent() { fs::create_dir_all(parent).ok(); }
                fs::write(requested, &bytes).ok();
                let _ = fs::set_permissions(requested, fs::Permissions::from_mode(0o600));
                return Ok(bytes);
            }
        }
    }
    // Live Scryfall fetch is deliberately disabled; upstream falls back to the
    // bundled card back after an English retry, so use the fixture backside.
    Ok(BACKSIDE.to_vec())
}

fn store_cache_bytes(data_dir: &Path, card: &Card, bytes: &[u8], variant: &str) -> Result<Vec<PathBuf>> {
    if !is_jpeg(bytes) {
        bail!("bad_query: image payload is not a JPEG (ff d8 ff header required)");
    }
    let dir = images_dir(data_dir);
    fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
    let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
    let (full, preview) = cache_paths_buf(data_dir, card);
    let mut written = Vec::new();
    let mut write_one = |path: &Path| -> Result<()> {
        fs::write(path, bytes).with_context(|| format!("write {}", path.display()))?;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        written.push(path.to_path_buf());
        Ok(())
    };
    match variant {
        "full" => write_one(&full)?,
        "preview" => write_one(&preview)?,
        "both" => { write_one(&full)?; write_one(&preview)?; }
        other => bail!("bad_request: unknown image variant `{other}`; expected full|preview|both"),
    }
    Ok(written)
}

fn import_image_bytes(
    conn: &Connection,
    data_dir: &Path,
    edition: &str,
    number: &str,
    language: &str,
    foil: bool,
    variant: &str,
    bytes: &[u8],
) -> Result<Value> {
    let mut card = Card::default_from(edition, number, language, ".", foil, Path::new(""));
    card.edition = card.edition.to_lowercase();
    card.number = card.number.to_lowercase();
    card.language = core::language_code(&card.language);
    let variant = variant.trim().to_ascii_lowercase();
    let paths = store_cache_bytes(data_dir, &card, bytes, &variant)?;
    let sha = sha256_hex(bytes);
    record_provenance(data_dir, &format!("image-cache:{}", card_identifier(&card)), &sha, bytes.len())?;
    let source = format!("image-cache:{}", card_identifier(&card));
    let summary = json!({"identifier": card_identifier(&card), "variant": variant, "bytes": bytes.len(), "sha256": sha});
    conn.execute(
        "INSERT INTO imports(kind, source, sha256, bytes, summary_json) VALUES ('image', ?1, ?2, ?3, ?4)",
        params![source, sha, bytes.len() as i64, summary.to_string()],
    )?;
    Ok(json!({
        "object": "cache_import",
        "identifier": card_identifier(&card),
        "edition": card.edition,
        "number": card.number,
        "language": card.language,
        "foil": card.foil,
        "variant": variant,
        "bytes": bytes.len(),
        "sha256": sha,
        "paths": paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>()
    }))
}

fn list_cache_entries(data_dir: &Path) -> Vec<Value> {
    let dir = images_dir(data_dir);
    let Ok(read_dir) = fs::read_dir(&dir) else { return Vec::new(); };
    let mut entries = Vec::new();
    for entry in read_dir.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let Some((kind, identifier, edition)) = parse_cache_name(&name) else { continue; };
        let path = entry.path();
        let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        entries.push((identifier.clone(), json!({
            "name": name,
            "kind": kind,
            "identifier": identifier,
            "edition": edition,
            "path": path.display().to_string(),
            "size": size
        })));
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1["name"].as_str().cmp(&b.1["name"].as_str())));
    entries.into_iter().map(|(_, v)| v).collect()
}

fn cache_entries_payload(data_dir: &Path, collection: &BTreeMap<String, Vec<Card>>) -> Value {
    let used: Vec<String> = collection_cards(collection).iter().map(card_identifier).collect();
    let entries: Vec<Value> = list_cache_entries(data_dir).into_iter().map(|mut e| {
        let id = e["identifier"].as_str().unwrap_or("").to_string();
        e["used"] = json!(used.iter().any(|u| u == &id));
        e
    }).collect();
    json!({"object":"cache","entries":entries,"total":entries.len(),"images_dir":images_dir(data_dir).display().to_string()})
}

fn cache_check_value(data_dir: &Path, collection: &BTreeMap<String, Vec<Card>>) -> Value {
    let used: Vec<String> = collection_cards(collection).iter().map(card_identifier).collect();
    let backside_size = BACKSIDE.len() as u64;
    let mut entries: Vec<Value> = list_cache_entries(data_dir).into_iter().map(|mut e| {
        let id = e["identifier"].as_str().unwrap_or("").to_string();
        let path = PathBuf::from(e["path"].as_str().unwrap_or(""));
        let size = e["size"].as_u64().unwrap_or(0);
        let problem = if size == 0 {
            Some("empty")
        } else if size == backside_size {
            Some("backside")
        } else if !read_valid_jpeg(&path).is_some() {
            Some("broken")
        } else {
            None
        };
        e["used"] = json!(used.iter().any(|u| u == &id));
        e["problem"] = json!(problem);
        e
    }).collect();
    entries.sort_by(|a, b| a["identifier"].as_str().cmp(&b["identifier"].as_str()));
    let mut broken = Vec::new();
    for card in collection_cards(collection) {
        let exists = !card.fsurl.is_empty() && Path::new(&card.fsurl).exists();
        let reason = if !exists {
            Some("missing")
        } else if !read_valid_jpeg(Path::new(&card.fsurl)).is_some() {
            Some("broken")
        } else {
            None
        };
        if let Some(reason) = reason {
            broken.push(json!({
                "fsurl": card.fsurl,
                "identifier": card_identifier(&card),
                "edition": card.edition,
                "number": card.number,
                "language": card.language,
                "foil": card.foil,
                "folder": card.folder,
                "collection": card.collection,
                "reason": reason
            }));
        }
    }
    json!({"object":"cache_check","entries":entries,"broken":broken})
}

fn cache_delete_value(data_dir: &Path, collection: &BTreeMap<String, Vec<Card>>, names: &[String]) -> Result<Value> {
    let mut removed = Vec::new();
    for name in names {
        if !valid_cache_name_for_delete(name) { continue; }
        let path = images_dir(data_dir).join(name);
        if path.exists() {
            fs::remove_file(&path).with_context(|| format!("remove {}", path.display()))?;
            removed.push(name.clone());
        }
    }
    let mut payload = cache_entries_payload(data_dir, collection);
    payload["object"] = json!("cache_delete");
    payload["removed"] = json!(removed);
    Ok(payload)
}

fn images_plan_value(
    doc: &MetadataDoc,
    settings: &Settings,
    collection: &BTreeMap<String, Vec<Card>>,
    data_dir: &Path,
    edition: &str,
) -> Value {
    let owned = collection_printings(collection);
    let mut missing = Vec::new();
    for raw in doc.set_cards(edition) {
        let number = raw["number"].as_str().unwrap_or("").to_string();
        let key = format!("{}.{}", edition.to_lowercase(), number.to_lowercase());
        if owned.contains_key(&key) { continue; }
        let query = Card::default_from(&edition.to_lowercase(), &number.to_lowercase(), &settings.language, ".", false, Path::new(""));
        let (full, _) = cache_paths_buf(data_dir, &query);
        if full.exists() { continue; }
        missing.push(json!({
            "edition": query.edition,
            "number": query.number,
            "language": core::language_code(&query.language),
            "foil": false
        }));
    }
    json!({
        "object": "download_plan",
        "edition": edition.to_uppercase(),
        "total": missing.len(),
        "missing": missing,
        "network": "disabled",
        "status": "blocked",
        "reason": "network_disabled: live Scryfall image download is not permitted in this local-first clean-room port; import user or fixture images into the cache with cache --import/--delete or POST /api/cache/import"
    })
}

// ---------------------------------------------------------------------------
// Collection writes, moves, imports and exports
// ---------------------------------------------------------------------------

fn write_card_file(
    data_dir: &Path,
    root: &Path,
    card: &mut Card,
    doc: &MetadataDoc,
    settings: &Settings,
    keep_image: bool,
    force: bool,
    explicit_image: Option<&[u8]>,
    current_fsurl: Option<&str>,
) -> Result<()> {
    if card.edition.trim().is_empty() || card.number.trim().is_empty() || card.language.trim().is_empty() {
        bail!("bad_request: edition, number and language are required");
    }
    validate_folder(&card.folder)?;
    let oldurl = current_fsurl.map(str::to_string).or_else(|| if card.fsurl.is_empty() { None } else { Some(card.fsurl.clone()) });
    card.collection = root.display().to_string();
    card.metadata = doc.query(card, &settings.currency);
    let (filename, fsurl) = next_card_filename(root, &card.folder, card, oldurl.as_deref())?;
    let target = Path::new(&fsurl);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    let bytes = if let Some(explicit) = explicit_image {
        if !is_jpeg(explicit) {
            bail!("bad_query: image payload is not a JPEG (ff d8 ff header required)");
        }
        Some(explicit.to_vec())
    } else if !keep_image {
        Some(card_image_bytes(data_dir, card, false, force)?)
    } else {
        None
    };
    if let Some(old) = &oldurl {
        if Path::new(old).exists() && old != &fsurl {
            fs::rename(old, &fsurl).with_context(|| format!("rename {old} -> {fsurl}"))?;
        }
        if !keep_image {
            if let Some(bytes) = &bytes {
                fs::write(&fsurl, bytes).with_context(|| format!("write {fsurl}"))?;
            }
        }
    } else if let Some(bytes) = &bytes {
        fs::write(&fsurl, bytes).with_context(|| format!("write {fsurl}"))?;
    }
    if !target.exists() {
        bail!("write failed for {fsurl}");
    }
    card.file = filename;
    card.fsurl = fsurl;
    card.mtime = now_millis();
    Ok(())
}

fn move_card_file(
    data_dir: &Path,
    root: &Path,
    fsurl: &Path,
    folder: &str,
    doc: &MetadataDoc,
    settings: &Settings,
) -> Result<Card> {
    if !fsurl.is_file() {
        bail!("not_found: card file {} not found", fsurl.display());
    }
    let fname = fsurl.file_name().and_then(|n| n.to_str()).ok_or_else(|| anyhow!("bad_query: invalid card path"))?;
    let parsed = parse_filename(fname).ok_or_else(|| anyhow!("bad_query: filename does not match macaco card convention: {fname}"))?;
    let mut card = Card {
        name: parsed.name,
        edition: parsed.edition,
        number: parsed.number,
        language: parsed.language,
        foil: parsed.foil,
        collection: root.display().to_string(),
        folder: folder.to_string(),
        file: fname.to_string(),
        mtime: now_millis(),
        fsurl: fsurl.display().to_string(),
        metadata: json!({}),
    };
    validate_folder(folder)?;
    let old = card.fsurl.clone();
    write_card_file(data_dir, root, &mut card, doc, settings, true, false, None, Some(&old))?;
    Ok(card)
}

fn update_card_file(
    data_dir: &Path,
    root: &Path,
    fsurl: &Path,
    edition: &str,
    number: &str,
    language: &str,
    foil: bool,
    folder: &str,
    doc: &MetadataDoc,
    settings: &Settings,
) -> Result<Card> {
    if !fsurl.is_file() {
        bail!("not_found: card file {} not found", fsurl.display());
    }
    validate_folder(folder)?;
    let fname = fsurl.file_name().and_then(|n| n.to_str()).ok_or_else(|| anyhow!("bad_query: invalid card path"))?;
    let parsed = parse_filename(fname).ok_or_else(|| anyhow!("bad_query: filename does not match macaco card convention: {fname}"))?;
    let existing_folder = fsurl.parent().and_then(|p| p.strip_prefix(root).ok())
        .map(|p| if p.as_os_str().is_empty() { ".".to_string() } else { p.to_string_lossy().to_string() })
        .unwrap_or_default();
    let unchanged = parsed.edition.eq_ignore_ascii_case(edition.trim())
        && parsed.number.eq_ignore_ascii_case(number.trim())
        && parsed.language.eq_ignore_ascii_case(language.trim())
        && parsed.foil == foil
        && existing_folder == folder;
    let mut card = Card::default_from(edition.trim(), number.trim(), language.trim(), folder, foil, root);
    card.name = parsed.name.clone();
    card.file = fname.to_string();
    card.fsurl = fsurl.display().to_string();
    if unchanged {
        card.metadata = doc.query(&mut card, &settings.currency);
        if let Some(name) = card.metadata.get("name").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            card.name = name.to_string();
        }
        return Ok(card);
    }
    let old = card.fsurl.clone();
    write_card_file(data_dir, root, &mut card, doc, settings, true, false, None, Some(&old))?;
    if let Some(name) = card.metadata.get("name").and_then(Value::as_str).filter(|s| !s.is_empty()) {
        card.name = name.to_string();
    }
    Ok(card)
}

fn delete_card_file(fsurl: &Path) -> Result<bool> {
    if fsurl.exists() && fsurl.is_file() {
        fs::remove_file(fsurl).with_context(|| format!("remove {}", fsurl.display()))?;
        Ok(true)
    } else {
        Ok(false)
    }
}

fn import_text_flow(
    conn: &Connection,
    data_dir: &Path,
    doc: &MetadataDoc,
    settings: &Settings,
    root: &Path,
    raw: &str,
    folder: &str,
    source: &str,
) -> Result<Value> {
    let parsed = import_text(raw, folder);
    if parsed.is_empty() {
        bail!("bad_query: no importable card lines found");
    }
    let mut added = 0usize;
    let mut folders: BTreeMap<String, usize> = BTreeMap::new();
    for item in parsed {
        let edition = item.edition.unwrap_or_default();
        let number = item.number.unwrap_or_default();
        if edition.trim().is_empty() || number.trim().is_empty() {
            continue;
        }
        let language = item.language.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| settings.language.clone());
        let mut card = Card::default_from(&edition, &number, &language, &item.folder, item.foil, root);
        write_card_file(data_dir, root, &mut card, doc, settings, false, false, None, None)?;
        added += 1;
        *folders.entry(card.folder.clone()).or_insert(0) += 1;
    }
    if added == 0 {
        bail!("bad_query: no valid card lines could be imported");
    }
    let sha = sha256_hex(raw.as_bytes());
    let summary = json!({
        "object": "text_import",
        "cards": added,
        "folders": folders,
        "sha256": sha,
        "source": source
    });
    conn.execute(
        "INSERT INTO imports(kind, source, sha256, bytes, summary_json) VALUES ('text', ?1, ?2, ?3, ?4)",
        params![source, sha, raw.len() as i64, summary.to_string()],
    )?;
    record_provenance(data_dir, source, &sha, raw.len())?;
    Ok(summary)
}

fn import_delver_flow(
    conn: &Connection,
    data_dir: &Path,
    doc: &MetadataDoc,
    settings: &Settings,
    root: &Path,
    backup_path: &Path,
    mapping_path: &Path,
    folder: &str,
    source: &str,
) -> Result<Value> {
    if !mapping_path.is_file() {
        bail!("delver_mapping_missing: Delver Lens mapping database {} is required; supply --mapping or place it at <data-dir>/db/delverlens.sqlite", mapping_path.display());
    }
    let mapping = Connection::open(mapping_path)?;
    let mut editions: HashMap<i64, String> = HashMap::new();
    {
        let mut stmt = mapping.prepare("SELECT _id, tl_abb FROM editions")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        for row in rows { let (id, code) = row?; editions.insert(id, code); }
    }
    let mut delver_cards: HashMap<i64, (String, i64)> = HashMap::new();
    {
        let mut stmt = mapping.prepare("SELECT _id, number, edition FROM cards")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)))?;
        for row in rows { let (id, number, edition) = row?; delver_cards.insert(id, (number, edition)); }
    }
    let backup = Connection::open(backup_path)?;
    let mut lists: HashMap<i64, String> = HashMap::new();
    {
        let mut stmt = backup.prepare("SELECT _id, name FROM lists")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?)))?;
        for row in rows { let (id, name) = row?; lists.insert(id, name.unwrap_or_else(|| "Unknown List".into())); }
    }
    let mut rows_data = Vec::new();
    {
        let mut stmt = backup.prepare("SELECT list, card, foil, language, quantity, image FROM cards")?;
        let rows = stmt.query_map([], |r| {
            let list: Option<i64> = r.get(0)?;
            let card: Option<i64> = r.get(1)?;
            let foil: Option<i64> = r.get(2)?;
            let language: Option<String> = r.get(3)?;
            let quantity: Option<i64> = r.get(4)?;
            let image: Option<Vec<u8>> = r.get(5)?;
            Ok((list, card, foil, language, quantity, image))
        })?;
        for row in rows { rows_data.push(row?); }
    }
    let mut added = 0usize;
    let mut folders: BTreeMap<String, usize> = BTreeMap::new();
    for (list, card_id, foil, language, quantity, image) in rows_data {
        let list_name = list.and_then(|id| lists.get(&id).cloned()).unwrap_or_else(|| "Unknown List".into());
        let row_folder = list_name.replace('/', "-");
        let amount = quantity.unwrap_or(1).max(1);
        let Some((number, edition_id)) = card_id.and_then(|id| delver_cards.get(&id).cloned()) else { continue; };
        let Some(edition) = editions.get(&edition_id).cloned() else { continue; };
        let lang = language.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "English".into());
        let foil = foil.unwrap_or(0) != 0;
        let dest_folder = if row_folder == "." || row_folder.is_empty() { folder.to_string() } else { row_folder };
        for _ in 0..amount {
            let mut card = Card::default_from(&edition, &number, &lang, &dest_folder, foil, root);
            write_card_file(data_dir, root, &mut card, doc, settings, false, false, image.as_deref(), None)?;
            added += 1;
            *folders.entry(dest_folder.clone()).or_insert(0) += 1;
        }
    }
    let raw = fs::read(backup_path).with_context(|| format!("read {}", backup_path.display()))?;
    let sha = sha256_hex(&raw);
    let summary = json!({
        "object": "delver_import",
        "cards": added,
        "folders": folders,
        "sha256": sha,
        "source": source
    });
    conn.execute(
        "INSERT INTO imports(kind, source, sha256, bytes, summary_json) VALUES ('delver', ?1, ?2, ?3, ?4)",
        params![source, sha, raw.len() as i64, summary.to_string()],
    )?;
    record_provenance(data_dir, source, &sha, raw.len())?;
    Ok(summary)
}

fn resolve_export_format(arg: &str, file: &str) -> Result<String> {
    let f = arg.trim().to_ascii_lowercase();
    if f != "auto" {
        return match f.as_str() {
            "macaco" | "text" => Ok("macaco".into()),
            "manabox" => Ok("manabox".into()),
            "deckstats" => Ok("deckstats".into()),
            other => bail!("bad_query: unknown export format `{other}`; expected auto|macaco|manabox|deckstats"),
        };
    }
    let base = Path::new(file).file_name().and_then(|n| n.to_str()).unwrap_or(file).to_lowercase();
    if base.contains("deckstats") { Ok("deckstats".into()) }
    else if base.contains("manabox") { Ok("manabox".into()) }
    else { Ok("macaco".into()) }
}

fn export_text_value(
    collection: &BTreeMap<String, Vec<Card>>,
    format: &str,
    folder: Option<&str>,
) -> Result<Value> {
    let (text, scope) = if let Some(folder) = folder {
        let cards = collection.get(folder).cloned().unwrap_or_default();
        let text = match format {
            "macaco" => macaco_cards_export(&cards, None),
            "manabox" => manabox_cards_export(&cards),
            "deckstats" => format!("//Main\r\n{}", deckstats_cards_export(&cards)),
            other => bail!("bad_query: unknown export format `{other}`"),
        };
        (text, format!("folder:{folder}"))
    } else {
        let text = match format {
            "macaco" => macaco_export_map(collection),
            "manabox" => manabox_export_map(collection),
            "deckstats" => deckstats_export_map(collection),
            other => bail!("bad_query: unknown export format `{other}`"),
        };
        (text, "collection".to_string())
    };
    Ok(json!({
        "object": "export",
        "format": format,
        "scope": scope,
        "text": text,
        "bytes": text.len(),
        "sha256": sha256_hex(text.as_bytes())
    }))
}

fn export_snapshot_file(conn: &Connection, data_dir: &Path, path: &Path) -> Result<Value> {
    let settings = read_settings(conn)?;
    let doc = load_metadata(conn)?;
    let collection = load_collection_if_available(&settings, &doc)?;
    let snapshot = json!({
        "object": "state_export",
        "schema": "port-p23-macaco.state.v1",
        "attribution": ATTRIBUTION,
        "settings": settings,
        "metadata": {"sets": doc.sets, "printings": doc.total_cards()},
        "collection": collection,
        "imports": imports_value(conn)?
    });
    let text = serde_json::to_string_pretty(&snapshot)?;
    fs::write(path, text.as_bytes()).with_context(|| format!("write {}", path.display()))?;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    Ok(json!({
        "object": "export",
        "file": path.display().to_string(),
        "bytes": text.len(),
        "sha256": sha256_hex(text.as_bytes()),
        "metadata_printings": doc.total_cards(),
        "collection_cards": collection_cards(&collection).len()
    }))
}

// ---------------------------------------------------------------------------
// Views and payloads
// ---------------------------------------------------------------------------

fn collection_payload(folder: &Path, collection: &BTreeMap<String, Vec<Card>>, query: Option<&str>) -> Value {
    let all = collection_cards(collection);
    let mut payload = json!({
        "object": "collection",
        "folder": folder.display().to_string(),
        "collection": collection,
        "total_cards": all.len(),
        "folder_count": collection.len()
    });
    if let Some(q) = query {
        let filter = FilterState::from_text(q);
        let view = filter.view(&all);
        payload["query"] = json!(q);
        payload["filter"] = json!({"text": filter.to_text(), "tags": filter.tags});
        payload["view"] = json!(view);
        payload["view_count"] = json!(view.len());
    }
    payload
}

fn decorate_meta_cards(
    doc: &MetadataDoc,
    collection: &BTreeMap<String, Vec<Card>>,
    settings: &Settings,
    data_dir: &Path,
    cards: Vec<Value>,
) -> Vec<Value> {
    let owned = collection_printings(collection);
    cards.into_iter().map(|mut card| {
        let edition = card["edition"].as_str().unwrap_or("").to_string();
        let number = card["number"].as_str().unwrap_or("").to_string();
        let key = format!("{}.{}", edition.to_lowercase(), number.to_lowercase());
        let match_card = owned.get(&key).cloned();
        let query = Card::default_from(&edition.to_lowercase(), &number.to_lowercase(), &settings.language, ".", false, Path::new(""));
        let full = cached_image_path(data_dir, &query, Some(false));
        let preview = cached_image_path(data_dir, &query, Some(true));
        let image = match_card.as_ref().map(|c| c.fsurl.clone())
            .or_else(|| full.as_ref().map(|p| p.display().to_string()))
            .or_else(|| preview.as_ref().map(|p| p.display().to_string()));
        let prices: Vec<f64> = card["prices"].as_array().map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
        let price = card_price(&prices, false, &settings.currency);
        card["owned"] = json!(match_card.is_some());
        card["image"] = json!(image);
        card["cached"] = json!(full.is_some());
        card["metadata"] = json!({
            "name": card["name"],
            "cmc": card["cmc"],
            "rarity": card["rarity"],
            "color": card["color"],
            "types": card["types"],
            "prices": card["prices"],
            "price": price
        });
        card
    }).collect()
}

fn sets_payload(doc: &MetadataDoc, collection: &BTreeMap<String, Vec<Card>>) -> Value {
    let owned = owned_counts(collection);
    let sets: Vec<Value> = doc.sets_list().into_iter().map(|mut s| {
        let edition_lower = s["edition"].as_str().unwrap_or("").to_lowercase();
        s["owned"] = json!(owned.get(&edition_lower).copied().unwrap_or(0));
        s
    }).collect();
    json!({"object":"sets","total":sets.len(),"sets":sets})
}

fn metadata_card_payload(
    doc: &MetadataDoc,
    settings: &Settings,
    collection: &BTreeMap<String, Vec<Card>>,
    edition: &str,
    number: &str,
) -> Value {
    let mut card = Card::default_from(edition, number, &settings.language, ".", false, Path::new(""));
    let data = doc.query(&mut card, &settings.currency);
    let locale = data.get("locales").and_then(|l| l.get(&card.language)).cloned().unwrap_or_else(|| json!({}));
    let key = format!("{}.{}", edition.to_lowercase(), number.to_lowercase());
    let match_card = collection_printings(collection).get(&key).cloned();
    let variants = variant_list(collection, edition, number);
    let pick = |locale_key: &str, data_key: &str| -> String {
        locale.get(locale_key).and_then(Value::as_str)
            .or_else(|| data.get(data_key).and_then(Value::as_str))
            .unwrap_or("").to_string()
    };
    json!({
        "object": "metadata_card",
        "edition": edition.to_uppercase(),
        "number": number.to_uppercase(),
        "language": card.language,
        "name": pick("name", "name"),
        "type": pick("type", "type"),
        "text": pick("text", "text"),
        "flavor": pick("flavor", "flavor"),
        "rarity": data.get("rarity").and_then(Value::as_str).unwrap_or(""),
        "mana": data.get("mana").and_then(Value::as_str).unwrap_or(""),
        "prices": data.get("prices").cloned().unwrap_or_else(|| json!([])),
        "price": data.get("price").cloned().unwrap_or_else(|| json!(0.0)),
        "owned": match_card.is_some(),
        "image": match_card.map(|c| c.fsurl),
        "variants": variants
    })
}

fn preview_payload(data_dir: &Path, card: &Card, doc: &MetadataDoc, settings: &Settings) -> Result<Value> {
    let mut preview = card.clone();
    let data = doc.query(&mut preview, &settings.currency);
    preview.metadata = data.clone();
    let (full, preview_path) = cache_paths_buf(data_dir, &preview);
    let full_valid = read_valid_jpeg(&full).is_some();
    let preview_valid = read_valid_jpeg(&preview_path).is_some();
    let source = if full_valid {
        full.display().to_string()
    } else if preview_valid {
        preview_path.display().to_string()
    } else {
        "backside".to_string()
    };
    Ok(json!({
        "object": "preview",
        "card": preview,
        "metadata": data,
        "preview": {
            "source": source,
            "cached": full_valid || preview_valid,
            "full_path": full.display().to_string(),
            "preview_path": preview_path.display().to_string(),
            "image_url": scryfall_image_url(&preview, true, false),
            "fallback_url": scryfall_image_url(&preview, true, true),
            "network": "disabled",
            "backside_bytes": BACKSIDE.len()
        }
    }))
}

fn duplicates_value(collection: &BTreeMap<String, Vec<Card>>) -> Value {
    let all = collection_cards(collection);
    let mut by_id: BTreeMap<String, Vec<Card>> = BTreeMap::new();
    for card in &all {
        by_id.entry(card_identifier(card)).or_default().push(card.clone());
    }
    let groups: Vec<Value> = by_id.iter().filter(|(_, v)| v.len() > 1).map(|(id, cards)| {
        json!({
            "identifier": id,
            "count": cards.len(),
            "files": cards.iter().map(|c| c.fsurl.clone()).collect::<Vec<_>>(),
            "folders": cards.iter().map(|c| c.folder.clone()).collect::<Vec<_>>()
        })
    }).collect();
    let mut by_printing: BTreeMap<String, Vec<Card>> = BTreeMap::new();
    for card in &all {
        by_printing.entry(format!("{}.{}", card.edition.to_lowercase(), card.number.to_lowercase()))
            .or_default().push(card.clone());
    }
    let printings: Vec<Value> = by_printing.iter().filter(|(_, v)| v.len() > 1).map(|(id, cards)| {
        json!({
            "printing": id,
            "count": cards.len(),
            "identifiers": cards.iter().map(card_identifier).collect::<Vec<_>>(),
            "files": cards.iter().map(|c| c.fsurl.clone()).collect::<Vec<_>>()
        })
    }).collect();
    json!({
        "object": "duplicates",
        "total_cards": all.len(),
        "duplicate_groups": groups.len(),
        "groups": groups,
        "duplicate_printings": printings.len(),
        "printings": printings
    })
}

fn stats_value(conn: &Connection, data_dir: &Path) -> Result<Value> {
    let doc = load_metadata(conn)?;
    let settings = read_settings(conn)?;
    let imports: i64 = conn.query_row("SELECT COUNT(*) FROM imports", [], |r| r.get(0))?;
    Ok(json!({
        "object": "stats",
        "sets": doc.data.len(),
        "metadata_cards": doc.total_cards(),
        "locales": doc.locales.len(),
        "imports": imports,
        "cache_entries": list_cache_entries(data_dir).len(),
        "collection_folder": settings.path,
        "network": "disabled",
        "metadata_fixture_sha256": sha256_hex(FIXTURE_METADATA.as_bytes())
    }))
}

fn imports_value(conn: &Connection) -> Result<Value> {
    let mut imports = Vec::new();
    let mut stmt = conn.prepare("SELECT id, kind, source, sha256, bytes, summary_json, imported_at FROM imports ORDER BY id")?;
    let rows = stmt.query_map([], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?,
            r.get::<_, i64>(4)?, r.get::<_, String>(5)?, r.get::<_, String>(6)?))
    })?;
    for row in rows {
        let (id, kind, source, sha256, bytes, summary_json, imported_at) = row?;
        imports.push(json!({
            "id": id, "kind": kind, "source": source, "sha256": sha256,
            "bytes": bytes, "summary": serde_json::from_str::<Value>(&summary_json).unwrap_or_else(|_| json!({})),
            "imported_at": imported_at
        }));
    }
    Ok(json!({"object":"imports","total":imports.len(),"imports":imports}))
}

fn read_provenance(data_dir: &Path) -> Vec<Value> {
    let path = data_dir.join("provenance.jsonl");
    let Ok(text) = fs::read_to_string(path) else { return Vec::new(); };
    text.lines().filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str::<Value>(l).ok()).collect()
}

fn provenance_value(conn: &Connection, data_dir: &Path) -> Result<Value> {
    let records = read_provenance(data_dir);
    let metadata_source: Option<(String, String)> = conn.query_row(
        "SELECT source, sha256 FROM metadata_state WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?)),
    ).optional()?;
    let user_imports = records.iter().filter(|r| {
        let src = r.get("source").and_then(Value::as_str).unwrap_or("");
        src != "embedded:fixtures/metadata.json" && src != "fixture:sample-collection"
    }).count();
    Ok(json!({
        "object": "provenance",
        "embedded_fixture": "embedded:fixtures/metadata.json",
        "embedded_fixture_sha256": sha256_hex(FIXTURE_METADATA.as_bytes()),
        "sets_fixture_sha256": sha256_hex(FIXTURE_SETS.as_bytes()),
        "sample_manifest_sha256": sha256_hex(FIXTURE_MANIFEST.as_bytes()),
        "attribution": ATTRIBUTION,
        "notice": NOTICE_TEXT,
        "metadata_source": metadata_source.as_ref().map(|x| x.0.clone()),
        "metadata_sha256": metadata_source.as_ref().map(|x| x.1.clone()),
        "records": records,
        "imports": user_imports
    }))
}

fn materialize_fixture(conn: &Connection, data_dir: &Path, dir: &Path) -> Result<Value> {
    fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    let mut written = Vec::new();
    for (rel, bytes) in SAMPLE_FILES {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() { fs::create_dir_all(parent)?; }
        fs::write(&path, bytes).with_context(|| format!("write {}", path.display()))?;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
        written.push(json!({"path": rel, "bytes": bytes.len(), "sha256": sha256_hex(bytes)}));
    }
    let manifest_sha = sha256_hex(FIXTURE_MANIFEST.as_bytes());
    record_provenance(data_dir, "fixture:sample-collection", &manifest_sha, FIXTURE_MANIFEST.len())?;
    conn.execute(
        "INSERT INTO imports(kind, source, sha256, bytes, summary_json) VALUES ('fixture', 'fixture:sample-collection', ?1, ?2, '{}')",
        params![manifest_sha, FIXTURE_MANIFEST.len() as i64],
    ).ok();
    Ok(json!({
        "object": "fixture_written",
        "dir": dir.display().to_string(),
        "manifest_sha256": manifest_sha,
        "files": written,
        "manifest": serde_json::from_str::<Value>(FIXTURE_MANIFEST).unwrap_or_else(|_| json!({}))
    }))
}

// ---------------------------------------------------------------------------
// HTTP API
// ---------------------------------------------------------------------------

fn api_err(status: StatusCode, code: &str, details: &str) -> ApiError {
    (status, Json(error_json(status.as_u16(), code, details)))
}

fn error_json(status: u16, code: &str, details: &str) -> Value {
    json!({"object": "error", "code": code, "status": status, "details": details})
}

fn json_status(status: StatusCode, value: Value) -> Response {
    (status, Json(value)).into_response()
}

fn api_response(result: ApiResult) -> Response {
    match result {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err((status, Json(value))) => (status, Json(value)).into_response(),
    }
}

fn bytes_response(mime: &str, bytes: Vec<u8>) -> Response {
    let mut response = (StatusCode::OK, bytes).into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(mime).unwrap_or(HeaderValue::from_static("application/octet-stream")),
    );
    response
}

fn ui_response(path: &str) -> Response {
    let normalized = path.trim_start_matches('/');
    let normalized = if normalized.is_empty() { "index.html" } else { normalized };
    if let Some(asset) = CrateAssets::get(normalized) {
        let mime = match normalized.rsplit('.').next().unwrap_or("") {
            "html" => "text/html; charset=utf-8",
            "css" => "text/css; charset=utf-8",
            "js" => "application/javascript; charset=utf-8",
            "json" => "application/json",
            "svg" => "image/svg+xml",
            "jpg" | "jpeg" => "image/jpeg",
            "txt" => "text/plain; charset=utf-8",
            _ => "application/octet-stream",
        };
        return bytes_response(mime, asset.data.to_vec());
    }
    if let Some((mime, bytes)) = port_ui::get(path) {
        return bytes_response(&mime, bytes);
    }
    json_status(StatusCode::NOT_FOUND, error_json(404, "not_found", &format!("no route or asset for /{normalized}")))
}

fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(http_healthz))
        .route("/provenance", get(http_provenance))
        .route("/stats", get(http_stats))
        .route("/api/stats", get(http_stats))
        .route("/api/settings", get(http_get_settings).post(http_set_settings))
        .route("/api/themes", get(http_themes))
        .route("/api/collection/open", post(http_collection_open))
        .route("/api/collection/reload", post(http_collection_reload))
        .route("/api/collection", get(http_collection))
        .route("/api/collection/variants", get(http_variants))
        .route("/api/sets", get(http_sets))
        .route("/api/sets/{edition}/cards", get(http_set_cards))
        .route("/api/sets/{edition}/cards/{number}", get(http_card_details))
        .route("/api/search", get(http_search))
        .route("/api/cards", post(http_add_card))
        .route("/api/cards/move", post(http_move_card))
        .route("/api/cards/delete", post(http_delete_card))
        .route("/api/folders", post(http_mkdir))
        .route("/api/cache", get(http_cache))
        .route("/api/cache/check", post(http_cache_check))
        .route("/api/cache/delete", post(http_cache_delete))
        .route("/api/cache/import", post(http_cache_import))
        .route("/api/image/{edition}/{number}/{language}", get(http_image))
        .route("/api/images/plan", post(http_images_plan))
        .route("/api/import-text", post(http_import_text))
        .route("/api/import-delver", post(http_import_delver))
        .route("/api/import-metadata", post(http_import_metadata))
        .route("/api/export", get(http_export))
        .route("/api/sample-collection", get(http_sample_collection))
        .route("/api/duplicates", get(http_duplicates))
        .route("/api/statistics", get(http_statistics))
        .route("/api/imports", get(http_imports))
        .route("/", get(http_ui))
        .route("/{*path}", any(http_asset))
        .fallback(http_fallback)
        .with_state(state)
}

fn server_collection_context(state: &AppState, require_root: bool) -> std::result::Result<(Settings, MetadataDoc, BTreeMap<String, Vec<Card>>, Option<PathBuf>), ApiError> {
    let settings = {
        let conn = state.db.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        read_settings(&conn).map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?
    };
    let doc = {
        let conn = state.db.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        load_metadata(&conn).map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?
    };
    let current = state.current_folder.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?.clone();
    let root_str = current.or_else(|| if settings.path.is_empty() { None } else { Some(settings.path.clone()) });
    let (collection, root) = match root_str {
        Some(folder) => {
            let root = PathBuf::from(&folder);
            if !root.is_dir() {
                if require_root {
                    return Err(api_err(StatusCode::NOT_FOUND, "not_found", &format!("collection folder not found: {folder}")));
                }
                (BTreeMap::new(), Some(root))
            } else {
                let mut collection = scan_collection(&root).map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
                apply_metadata(&mut collection, &doc, &settings);
                (collection, Some(root))
            }
        }
        None => {
            if require_root {
                return Err(api_err(StatusCode::BAD_REQUEST, "bad_request", "no collection folder selected; POST /api/collection/open first"));
            }
            (BTreeMap::new(), None)
        }
    };
    Ok((settings, doc, collection, root))
}

fn parse_body(body: std::result::Result<Json<Value>, JsonRejection>) -> std::result::Result<Value, ApiError> {
    match body {
        Ok(Json(value)) if value.is_object() => Ok(value),
        Ok(Json(_)) => Err(api_err(StatusCode::BAD_REQUEST, "bad_request", "JSON body must be an object")),
        Err(e) => Err(api_err(StatusCode::BAD_REQUEST, "bad_request", &format!("invalid JSON body: {e}"))),
    }
}

async fn http_healthz(State(state): State<AppState>) -> Json<Value> {
    let conn = state.db.lock().unwrap();
    let count = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0);
    let doc = load_metadata(&conn).ok();
    let settings = read_settings(&conn).ok();
    let folder = state.current_folder.lock().unwrap().clone()
        .or_else(|| settings.as_ref().map(|s| s.path.clone()).filter(|p| !p.is_empty()));
    Json(health_payload(PORT_ID, json!({
        "sets": doc.as_ref().map(|d| d.data.len()).unwrap_or(0),
        "metadata_cards": doc.as_ref().map(|d| d.total_cards()).unwrap_or(0),
        "imports": count("SELECT COUNT(*) FROM imports"),
        "cache_entries": list_cache_entries(&state.data_dir).len(),
        "routes": ROUTE_COUNT,
        "ui_assets": port_ui::asset_count() + CrateAssets::iter().count(),
        "metadata_fixture_sha256": sha256_hex(FIXTURE_METADATA.as_bytes()),
        "network": "disabled",
        "collection_folder": folder
    })))
}

async fn http_provenance(State(state): State<AppState>) -> Response {
    let result = (|| -> Result<Value> {
        let conn = state.db.lock().map_err(|e| anyhow!(e.to_string()))?;
        provenance_value(&conn, &state.data_dir)
    })();
    match result {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => json_status(StatusCode::INTERNAL_SERVER_ERROR, error_json(500, "internal_error", &e.to_string())),
    }
}

async fn http_stats(State(state): State<AppState>) -> Response {
    let result = (|| -> Result<Value> {
        let conn = state.db.lock().map_err(|e| anyhow!(e.to_string()))?;
        stats_value(&conn, &state.data_dir)
    })();
    match result {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => json_status(StatusCode::INTERNAL_SERVER_ERROR, error_json(500, "internal_error", &e.to_string())),
    }
}

async fn http_get_settings(State(state): State<AppState>) -> Response {
    let result = (|| -> Result<Value> {
        let conn = state.db.lock().map_err(|e| anyhow!(e.to_string()))?;
        Ok(settings_value(&read_settings(&conn)?))
    })();
    match result {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => json_status(StatusCode::INTERNAL_SERVER_ERROR, error_json(500, "internal_error", &e.to_string())),
    }
}

async fn http_set_settings(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = parse_body(body)?;
        let conn = state.db.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let (updated, rescan) = update_settings(&conn, &body)
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e.to_string()))?;
        let mut value = settings_value(&updated);
        value["rescan"] = json!(rescan);
        Ok(value)
    })();
    api_response(result)
}

async fn http_themes(State(state): State<AppState>) -> Response {
    let settings = {
        let conn = match state.db.lock() { Ok(c) => c, Err(e) => return json_status(StatusCode::INTERNAL_SERVER_ERROR, error_json(500, "internal_error", &e.to_string())) };
        read_settings(&conn).unwrap_or_default()
    };
    let themes: Vec<Value> = THEME_LIST.iter().map(|name| json!({
        "name": name,
        "label": theme_label(name),
        "scheme": theme_scheme(name),
        "selected": theme_key(&settings.theme) == *name,
        "tokens": {
            "light": theme_tokens(name, "light"),
            "dark": theme_tokens(name, "dark")
        }
    })).collect();
    Json(json!({
        "object": "themes",
        "themes": themes,
        "fallback": "rounded",
        "current": settings.theme,
        "darkMode": settings.dark_mode,
        "resolved": resolve_theme_mode(&settings.theme, &settings.dark_mode, false)
    })).into_response()
}

async fn http_collection_open(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = parse_body(body)?;
        let folder = body.get("folder").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "`folder` is required"))?;
        let root = PathBuf::from(folder);
        if !root.is_dir() {
            return Err(api_err(StatusCode::BAD_REQUEST, "bad_request", &format!("collection folder not found: {folder}")));
        }
        let remember = body.get("remember").and_then(Value::as_bool).unwrap_or(false);
        let (settings, doc) = {
            let conn = state.db.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
            let settings = read_settings(&conn).map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
            let doc = load_metadata(&conn).map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
            if remember {
                let mut updated = settings.clone();
                updated.path = root.display().to_string();
                write_settings(&conn, &updated).map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
            }
            (settings, doc)
        };
        let mut collection = scan_collection(&root).map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e.to_string()))?;
        apply_metadata(&mut collection, &doc, &settings);
        *state.current_folder.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))? = Some(root.display().to_string());
        Ok(collection_payload(&root, &collection, None))
    })();
    api_response(result)
}

async fn http_collection_reload(State(state): State<AppState>) -> Response {
    let result = (|| -> ApiResult {
        let (settings, doc, collection, root) = server_collection_context(&state, true)?;
        let root = root.ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "no collection folder selected"))?;
        let mut collection = collection;
        apply_metadata(&mut collection, &doc, &settings);
        Ok(collection_payload(&root, &collection, None))
    })();
    api_response(result)
}

async fn http_collection(
    State(state): State<AppState>,
    AxQuery(params): AxQuery<HashMap<String, String>>,
) -> Response {
    let result = (|| -> ApiResult {
        let (settings, doc) = {
            let conn = state.db.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
            (read_settings(&conn).map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?,
             load_metadata(&conn).map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?)
        };
        let current = state.current_folder.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?.clone();
        let folder = params.get("folder").cloned().or(current).or_else(|| if settings.path.is_empty() { None } else { Some(settings.path.clone()) });
        let Some(folder) = folder else {
            return Ok(json!({"object":"collection","folder":"","collection":{},"total_cards":0,"folder_count":0}));
        };
        let root = PathBuf::from(&folder);
        if !root.is_dir() {
            return Err(api_err(StatusCode::NOT_FOUND, "not_found", &format!("collection folder not found: {folder}")));
        }
        let mut collection = scan_collection(&root).map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        apply_metadata(&mut collection, &doc, &settings);
        Ok(collection_payload(&root, &collection, params.get("q").map(String::as_str)))
    })();
    api_response(result)
}

async fn http_variants(
    State(state): State<AppState>,
    AxQuery(params): AxQuery<HashMap<String, String>>,
) -> Response {
    let result = (|| -> ApiResult {
        let edition = params.get("edition").cloned().unwrap_or_default();
        let number = params.get("number").cloned().unwrap_or_default();
        if edition.trim().is_empty() || number.trim().is_empty() {
            return Err(api_err(StatusCode::BAD_REQUEST, "bad_request", "`edition` and `number` are required"));
        }
        let (_settings, _doc, collection, _root) = server_collection_context(&state, false)?;
        Ok(json!({"object":"variants","edition":edition,"number":number,"variants":variant_list(&collection, &edition, &number)}))
    })();
    api_response(result)
}

async fn http_sets(State(state): State<AppState>) -> Response {
    let result = (|| -> ApiResult {
        let (_settings, doc, collection, _root) = server_collection_context(&state, false)?;
        Ok(sets_payload(&doc, &collection))
    })();
    api_response(result)
}

async fn http_set_cards(State(state): State<AppState>, AxPath(edition): AxPath<String>) -> Response {
    let result = (|| -> ApiResult {
        let (settings, doc, collection, _root) = server_collection_context(&state, false)?;
        let raw = doc.set_cards(&edition);
        if raw.is_empty() {
            return Err(api_err(StatusCode::NOT_FOUND, "not_found", &format!("set `{edition}` not found")));
        }
        let cards = decorate_meta_cards(&doc, &collection, &settings, &state.data_dir, raw);
        Ok(json!({"object":"set_cards","edition":edition.to_uppercase(),"cards":cards}))
    })();
    api_response(result)
}

async fn http_card_details(
    State(state): State<AppState>,
    AxPath((edition, number)): AxPath<(String, String)>,
) -> Response {
    let result = (|| -> ApiResult {
        let (settings, doc, collection, _root) = server_collection_context(&state, false)?;
        let exists = doc.set_cards(&edition).iter().any(|c| c["number"].as_str().map(|n| n.eq_ignore_ascii_case(&number)).unwrap_or(false));
        if !exists {
            return Err(api_err(StatusCode::NOT_FOUND, "not_found", &format!("card {edition} {number} not found")));
        }
        Ok(metadata_card_payload(&doc, &settings, &collection, &edition, &number))
    })();
    api_response(result)
}

async fn http_search(
    State(state): State<AppState>,
    AxQuery(params): AxQuery<HashMap<String, String>>,
) -> Response {
    let result = (|| -> ApiResult {
        let query = params.get("q").cloned().unwrap_or_default();
        let limit = params.get("limit").and_then(|s| s.parse::<usize>().ok()).unwrap_or(400).min(2000);
        let (settings, doc, collection, _root) = server_collection_context(&state, false)?;
        let cards = decorate_meta_cards(&doc, &collection, &settings, &state.data_dir, doc.search(&query, limit));
        Ok(json!({"object":"search","query":query,"total":cards.len(),"cards":cards}))
    })();
    api_response(result)
}

fn check_str(body: &Value, key: &str) -> std::result::Result<String, ApiError> {
    body.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", &format!("`{key}` is required")))
}

async fn http_add_card(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = parse_body(body)?;
        let edition = check_str(&body, "edition")?;
        let number = check_str(&body, "number")?;
        let language = check_str(&body, "language")?;
        let folder = body.get("folder").and_then(Value::as_str).unwrap_or(".").to_string();
        let foil = body.get("foil").and_then(Value::as_bool).unwrap_or(false);
        let explicit = if let Some(s) = body.get("image_base64").and_then(Value::as_str) {
            let bytes = b64_decode(s).map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &format!("invalid image_base64: {e}")))?;
            if !is_jpeg(&bytes) {
                return Err(api_err(StatusCode::BAD_REQUEST, "bad_query", "image payload is not a JPEG (ff d8 ff header required)"));
            }
            Some(bytes)
        } else { None };
        let current_fsurl = body.get("fsurl").and_then(Value::as_str).map(str::trim)
            .filter(|s| !s.is_empty()).map(str::to_string);
        let (settings, doc, _collection, root) = {
            let (settings, doc, collection, root) = server_collection_context(&state, true)?;
            (settings, doc, collection, root.ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "no collection folder selected"))?)
        };
        let card = if let Some(old_fsurl) = current_fsurl {
            if explicit.is_some() {
                return Err(api_err(StatusCode::BAD_REQUEST, "bad_query", "image_base64 cannot be combined with fsurl update"));
            }
            update_card_file(&state.data_dir, &root, Path::new(&old_fsurl), &edition, &number, &language, foil, &folder, &doc, &settings)
                .map_err(|e| {
                    let msg = e.to_string();
                    if msg.contains("not_found") {
                        api_err(StatusCode::NOT_FOUND, "not_found", &msg)
                    } else if msg.contains("bad_query") || msg.contains("bad_request") {
                        api_err(StatusCode::BAD_REQUEST, "bad_query", &msg)
                    } else {
                        api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &msg)
                    }
                })?
        } else {
            let mut card = Card::default_from(&edition, &number, &language, &folder, foil, &root);
            write_card_file(&state.data_dir, &root, &mut card, &doc, &settings, false, false, explicit.as_deref(), None)
                .map_err(|e| {
                    let msg = e.to_string();
                    if msg.contains("bad_query") || msg.contains("bad_request") {
                        api_err(StatusCode::BAD_REQUEST, "bad_query", &msg)
                    } else {
                        api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &msg)
                    }
                })?;
            card
        };
        let preview = preview_payload(&state.data_dir, &card, &doc, &settings)
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        Ok(json!({"object":"card","card":card,"preview":preview}))
    })();
    api_response(result)
}

async fn http_move_card(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = parse_body(body)?;
        let fsurl = check_str(&body, "fsurl")?;
        let folder = check_str(&body, "folder")?;
        let (settings, doc, _collection, root) = server_collection_context(&state, true)?;
        let root = root.ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "no collection folder selected"))?;
        let card = move_card_file(&state.data_dir, &root, Path::new(&fsurl), &folder, &doc, &settings)
            .map_err(|e| {
                let msg = e.to_string();
                if msg.contains("not_found") {
                    api_err(StatusCode::NOT_FOUND, "not_found", &msg)
                } else {
                    api_err(StatusCode::BAD_REQUEST, "bad_query", &msg)
                }
            })?;
        Ok(json!({"object":"move","card":card}))
    })();
    api_response(result)
}

async fn http_delete_card(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = parse_body(body)?;
        let fsurl = check_str(&body, "fsurl")?;
        let deleted = delete_card_file(Path::new(&fsurl)).map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        Ok(json!({"object":"delete","fsurl":fsurl,"deleted":deleted}))
    })();
    api_response(result)
}

async fn http_mkdir(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = parse_body(body)?;
        let folder = check_str(&body, "folder")?;
        validate_folder(&folder).map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e.to_string()))?;
        let (_settings, _doc, _collection, root) = server_collection_context(&state, true)?;
        let root = root.ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "no collection folder selected"))?;
        let path = root.join(&folder);
        fs::create_dir_all(&path).map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        Ok(json!({"object":"folder","root":root.display().to_string(),"folder":folder,"created":true,"path":path.display().to_string()}))
    })();
    api_response(result)
}

async fn http_cache(State(state): State<AppState>) -> Response {
    let result = (|| -> ApiResult {
        let (_settings, _doc, collection, _root) = server_collection_context(&state, false)?;
        Ok(cache_entries_payload(&state.data_dir, &collection))
    })();
    api_response(result)
}

async fn http_cache_check(State(state): State<AppState>) -> Response {
    let result = (|| -> ApiResult {
        let (_settings, _doc, collection, _root) = server_collection_context(&state, false)?;
        Ok(cache_check_value(&state.data_dir, &collection))
    })();
    api_response(result)
}

async fn http_cache_delete(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = parse_body(body)?;
        let names = body.get("names").and_then(Value::as_array)
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "`names` array is required"))?;
        let names: Vec<String> = names.iter().filter_map(Value::as_str).map(|s| s.to_string()).collect();
        if names.is_empty() {
            return Err(api_err(StatusCode::BAD_REQUEST, "bad_request", "`names` must not be empty"));
        }
        let (_settings, _doc, collection, _root) = server_collection_context(&state, false)?;
        cache_delete_value(&state.data_dir, &collection, &names)
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))
    })();
    api_response(result)
}

async fn http_cache_import(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = parse_body(body)?;
        let edition = check_str(&body, "edition")?;
        let number = check_str(&body, "number")?;
        let language = check_str(&body, "language")?;
        let foil = body.get("foil").and_then(Value::as_bool).unwrap_or(false);
        let variant = body.get("variant").and_then(Value::as_str).unwrap_or("full");
        let payload = check_str(&body, "image_base64")?;
        let bytes = b64_decode(&payload).map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &format!("invalid image_base64: {e}")))?;
        let conn = state.db.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        import_image_bytes(&conn, &state.data_dir, &edition, &number, &language, foil, variant, &bytes)
            .map_err(|e| {
                let msg = e.to_string();
                if msg.contains("bad_query") || msg.contains("bad_request") {
                    api_err(StatusCode::BAD_REQUEST, "bad_query", &msg)
                } else {
                    api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &msg)
                }
            })
    })();
    api_response(result)
}

async fn http_image(
    State(state): State<AppState>,
    AxPath((edition, number, language)): AxPath<(String, String, String)>,
    AxQuery(params): AxQuery<HashMap<String, String>>,
) -> Response {
    let preview = params.get("preview").map(|v| v == "1" || v == "true").unwrap_or(false);
    let foil = params.get("foil").map(|v| v == "1" || v == "true").unwrap_or(false);
    let mut card = Card::default_from(&edition, &number, &language, ".", foil, Path::new(""));
    card.edition = card.edition.to_lowercase();
    card.number = card.number.to_lowercase();
    card.language = core::language_code(&card.language);
    let (full, preview_path) = cache_paths_buf(&state.data_dir, &card);
    let candidate = if preview { if preview_path.exists() { &preview_path } else { &full } } else { &full };
    if let Some(bytes) = read_valid_jpeg(candidate) {
        return bytes_response("image/jpeg", bytes);
    }
    json_status(
        StatusCode::NOT_FOUND,
        error_json(404, "not_found", &format!(
            "image not cached for [{}]; live Scryfall download is disabled (network_disabled), import a user/fixture JPEG via /api/cache/import",
            card_identifier(&card)
        )),
    )
}

async fn http_images_plan(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = parse_body(body)?;
        let edition = check_str(&body, "edition")?;
        let (settings, doc, collection, _root) = server_collection_context(&state, false)?;
        Ok(images_plan_value(&doc, &settings, &collection, &state.data_dir, &edition))
    })();
    api_response(result)
}

async fn http_import_text(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = parse_body(body)?;
        let text = body.get("text").or_else(|| body.get("contents")).and_then(Value::as_str)
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "`text` is required"))?;
        let folder = body.get("folder").and_then(Value::as_str).unwrap_or(".").to_string();
        validate_folder(&folder).map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e.to_string()))?;
        if let Some(fmt) = body.get("format").and_then(Value::as_str) {
            let f = fmt.trim().to_ascii_lowercase();
            if !["auto", "macaco", "text", "manabox", "deckstats"].contains(&f.as_str()) {
                return Err(api_err(StatusCode::BAD_REQUEST, "bad_query", &format!("unknown import format `{fmt}`")));
            }
        }
        let source = body.get("source").and_then(Value::as_str).unwrap_or("api:import-text");
        let (settings, doc, _collection, root) = server_collection_context(&state, true)?;
        let root = root.ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "no collection folder selected"))?;
        let conn = state.db.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        import_text_flow(&conn, &state.data_dir, &doc, &settings, &root, text, &folder, source)
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e.to_string()))
    })();
    api_response(result)
}

async fn http_import_delver(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = parse_body(body)?;
        let file = check_str(&body, "file")?;
        let folder = body.get("folder").and_then(Value::as_str).unwrap_or(".").to_string();
        validate_folder(&folder).map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e.to_string()))?;
        let mapping = body.get("mapping").and_then(Value::as_str).map(PathBuf::from)
            .unwrap_or_else(|| state.data_dir.join("db").join("delverlens.sqlite"));
        let source = body.get("source").and_then(Value::as_str).unwrap_or("api:import-delver");
        let (settings, doc, _collection, root) = server_collection_context(&state, true)?;
        let root = root.ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "no collection folder selected"))?;
        let conn = state.db.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        import_delver_flow(&conn, &state.data_dir, &doc, &settings, &root, Path::new(&file), &mapping, &folder, source)
            .map_err(|e| {
                let msg = e.to_string();
                if msg.contains("delver_mapping_missing") { api_err(StatusCode::BAD_REQUEST, "bad_query", &msg) }
                else { api_err(StatusCode::BAD_REQUEST, "bad_query", &msg) }
            })
    })();
    api_response(result)
}

async fn http_import_metadata(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = parse_body(body)?;
        let doc_value = body.get("metadata").cloned().unwrap_or(body);
        let raw = serde_json::to_string(&doc_value).map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &format!("serialize metadata: {e}")))?;
        // validate before touching the existing metadata state
        parse_metadata_value(&doc_value).map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e.to_string()))?;
        let conn = state.db.lock().map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        import_metadata_text(&conn, &state.data_dir, &raw, "api:import-metadata")
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e.to_string()))
    })();
    api_response(result)
}

async fn http_export(
    State(state): State<AppState>,
    AxQuery(params): AxQuery<HashMap<String, String>>,
) -> Response {
    let result = (|| -> ApiResult {
        let format = params.get("format").map(String::as_str).unwrap_or("auto");
        let file_hint = params.get("file").map(String::as_str).unwrap_or("collection.txt");
        let fmt = resolve_export_format(format, file_hint)
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e.to_string()))?;
        let (_settings, _doc, collection, _root) = server_collection_context(&state, false)?;
        export_text_value(&collection, &fmt, params.get("folder").map(String::as_str))
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e.to_string()))
    })();
    api_response(result)
}

async fn http_sample_collection() -> Response {
    let mut response = (StatusCode::OK, FIXTURE_MANIFEST.to_string()).into_response();
    response.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json; charset=utf-8"));
    response
}

async fn http_duplicates(State(state): State<AppState>) -> Response {
    let result = (|| -> ApiResult {
        let (_settings, _doc, collection, _root) = server_collection_context(&state, false)?;
        Ok(duplicates_value(&collection))
    })();
    api_response(result)
}

async fn http_statistics(
    State(state): State<AppState>,
    AxQuery(params): AxQuery<HashMap<String, String>>,
) -> Response {
    let result = (|| -> ApiResult {
        let (_settings, _doc, collection, _root) = server_collection_context(&state, false)?;
        let folder = params.get("folder").map(String::as_str);
        let (cards, title) = match folder {
            Some(f) => (collection.get(f).cloned().unwrap_or_default(), f.to_string()),
            None => (collection_cards(&collection), ".".to_string()),
        };
        let mut stats = stats_read(&cards, &title);
        stats["object"] = json!("statistics");
        Ok(stats)
    })();
    api_response(result)
}

async fn http_imports(State(state): State<AppState>) -> Response {
    let result = (|| -> Result<Value> {
        let conn = state.db.lock().map_err(|e| anyhow!(e.to_string()))?;
        imports_value(&conn)
    })();
    match result {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => json_status(StatusCode::INTERNAL_SERVER_ERROR, error_json(500, "internal_error", &e.to_string())),
    }
}

async fn http_ui() -> Response {
    ui_response("/")
}

async fn http_asset(AxPath(path): AxPath<String>) -> Response {
    ui_response(&path)
}

async fn http_fallback() -> Response {
    json_status(StatusCode::NOT_FOUND, error_json(404, "not_found", "no such route"))
}

#[cfg(test)]
mod tests;
