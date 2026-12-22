//! P21 — clean-room mtgtools parity port.
//!
//! Single-binary local port of the user-visible mtgtools behavior: card/set
//! snapshot update, where/where_exactly/sort/group helpers, saved lists/decks,
//! deck file parse/render, deterministic random sample/card/pack, local image
//! materialization, PNG A4 proxy sheets, SQLite WAL storage, embedded UI,
//! CLI and HTTP. Offline by design: no scraping, no network calls.

mod core;

use anyhow::{anyhow, bail, Context, Result};
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path as AxPath, Query as AxQuery, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use clap::{Args as ClapArgs, Parser as ClapParser, Subcommand};
use core::{
    create_proxy_sheets, deck_str, filter_cards, group_cards, groups_to_json,
    materialize_images,
    parse_deck, parse_query_arg, parse_snapshot, query_arg_from_value, random_card, random_pack,
    random_sample, sort_cards, validate_deck_group, validate_group, validate_image_type,
    validate_sort, Card, CardSet, DeckParseOptions, PackResult, ParsedDeck, ProxyOptions, QueryArg,
    Rng, Snapshot, ATTRIBUTION, IMAGE_TYPES, SNAPSHOT_SCHEMA,
};
use port_core::{health_payload, open_db, record_provenance, resolve_data_dir, sha256_hex};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const PORT_ID: &str = "p21-mtgtools";
const MIGRATION: (&str, &str) = (
    "0001_init",
    include_str!("../migrations/0001_init.sql"),
);
const FIXTURE_SNAPSHOT: &str = include_str!("../fixtures/scryfall-snapshot.json");
const FIXTURE_DECK: &str = include_str!("../fixtures/deck-sample.txt");
const NOTICE_TEXT: &str = include_str!("../NOTICE.md");
const DEFAULT_ADDR: &str = "127.0.0.1:18121";
const ROUTE_COUNT: usize = 28;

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
}

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

#[derive(ClapParser)]
#[command(
    name = "port-p21-mtgtools",
    version,
    about = "Local clean-room mtgtools card/set/list/deck/random/image/proxy port (offline)"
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

#[derive(ClapArgs, Clone, Debug, Default)]
struct FilterArgs {
    #[arg(long = "where")]
    where_args: Vec<String>,
    #[arg(long = "exactly")]
    exactly_args: Vec<String>,
    #[arg(long)]
    invert: bool,
    #[arg(long)]
    all_faces: bool,
    #[arg(long)]
    sort: Option<String>,
    #[arg(long)]
    group: Option<String>,
    #[arg(long)]
    limit: Option<usize>,
    #[arg(long, default_value = "json")]
    format: String,
}

#[derive(Subcommand)]
enum Command {
    Serve {
        #[arg(long, default_value = DEFAULT_ADDR)]
        addr: String,
    },
    Update {
        input: PathBuf,
        #[arg(long)]
        source: Option<String>,
    },
    Cards(FilterArgs),
    Sets {
        #[arg(long = "where")]
        where_args: Vec<String>,
        #[arg(long = "exactly")]
        exactly_args: Vec<String>,
        #[arg(long)]
        invert: bool,
        #[arg(long)]
        sort: Option<String>,
        #[arg(long, default_value = "none")]
        group: String,
        #[arg(long, default_value = "json")]
        format: String,
    },
    Card {
        id: String,
    },
    DeckParse {
        file: Option<PathBuf>,
        #[arg(long)]
        text: Option<String>,
        #[arg(long)]
        save: bool,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        include_unplayable: bool,
        #[arg(long)]
        seed: Option<u64>,
    },
    DeckExport {
        file: Option<PathBuf>,
        #[arg(long)]
        text: Option<String>,
        #[arg(long)]
        id: Option<String>,
        #[arg(long, default_value = "type")]
        group_by: String,
        #[arg(long)]
        no_set_codes: bool,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    Lists {
        #[command(subcommand)]
        cmd: ListCmd,
    },
    Decks {
        #[command(subcommand)]
        cmd: ListCmd,
    },
    Random {
        #[command(subcommand)]
        cmd: RandomCmd,
    },
    Images {
        #[command(subcommand)]
        cmd: ImagesCmd,
    },
    Proxies {
        #[command(subcommand)]
        cmd: ProxyCmd,
    },
    Stats,
    Provenance,
    Export {
        file: PathBuf,
    },
}

#[derive(Subcommand)]
enum ListCmd {
    Save {
        name: String,
        file: Option<PathBuf>,
        #[arg(long)]
        text: Option<String>,
        #[arg(long)]
        include_unplayable: bool,
        #[arg(long)]
        seed: Option<u64>,
    },
    List,
    Show {
        target: String,
    },
    Delete {
        target: String,
    },
}

#[derive(Subcommand)]
enum RandomCmd {
    Sample {
        #[arg(long, default_value_t = 1)]
        num: usize,
        #[arg(long)]
        duplicates: bool,
        #[arg(long)]
        seed: Option<u64>,
    },
    Card {
        #[arg(long)]
        seed: Option<u64>,
    },
    Pack {
        #[arg(long = "commons", default_value_t = 11)]
        num_commons: usize,
        #[arg(long = "uncommons", default_value_t = 3)]
        num_uncommons: usize,
        #[arg(long = "rares", default_value_t = 1)]
        num_rares: usize,
        #[arg(long)]
        seed: Option<u64>,
    },
}

#[derive(Subcommand)]
enum ImagesCmd {
    Download {
        #[arg(long = "type", default_value = "normal")]
        image_type: String,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        no_overwrite: bool,
        #[arg(long)]
        source_dir: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum ProxyCmd {
    Create {
        #[arg(long)]
        deck_file: Option<PathBuf>,
        #[arg(long)]
        text: Option<String>,
        #[arg(long)]
        list_id: Option<String>,
        #[arg(long)]
        include_unplayable: bool,
        #[arg(long)]
        seed: Option<u64>,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value_t = 1.0)]
        scaling_factor: f64,
        #[arg(long, default_value = "130,130")]
        margins: String,
        #[arg(long)]
        no_cut_space: bool,
        #[arg(long, default_value_t = 75)]
        quality: u8,
        #[arg(long, default_value = "png")]
        image_format: String,
        #[arg(long, default_value = "proxies")]
        file_names: String,
        #[arg(long)]
        source_dir: Option<PathBuf>,
    },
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

fn parse_filter_args(args: &FilterArgs) -> Result<(Vec<QueryArg>, Vec<QueryArg>)> {
    let where_args = args
        .where_args
        .iter()
        .map(|raw| parse_query_arg(raw))
        .collect::<Result<Vec<_>>>()?;
    let exactly_args = args
        .exactly_args
        .iter()
        .map(|raw| parse_query_arg(raw))
        .collect::<Result<Vec<_>>>()?;
    Ok((where_args, exactly_args))
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    let data_dir = resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let conn = open_db(&data_dir, &[MIGRATION])?;
    seed_if_empty(&conn, &data_dir)?;

    let mut import_summary: Option<Value> = None;
    if let Some(path) = &cli.import {
        let raw = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
        let label = format!("file:{}", path.display());
        let is_snapshot = raw.trim_start().starts_with('{')
            && serde_json::from_str::<Value>(&raw)
                .ok()
                .and_then(|v| {
                    Some(
                        v.get("cards").and_then(|c| c.as_array()).is_some()
                            && v.get("sets").and_then(|s| s.as_array()).is_some(),
                    )
                })
                .unwrap_or(false);
        if is_snapshot {
            import_summary = Some(import_backup_text(&conn, &data_dir, &raw, &label)?);
        } else {
            let parsed = parse_deck(
                &raw,
                &load_cards(&conn)?,
                &DeckParseOptions {
                    only_playable: true,
                    seed: None,
                },
            );
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("imported-deck")
                .to_string();
            let saved = save_saved(
                &conn,
                &data_dir,
                "deck",
                &name,
                &parsed.cards,
                &parsed.sideboard,
                "global-import",
            )?;
            import_summary = Some(json!({
                "object": "deck_import",
                "name": name,
                "lines_parsed": parsed.lines_parsed,
                "lines_skipped": parsed.lines_skipped,
                "warnings": parsed.warnings,
                "saved": saved
            }));
        }
        eprintln!("imported {}", path.display());
    }
    let mut export_summary: Option<Value> = None;
    if let Some(path) = &cli.export {
        let summary = export_file(&conn, path)?;
        eprintln!("exported snapshot to {}", path.display());
        export_summary = Some(summary);
    }

    let command = match cli.command {
        Some(command) => command,
        None => {
            if let Some(summary) = import_summary {
                print_json(&summary);
                return Ok(());
            }
            if let Some(summary) = export_summary {
                print_json(&summary);
                return Ok(());
            }
            Command::Serve {
                addr: DEFAULT_ADDR.into(),
            }
        }
    };

    match command {
        Command::Serve { addr } => {
            let state = AppState {
                db: Arc::new(Mutex::new(conn)),
                data_dir: Arc::new(data_dir),
            };
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(async move {
                let app = router(state);
                let listener = tokio::net::TcpListener::bind(&addr).await?;
                eprintln!("port-p21-mtgtools listening on http://{addr}");
                axum::serve(listener, app).await?;
                Ok::<(), anyhow::Error>(())
            })?;
        }
        Command::Update { input, source } => {
            let raw =
                fs::read_to_string(&input).with_context(|| format!("read {}", input.display()))?;
            let label = format!("file:{}", input.display());
            let summary = import_snapshot_text(&conn, &data_dir, &raw, &label, source.as_deref())?;
            print_json(&summary);
        }
        Command::Cards(args) => {
            let (where_args, exactly_args) = parse_filter_args(&args)?;
            let all = load_cards(&conn)?;
            let result = query_cards(
                &all,
                &where_args,
                &exactly_args,
                args.invert,
                args.all_faces,
                args.sort.as_deref(),
                args.group.as_deref(),
                args.limit,
            )?;
            if args.format == "text" {
                print_cards_text(&result, args.group.as_deref());
            } else if args.format == "json" {
                print_json(&result);
            } else {
                bail!("unknown format `{}`; expected json|text", args.format);
            }
        }
        Command::Sets {
            where_args,
            exactly_args,
            invert,
            sort,
            group,
            format,
        } => {
            let args = parse_sets_args(&where_args)?;
            let exact_args = parse_sets_args(&exactly_args)?;
            let sets = load_sets(&conn)?;
            let filtered = filter_sets(&sets, &args, &exact_args, invert, sort.as_deref())?;
            let value = sets_value(&filtered, &group)?;
            if format == "text" {
                for set in &filtered {
                    println!("{}  {}  {}  {}", set.code, set.name, set.set_type, set.card_count);
                }
            } else if format == "json" {
                print_json(&value);
            } else {
                bail!("unknown format `{format}`; expected json|text");
            }
        }
        Command::Card { id } => {
            let cards = load_cards(&conn)?;
            let card = cards
                .into_iter()
                .find(|c| c.id == id)
                .ok_or_else(|| anyhow!("not_found: card `{id}` not found"))?;
            print_json(&json!({"object": "card", "card": card}));
        }
        Command::DeckParse {
            file,
            text,
            save,
            name,
            include_unplayable,
            seed,
        } => {
            let raw = read_text_source(file.as_deref(), text.as_deref())?;
            let cards = load_cards(&conn)?;
            let parsed = parse_deck(
                &raw,
                &cards,
                &DeckParseOptions {
                    only_playable: !include_unplayable,
                    seed,
                },
            );
            let mut value = parsed_deck_value(&parsed, seed);
            if save {
                let name = name
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| anyhow!("--save requires --name"))?;
                let saved = save_saved(
                    &conn,
                    &data_dir,
                    "deck",
                    name,
                    &parsed.cards,
                    &parsed.sideboard,
                    "cli:deck-parse",
                )?;
                value["saved"] = saved;
            }
            print_json(&value);
        }
        Command::DeckExport {
            file,
            text,
            id,
            group_by,
            no_set_codes,
            out,
        } => {
            validate_deck_group(&group_by)?;
            let (cards, sideboard) = if let Some(target) = &id {
                let (_, cards, sideboard) = load_saved_cards(&conn, target)?;
                (cards, sideboard)
            } else {
                let raw = read_text_source(file.as_deref(), text.as_deref())?;
                let all = load_cards(&conn)?;
                let parsed = parse_deck(
                    &raw,
                    &all,
                    &DeckParseOptions {
                        only_playable: true,
                        seed: None,
                    },
                );
                (parsed.cards, parsed.sideboard)
            };
            let rendered = deck_str(&cards, &sideboard, &group_by, !no_set_codes)?;
            let mut value = json!({
                "object": "deck_export",
                "group_by": group_by,
                "add_set_codes": !no_set_codes,
                "card_count": cards.len(),
                "sideboard_count": sideboard.len(),
                "deck_str": rendered
            });
            if let Some(path) = &out {
                fs::write(path, rendered.as_bytes())
                    .with_context(|| format!("write {}", path.display()))?;
                value["out"] = json!(path.display().to_string());
                value["bytes"] = json!(rendered.len());
            }
            print_json(&value);
        }
        Command::Lists { cmd } => run_saved_cmd(&conn, &data_dir, "list", cmd)?,
        Command::Decks { cmd } => run_saved_cmd(&conn, &data_dir, "deck", cmd)?,
        Command::Random { cmd } => {
            let cards = load_cards(&conn)?;
            let value = match cmd {
                RandomCmd::Sample {
                    num,
                    duplicates,
                    seed,
                } => {
                    let seed = seed.unwrap_or_else(Rng::seed_from_time);
                    let mut rng = Rng::new(seed);
                    let picked = random_sample(&cards, num, duplicates, &mut rng)?;
                    json!({
                        "object": "random_sample",
                        "num": num,
                        "duplicates": duplicates,
                        "seed": seed,
                        "count": picked.len(),
                        "cards": picked
                    })
                }
                RandomCmd::Card { seed } => {
                    let seed = seed.unwrap_or_else(Rng::seed_from_time);
                    let mut rng = Rng::new(seed);
                    let card = random_card(&cards, &mut rng)?;
                    json!({"object": "random_card", "seed": seed, "card": card})
                }
                RandomCmd::Pack {
                    num_commons,
                    num_uncommons,
                    num_rares,
                    seed,
                } => {
                    let seed = seed.unwrap_or_else(Rng::seed_from_time);
                    let mut rng = Rng::new(seed);
                    let pack = random_pack(&cards, num_commons, num_uncommons, num_rares, &mut rng)?;
                    pack_value(&pack, seed, num_commons, num_uncommons, num_rares)
                }
            };
            print_json(&value);
        }
        Command::Images { cmd } => match cmd {
            ImagesCmd::Download {
                image_type,
                out,
                no_overwrite,
                source_dir,
            } => {
                let cards = load_cards(&conn)?;
                let value = materialize_images(
                    &cards,
                    &image_type,
                    &out,
                    !no_overwrite,
                    source_dir.as_deref(),
                )?;
                print_json(&value);
            }
        },
        Command::Proxies { cmd } => match cmd {
            ProxyCmd::Create {
                deck_file,
                text,
                list_id,
                include_unplayable,
                seed,
                out,
                scaling_factor,
                margins,
                no_cut_space,
                quality,
                image_format,
                file_names,
                source_dir,
            } => {
                let (cards, sideboard) = if let Some(target) = &list_id {
                    let (_, cards, sideboard) = load_saved_cards(&conn, target)?;
                    (cards, sideboard)
                } else {
                    let raw = read_text_source(deck_file.as_deref(), text.as_deref())?;
                    let all = load_cards(&conn)?;
                    let parsed = parse_deck(
                        &raw,
                        &all,
                        &DeckParseOptions {
                            only_playable: !include_unplayable,
                            seed,
                        },
                    );
                    (parsed.cards, parsed.sideboard)
                };
                let opts = ProxyOptions {
                    scaling_factor,
                    margins: parse_margins(&margins)?,
                    cut_space: !no_cut_space,
                    quality,
                    image_format,
                    file_names,
                    source_dir,
                };
                let value = run_proxies(&cards, &sideboard, &opts, &out)?;
                print_json(&value);
            }
        },
        Command::Stats => print_json(&stats_value(&conn)?),
        Command::Provenance => print_json(&provenance_value(&data_dir)?),
        Command::Export { file } => {
            let summary = export_file(&conn, &file)?;
            print_json(&summary);
        }
    }
    Ok(())
}

fn read_text_source(file: Option<&Path>, text: Option<&str>) -> Result<String> {
    match (file, text) {
        (Some(path), _) => fs::read_to_string(path).with_context(|| format!("read {}", path.display())),
        (None, Some(text)) => Ok(text.to_string()),
        (None, None) => bail!("provide a deck file, --text, or --list-id"),
    }
}

fn parse_margins(raw: &str) -> Result<(i64, i64)> {
    let parts: Vec<&str> = raw.split(',').collect();
    if parts.len() != 2 {
        bail!("margins must be `X,Y` (two integers)");
    }
    let x = parts[0]
        .trim()
        .parse::<i64>()
        .map_err(|_| anyhow!("margins X must be an integer"))?;
    let y = parts[1]
        .trim()
        .parse::<i64>()
        .map_err(|_| anyhow!("margins Y must be an integer"))?;
    Ok((x, y))
}

fn parsed_deck_value(parsed: &ParsedDeck, seed: Option<u64>) -> Value {
    let unique: BTreeSet<&str> = parsed.cards.iter().map(|c| c.id.as_str()).collect();
    json!({
        "object": "deck_parse",
        "seed": seed,
        "card_count": parsed.cards.len(),
        "unique_cards": unique.len(),
        "sideboard_count": parsed.sideboard.len(),
        "lines_parsed": parsed.lines_parsed,
        "lines_skipped": parsed.lines_skipped,
        "warnings": parsed.warnings,
        "cards": parsed.cards,
        "sideboard": parsed.sideboard
    })
}

fn pack_value(
    pack: &PackResult,
    seed: u64,
    num_commons: usize,
    num_uncommons: usize,
    num_rares: usize,
) -> Value {
    json!({
        "object": "random_pack",
        "seed": seed,
        "counts": {
            "commons": num_commons,
            "uncommons": num_uncommons,
            "rares": num_rares,
            "total": pack.cards.len()
        },
        "cards": pack.cards,
        "commons": pack.commons,
        "uncommons": pack.uncommons,
        "rares": pack.rares
    })
}

fn run_saved_cmd(conn: &Connection, data_dir: &Path, kind: &str, cmd: ListCmd) -> Result<()> {
    match cmd {
        ListCmd::Save {
            name,
            file,
            text,
            include_unplayable,
            seed,
        } => {
            let raw = read_text_source(file.as_deref(), text.as_deref())?;
            let cards = load_cards(conn)?;
            let parsed = parse_deck(
                &raw,
                &cards,
                &DeckParseOptions {
                    only_playable: !include_unplayable,
                    seed,
                },
            );
            let saved = save_saved(
                conn,
                data_dir,
                kind,
                name.trim(),
                &parsed.cards,
                &parsed.sideboard,
                "cli:save",
            )?;
            print_json(&json!({
                "object": "saved",
                "saved": saved,
                "lines_parsed": parsed.lines_parsed,
                "lines_skipped": parsed.lines_skipped,
                "warnings": parsed.warnings
            }));
        }
        ListCmd::List => print_json(&list_saved(conn, kind)?),
        ListCmd::Show { target } => print_json(&load_saved_full(conn, kind, &target)?),
        ListCmd::Delete { target } => print_json(&delete_saved(conn, kind, &target)?),
    }
    Ok(())
}

fn query_cards(
    all: &[Card],
    where_args: &[QueryArg],
    exactly_args: &[QueryArg],
    invert: bool,
    all_faces: bool,
    sort: Option<&str>,
    group: Option<&str>,
    limit: Option<usize>,
) -> Result<Value> {
    let mut cards = all.to_vec();
    if !where_args.is_empty() {
        cards = filter_cards(&cards, where_args, false, invert, all_faces, None);
    }
    if !exactly_args.is_empty() {
        cards = filter_cards(&cards, exactly_args, true, invert, all_faces, None);
    }
    if let Some(sort_key) = sort {
        cards = sort_cards(&cards, sort_key)?;
    }
    if let Some(limit) = limit {
        cards.truncate(limit);
    }
    if let Some(group_by) = group {
        validate_group(group_by)?;
        let groups = group_cards(&cards, group_by)?;
        return Ok(json!({
            "object": "cards",
            "group_by": group_by,
            "total": cards.len(),
            "groups": groups_to_json(&groups)
        }));
    }
    Ok(json!({
        "object": "cards",
        "total": cards.len(),
        "cards": cards
    }))
}

fn print_cards_text(value: &Value, group: Option<&str>) {
    if let Some(group_by) = group {
        if let Some(groups) = value.get("groups").and_then(|g| g.as_object()) {
            for (key, cards) in groups {
                println!("// {} ({})", key, cards.as_array().map(|a| a.len()).unwrap_or(0));
                for card in cards.as_array().into_iter().flatten() {
                    println!(
                        "{} {} [{}]",
                        card.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                        card.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                        card.get("set").and_then(|v| v.as_str()).unwrap_or("")
                    );
                }
                println!();
            }
        }
        let _ = group_by;
    } else if let Some(cards) = value.get("cards").and_then(|c| c.as_array()) {
        for card in cards {
            println!(
                "{} ({}) {}",
                card.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                card.get("set").and_then(|v| v.as_str()).unwrap_or(""),
                card.get("rarity").and_then(|v| v.as_str()).unwrap_or("")
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Database storage
// ---------------------------------------------------------------------------

fn parse_json_opt<T: serde::de::DeserializeOwned>(raw: Option<String>) -> rusqlite::Result<Option<T>> {
    match raw {
        None => Ok(None),
        Some(text) if text.trim() == "null" => Ok(None),
        Some(text) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))),
    }
}

fn load_cards(conn: &Connection) -> Result<Vec<Card>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, set_code, set_name, collector_number, rarity, mana_cost, cmc,
                type_line, oracle_text, colors_json, color_identity_json, power, toughness,
                loyalty, power_num, toughness_num, loyalty_num, layout, card_faces_json,
                image_uris_json
         FROM cards ORDER BY id",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(Card {
            id: row.get(0)?,
            name: row.get(1)?,
            set: row.get(2)?,
            set_name: row.get(3)?,
            collector_number: row.get(4)?,
            rarity: row.get(5)?,
            mana_cost: row.get(6)?,
            cmc: row.get(7)?,
            type_line: row.get(8)?,
            oracle_text: row.get(9)?,
            colors: parse_json_opt(row.get(10)?)?,
            color_identity: parse_json_opt(row.get(11)?)?,
            power: row.get(12)?,
            toughness: row.get(13)?,
            loyalty: row.get(14)?,
            power_num: row.get(15)?,
            toughness_num: row.get(16)?,
            loyalty_num: row.get(17)?,
            layout: row.get(18)?,
            card_faces: parse_json_opt(row.get(19)?)?,
            image_uris: parse_json_opt(row.get(20)?)?,
        })
    })?;
    let mut cards = Vec::new();
    for row in rows {
        let mut card = row?;
        core::recompute_numeric(&mut card);
        cards.push(card);
    }
    Ok(cards)
}

fn load_sets(conn: &Connection) -> Result<Vec<CardSet>> {
    let mut stmt = conn.prepare(
        "SELECT id, code, name, set_type, block, card_count, released_at FROM sets ORDER BY code",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(CardSet {
            id: row.get(0)?,
            code: row.get(1)?,
            name: row.get(2)?,
            set_type: row.get(3)?,
            block: row.get(4)?,
            card_count: row.get(5)?,
            released_at: row.get(6)?,
        })
    })?;
    let mut sets = Vec::new();
    for row in rows {
        sets.push(row?);
    }
    Ok(sets)
}

fn insert_catalog(conn: &Connection, snapshot: &Snapshot, label: &str) -> Result<usize> {
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM cards", [])?;
    tx.execute("DELETE FROM sets", [])?;
    for set in &snapshot.sets {
        let hash = sha256_hex(serde_json::to_string(set)?.as_bytes());
        tx.execute(
            "INSERT INTO sets (code, id, name, set_type, block, card_count, released_at, source, content_hash)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                set.code,
                set.id,
                set.name,
                set.set_type,
                set.block,
                set.card_count,
                set.released_at,
                label,
                hash
            ],
        )?;
    }
    for card in &snapshot.cards {
        let hash = sha256_hex(serde_json::to_string(card)?.as_bytes());
        tx.execute(
            "INSERT INTO cards (id, name, set_code, set_name, collector_number, rarity,
                                mana_cost, cmc, type_line, oracle_text, colors_json,
                                color_identity_json, power, toughness, loyalty, power_num,
                                toughness_num, loyalty_num, layout, card_faces_json,
                                image_uris_json, source, content_hash)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
                     ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23)",
            params![
                card.id,
                card.name,
                card.set,
                card.set_name,
                card.collector_number,
                card.rarity,
                card.mana_cost,
                card.cmc,
                card.type_line,
                card.oracle_text,
                card.colors
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?,
                card.color_identity
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?,
                card.power,
                card.toughness,
                card.loyalty,
                card.power_num,
                card.toughness_num,
                card.loyalty_num,
                card.layout,
                card.card_faces
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?,
                card.image_uris
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?,
                label,
                hash
            ],
        )?;
    }
    tx.commit()?;
    Ok(snapshot.cards.len())
}

fn seed_if_empty(conn: &Connection, data_dir: &Path) -> Result<()> {
    let cards: i64 = conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))?;
    let sets: i64 = conn.query_row("SELECT COUNT(*) FROM sets", [], |r| r.get(0))?;
    if cards == 0 && sets == 0 {
        import_snapshot_text(
            conn,
            data_dir,
            FIXTURE_SNAPSHOT,
            "embedded:fixtures/scryfall-snapshot.json",
            None,
        )
        .context("seed embedded fixture snapshot")?;
    }
    Ok(())
}

fn import_snapshot_text(
    conn: &Connection,
    data_dir: &Path,
    raw: &str,
    label: &str,
    source_hint: Option<&str>,
) -> Result<Value> {
    let snapshot = parse_snapshot(raw, source_hint)?;
    let count = insert_catalog(conn, &snapshot, label)?;
    let digest = sha256_hex(raw.as_bytes());
    record_provenance(data_dir, label, &digest, raw.len())?;
    Ok(json!({
        "object": "snapshot_import",
        "schema": SNAPSHOT_SCHEMA,
        "source": snapshot.source,
        "source_label": label,
        "cards": count,
        "sets": snapshot.sets.len(),
        "sha256": digest,
        "bytes": raw.len(),
        "provenance_recorded": true
    }))
}

fn import_backup_text(conn: &Connection, data_dir: &Path, raw: &str, label: &str) -> Result<Value> {
    let root: Value = serde_json::from_str(raw).context("backup is not valid JSON")?;
    let mut summary = import_snapshot_text(conn, data_dir, raw, label, None)?;
    let mut restored = 0usize;
    if let Some(saved) = root.get("saved_lists").and_then(|v| v.as_array()) {
        let cards = load_cards(conn)?;
        let by_id: BTreeMap<String, Card> = cards.into_iter().map(|c| (c.id.clone(), c)).collect();
        for item in saved {
            let kind = item
                .get("kind")
                .and_then(|v| v.as_str())
                .unwrap_or("deck");
            if !matches!(kind, "list" | "deck") {
                bail!("saved_lists entry has invalid kind `{kind}`");
            }
            let name = item
                .get("name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| anyhow!("saved_lists entry is missing name"))?;
            let resolve = |key: &str| -> Result<Vec<Card>> {
                let mut out = Vec::new();
                if let Some(ids) = item.get(key).and_then(|v| v.as_array()) {
                    for id in ids {
                        let id = id
                            .as_str()
                            .ok_or_else(|| anyhow!("saved list card ids must be strings"))?;
                        let card = by_id
                            .get(id)
                            .ok_or_else(|| anyhow!("saved list references unknown card id `{id}`"))?;
                        out.push(card.clone());
                    }
                }
                Ok(out)
            };
            let main = resolve("cards")?;
            let side = resolve("sideboard")?;
            save_saved(conn, data_dir, kind, name, &main, &side, "backup-import")?;
            restored += 1;
        }
    }
    summary["saved_lists_restored"] = json!(restored);
    Ok(summary)
}

fn export_backup_value(conn: &Connection) -> Result<Value> {
    let cards = load_cards(conn)?;
    let sets = load_sets(conn)?;
    let mut saved_lists = Vec::new();
    let mut stmt = conn.prepare(
        "SELECT kind, name, cards_json, sideboard_json FROM saved_lists ORDER BY kind, name",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
        ))
    })?;
    for row in rows {
        let (kind, name, cards_json, sideboard_json) = row?;
        let card_ids: Value = serde_json::from_str(&cards_json)?;
        let sideboard_ids: Value = serde_json::from_str(&sideboard_json)?;
        saved_lists.push(json!({
            "kind": kind,
            "name": name,
            "cards": card_ids,
            "sideboard": sideboard_ids
        }));
    }
    Ok(json!({
        "schema": SNAPSHOT_SCHEMA,
        "source": "export",
        "attribution": ATTRIBUTION,
        "cards": cards,
        "sets": sets,
        "saved_lists": saved_lists
    }))
}

fn export_file(conn: &Connection, path: &Path) -> Result<Value> {
    let backup = export_backup_value(conn)?;
    let text = serde_json::to_string_pretty(&backup)?;
    fs::write(path, text.as_bytes()).with_context(|| format!("write {}", path.display()))?;
    let digest = sha256_hex(text.as_bytes());
    Ok(json!({
        "object": "export",
        "file": path.display().to_string(),
        "cards": backup["cards"].as_array().map(|a| a.len()).unwrap_or(0),
        "sets": backup["sets"].as_array().map(|a| a.len()).unwrap_or(0),
        "saved_lists": backup["saved_lists"].as_array().map(|a| a.len()).unwrap_or(0),
        "bytes": text.len(),
        "sha256": digest
    }))
}

fn save_saved(
    conn: &Connection,
    data_dir: &Path,
    kind: &str,
    name: &str,
    cards: &[Card],
    sideboard: &[Card],
    source: &str,
) -> Result<Value> {
    if !matches!(kind, "list" | "deck") {
        bail!("bad_query: saved kind must be list or deck");
    }
    if name.trim().is_empty() {
        bail!("bad_query: saved name must not be empty");
    }
    let card_ids: Vec<String> = cards.iter().map(|c| c.id.clone()).collect();
    let side_ids: Vec<String> = sideboard.iter().map(|c| c.id.clone()).collect();
    let cards_json = serde_json::to_string(&card_ids)?;
    let sideboard_json = serde_json::to_string(&side_ids)?;
    let unique: BTreeSet<&String> = card_ids.iter().collect();
    let content = format!("{cards_json}|{sideboard_json}");
    let content_hash = sha256_hex(content.as_bytes());
    let existing: Option<i64> = conn
        .query_row(
            "SELECT id FROM saved_lists WHERE kind = ?1 AND name = ?2",
            params![kind, name],
            |r| r.get(0),
        )
        .optional()?;
    let replaced = existing.is_some();
    let id = if let Some(id) = existing {
        conn.execute(
            "UPDATE saved_lists
             SET cards_json = ?1, sideboard_json = ?2, card_count = ?3, unique_cards = ?4,
                 content_hash = ?5, source = ?6, sha256 = ?7, updated_at = datetime('now')
             WHERE id = ?8",
            params![
                cards_json,
                sideboard_json,
                cards.len() as i64,
                unique.len() as i64,
                content_hash,
                source,
                content_hash,
                id
            ],
        )?;
        id
    } else {
        conn.execute(
            "INSERT INTO saved_lists (kind, name, cards_json, sideboard_json, card_count,
                                      unique_cards, content_hash, source, sha256)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                kind,
                name,
                cards_json,
                sideboard_json,
                cards.len() as i64,
                unique.len() as i64,
                content_hash,
                source,
                content_hash
            ],
        )?;
        conn.last_insert_rowid()
    };
    let label = format!("saved:{kind}:{name}");
    record_provenance(data_dir, &label, &content_hash, content.len())?;
    Ok(json!({
        "object": "saved",
        "id": id,
        "kind": kind,
        "name": name,
        "card_count": cards.len(),
        "unique_cards": unique.len(),
        "sideboard_count": sideboard.len(),
        "sha256": content_hash,
        "replaced": replaced
    }))
}

fn resolve_saved_id(conn: &Connection, kind: &str, target: &str) -> Result<Option<(i64, String)>> {
    if let Ok(id) = target.parse::<i64>() {
        let row = conn
            .query_row(
                "SELECT id, name FROM saved_lists WHERE kind = ?1 AND id = ?2",
                params![kind, id],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?;
        if row.is_some() {
            return Ok(row);
        }
    }
    let row = conn
        .query_row(
            "SELECT id, name FROM saved_lists WHERE kind = ?1 AND name = ?2",
            params![kind, target],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?;
    Ok(row)
}

fn load_saved_raw(conn: &Connection, kind: &str, target: &str) -> Result<(Value, Vec<String>, Vec<String>)> {
    let (id, _name) = resolve_saved_id(conn, kind, target)?
        .ok_or_else(|| anyhow!("not_found: saved {kind} `{target}` not found"))?;
    let row = conn.query_row(
        "SELECT kind, name, cards_json, sideboard_json, card_count, unique_cards, sha256,
                source, created_at, updated_at
         FROM saved_lists WHERE id = ?1",
        params![id],
        |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, String>(8)?,
                r.get::<_, String>(9)?,
            ))
        },
    )?;
    let (kind, name, cards_json, side_json, count, unique, sha, source, created_at, updated_at) = row;
    let card_ids: Vec<String> = serde_json::from_str(&cards_json)?;
    let side_ids: Vec<String> = serde_json::from_str(&side_json)?;
    let value = json!({
        "object": "saved",
        "id": id,
        "kind": kind,
        "name": name,
        "card_count": count,
        "unique_cards": unique,
        "sideboard_count": side_ids.len(),
        "sha256": sha,
        "source": source,
        "created_at": created_at,
        "updated_at": updated_at,
        "_cards_json": cards_json,
        "_sideboard_json": side_json
    });
    Ok((value, card_ids, side_ids))
}

fn load_saved_full(conn: &Connection, kind: &str, target: &str) -> Result<Value> {
    let (mut value, card_ids, side_ids) = load_saved_raw(conn, kind, target)?;
    let cards = load_cards(conn)?;
    let by_id: BTreeMap<String, Card> = cards.into_iter().map(|c| (c.id.clone(), c)).collect();
    let resolve = |ids: &[String]| -> Result<Vec<Card>> {
        let mut out = Vec::new();
        for id in ids {
            let card = by_id
                .get(id)
                .ok_or_else(|| anyhow!("not_found: saved list references unknown card id `{id}`"))?;
            out.push(card.clone());
        }
        Ok(out)
    };
    value["cards"] = json!(resolve(&card_ids)?);
    value["sideboard"] = json!(resolve(&side_ids)?);
    if let Some(obj) = value.as_object_mut() {
        obj.remove("_cards_json");
        obj.remove("_sideboard_json");
    }
    Ok(value)
}

fn load_saved_cards(conn: &Connection, target: &str) -> Result<(String, Vec<Card>, Vec<Card>)> {
    let kind = match resolve_saved_id(conn, "deck", target)? {
        Some(_) => "deck",
        None => "list",
    };
    let (_, card_ids, side_ids) = load_saved_raw(conn, kind, target)?;
    let cards = load_cards(conn)?;
    let by_id: BTreeMap<String, Card> = cards.into_iter().map(|c| (c.id.clone(), c)).collect();
    let resolve = |ids: &[String]| -> Result<Vec<Card>> {
        let mut out = Vec::new();
        for id in ids {
            let card = by_id
                .get(id)
                .ok_or_else(|| anyhow!("not_found: saved list references unknown card id `{id}`"))?;
            out.push(card.clone());
        }
        Ok(out)
    };
    Ok((kind.to_string(), resolve(&card_ids)?, resolve(&side_ids)?))
}

fn list_saved(conn: &Connection, kind: &str) -> Result<Value> {
    let mut stmt = conn.prepare(
        "SELECT id, kind, name, card_count, unique_cards, sha256, source, created_at, updated_at
         FROM saved_lists WHERE kind = ?1 ORDER BY name, id",
    )?;
    let rows = stmt.query_map(params![kind], |r| {
        Ok(json!({
            "id": r.get::<_, i64>(0)?,
            "kind": r.get::<_, String>(1)?,
            "name": r.get::<_, String>(2)?,
            "card_count": r.get::<_, i64>(3)?,
            "unique_cards": r.get::<_, i64>(4)?,
            "sha256": r.get::<_, String>(5)?,
            "source": r.get::<_, String>(6)?,
            "created_at": r.get::<_, String>(7)?,
            "updated_at": r.get::<_, String>(8)?
        }))
    })?;
    let mut items = Vec::new();
    for row in rows {
        items.push(row?);
    }
    let object = if kind == "deck" { "decks" } else { "lists" };
    Ok(json!({
        "object": object,
        "kind": kind,
        "total": items.len(),
        "items": items
    }))
}

fn delete_saved(conn: &Connection, kind: &str, target: &str) -> Result<Value> {
    let (id, name) = resolve_saved_id(conn, kind, target)?
        .ok_or_else(|| anyhow!("not_found: saved {kind} `{target}` not found"))?;
    conn.execute("DELETE FROM saved_lists WHERE id = ?1", params![id])?;
    Ok(json!({
        "object": "saved_deleted",
        "id": id,
        "kind": kind,
        "name": name
    }))
}

fn stats_value(conn: &Connection) -> Result<Value> {
    let count = |sql: &str| -> Result<i64> { Ok(conn.query_row(sql, [], |r| r.get(0))?) };
    Ok(json!({
        "object": "stats",
        "cards": count("SELECT COUNT(*) FROM cards")?,
        "sets": count("SELECT COUNT(*) FROM sets")?,
        "lists": count("SELECT COUNT(*) FROM saved_lists WHERE kind = 'list'")?,
        "decks": count("SELECT COUNT(*) FROM saved_lists WHERE kind = 'deck'")?,
        "saved_lists": count("SELECT COUNT(*) FROM saved_lists")?,
        "image_types": IMAGE_TYPES.len(),
        "routes": ROUTE_COUNT,
        "fixture_sha256": sha256_hex(FIXTURE_SNAPSHOT.as_bytes()),
        "deck_fixture_sha256": sha256_hex(FIXTURE_DECK.as_bytes()),
        "network": "disabled"
    }))
}

fn read_provenance(data_dir: &Path) -> Vec<Value> {
    let path = data_dir.join("provenance.jsonl");
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .collect()
}

fn provenance_value(data_dir: &Path) -> Result<Value> {
    let records = read_provenance(data_dir);
    let imports = records
        .iter()
        .filter(|r| {
            r.get("source").and_then(|s| s.as_str())
                != Some("embedded:fixtures/scryfall-snapshot.json")
        })
        .count();
    Ok(json!({
        "object": "provenance",
        "embedded_fixture": "embedded:fixtures/scryfall-snapshot.json",
        "embedded_fixture_sha256": sha256_hex(FIXTURE_SNAPSHOT.as_bytes()),
        "embedded_deck_fixture": "embedded:fixtures/deck-sample.txt",
        "embedded_deck_fixture_sha256": sha256_hex(FIXTURE_DECK.as_bytes()),
        "attribution": ATTRIBUTION,
        "notice": NOTICE_TEXT,
        "records": records,
        "imports": imports,
        "network": "disabled"
    }))
}

// ---------------------------------------------------------------------------
// Sets and image/proxy helpers
// ---------------------------------------------------------------------------

fn parse_sets_args(raw_args: &[String]) -> Result<Vec<(String, String)>> {
    let mut out = Vec::new();
    for raw in raw_args {
        let (key, value) = raw
            .split_once('=')
            .ok_or_else(|| anyhow!("set query `{raw}` must be key=value"))?;
        let key = match key.trim().to_ascii_lowercase().as_str() {
            "set_type" | "type" => "set_type".to_string(),
            "code" | "name" | "block" | "released_at" => key.trim().to_ascii_lowercase(),
            other => bail!("unknown set query key `{other}`; expected code|name|block|set_type|released_at"),
        };
        out.push((key, value.trim().to_string()));
    }
    Ok(out)
}

fn set_attr(set: &CardSet, key: &str) -> Option<String> {
    match key {
        "code" => Some(set.code.clone()),
        "name" => Some(set.name.clone()),
        "block" => Some(set.block.clone()),
        "set_type" => Some(set.set_type.clone()),
        "released_at" => Some(set.released_at.clone()),
        _ => None,
    }
}

fn filter_sets(
    sets: &[CardSet],
    args: &[(String, String)],
    exact_args: &[(String, String)],
    invert: bool,
    sort: Option<&str>,
) -> Result<Vec<CardSet>> {
    let mut out: Vec<CardSet> = sets
        .iter()
        .filter(|set| {
            let mut base = true;
            if !args.is_empty() {
                base = args.iter().any(|(key, value)| {
                    set_attr(set, key)
                        .map(|attr| attr.to_lowercase().contains(&value.to_lowercase()))
                        .unwrap_or(false)
                });
            }
            if base && !exact_args.is_empty() {
                base = exact_args.iter().all(|(key, value)| {
                    set_attr(set, key)
                        .map(|attr| attr.eq_ignore_ascii_case(value))
                        .unwrap_or(false)
                });
            }
            if invert {
                !base
            } else {
                base
            }
        })
        .cloned()
        .collect();
    if let Some(key) = sort {
        match key {
            "code" => out.sort_by(|a, b| a.code.cmp(&b.code)),
            "name" => out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
            "block" => out.sort_by(|a, b| a.block.to_lowercase().cmp(&b.block.to_lowercase())),
            "set_type" => out.sort_by(|a, b| a.set_type.cmp(&b.set_type)),
            "card_count" => out.sort_by(|a, b| a.card_count.cmp(&b.card_count)),
            "released_at" => out.sort_by(|a, b| a.released_at.cmp(&b.released_at)),
            other => bail!("unknown set sort key `{other}`; expected code|name|block|set_type|card_count|released_at"),
        }
    }
    Ok(out)
}

fn sets_value(sets: &[CardSet], group: &str) -> Result<Value> {
    if group == "none" || group.is_empty() {
        return Ok(json!({
            "object": "sets",
            "total": sets.len(),
            "sets": sets
        }));
    }
    let key_fn: fn(&CardSet) -> String = match group {
        "code" => |s| s.code.clone(),
        "name" => |s| s.name.clone(),
        "block" => |s| s.block.clone(),
        "set_type" => |s| s.set_type.clone(),
        "released_at" => |s| s.released_at.clone(),
        other => bail!("unknown set group key `{other}`; expected none|code|name|block|set_type|released_at"),
    };
    let mut groups: BTreeMap<String, Vec<CardSet>> = BTreeMap::new();
    for set in sets {
        groups.entry(key_fn(set)).or_default().push(set.clone());
    }
    let mut map = serde_json::Map::new();
    for (key, group_sets) in groups {
        map.insert(key, json!(group_sets));
    }
    Ok(json!({
        "object": "sets",
        "group_by": group,
        "total": sets.len(),
        "groups": Value::Object(map)
    }))
}

fn run_proxies(cards: &[Card], sideboard: &[Card], opts: &ProxyOptions, out_dir: &Path) -> Result<Value> {
    let pages = create_proxy_sheets(cards, sideboard, opts)?;
    fs::create_dir_all(out_dir)
        .with_context(|| format!("create proxy output dir {}", out_dir.display()))?;
    let mut page_values = Vec::new();
    for (name, bytes) in pages {
        let path = out_dir.join(&name);
        fs::write(&path, &bytes).with_context(|| format!("write {}", path.display()))?;
        page_values.push(json!({
            "file": name,
            "path": path.display().to_string(),
            "bytes": bytes.len(),
            "sha256": sha256_hex(&bytes)
        }));
    }
    Ok(json!({
        "object": "proxies",
        "out": out_dir.display().to_string(),
        "page_count": page_values.len(),
        "cards": cards.len() + sideboard.len(),
        "scaling_factor": opts.scaling_factor,
        "margins": [opts.margins.0, opts.margins.1],
        "cut_space": opts.cut_space,
        "image_format": opts.image_format,
        "pages": page_values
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

fn internal_err(err: anyhow::Error) -> ApiError {
    let msg = err.to_string();
    if msg.contains("not_found") {
        api_err(StatusCode::NOT_FOUND, "not_found", &msg)
    } else if msg.contains("bad_query") || msg.contains("unknown") || msg.contains("must") || msg.contains("expects") {
        api_err(StatusCode::BAD_REQUEST, "bad_query", &msg)
    } else if msg.contains("network_disabled") || msg.contains("unsupported_format") || msg.contains("image_unavailable") {
        api_err(StatusCode::BAD_REQUEST, "bad_request", &msg)
    } else {
        api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &msg)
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
    let normalized = if normalized.is_empty() {
        "index.html"
    } else {
        normalized
    };
    if let Some(asset) = CrateAssets::get(normalized) {
        let mime = match normalized.rsplit('.').next().unwrap_or("") {
            "html" => "text/html; charset=utf-8",
            "css" => "text/css; charset=utf-8",
            "js" => "application/javascript; charset=utf-8",
            "json" => "application/json",
            "svg" => "image/svg+xml",
            "txt" => "text/plain; charset=utf-8",
            _ => "application/octet-stream",
        };
        return bytes_response(mime, asset.data.to_vec());
    }
    if let Some((mime, bytes)) = port_ui::get(path) {
        return bytes_response(&mime, bytes);
    }
    json_status(
        StatusCode::NOT_FOUND,
        error_json(
            404,
            "not_found",
            &format!("no route or asset for /{normalized}"),
        ),
    )
}

fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(http_healthz))
        .route("/provenance", get(http_provenance))
        .route("/stats", get(http_stats))
        .route("/api/stats", get(http_stats))
        .route("/api/cards", get(http_cards))
        .route("/api/cards/{id}", get(http_card))
        .route("/api/sets", get(http_sets))
        .route("/api/sets/{code}", get(http_set))
        .route("/api/lists", get(http_lists).post(http_lists_create))
        .route("/api/lists/{target}", get(http_list_get).delete(http_list_delete))
        .route("/api/decks", get(http_decks).post(http_decks_create))
        .route("/api/decks/{target}", get(http_deck_get).delete(http_deck_delete))
        .route("/api/deck/parse", post(http_deck_parse))
        .route("/api/deck/export", post(http_deck_export))
        .route("/api/random/sample", post(http_random_sample))
        .route("/api/random/card", get(http_random_card))
        .route("/api/random/pack", post(http_random_pack))
        .route("/api/images/download", post(http_images_download))
        .route("/api/proxies", post(http_proxies))
        .route("/api/export", get(http_export))
        .route("/api/import", post(http_import))
        .route("/api/sample-deck", get(http_sample_deck))
        .route("/", get(http_ui))
        .route("/{*path}", any(http_asset))
        .fallback(http_fallback)
        .with_state(state)
}

async fn http_healthz(State(state): State<AppState>) -> Json<Value> {
    let conn = state.db.lock().unwrap();
    let count = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0);
    Json(health_payload(
        PORT_ID,
        json!({
            "cards": count("SELECT COUNT(*) FROM cards"),
            "sets": count("SELECT COUNT(*) FROM sets"),
            "lists": count("SELECT COUNT(*) FROM saved_lists WHERE kind = 'list'"),
            "decks": count("SELECT COUNT(*) FROM saved_lists WHERE kind = 'deck'"),
            "routes": ROUTE_COUNT,
            "ui_assets": port_ui::asset_count() + CrateAssets::iter().count(),
            "fixture_sha256": sha256_hex(FIXTURE_SNAPSHOT.as_bytes()),
            "network": "disabled",
            "scraping": "disabled"
        }),
    ))
}

async fn http_provenance(State(state): State<AppState>) -> Response {
    match provenance_value(&state.data_dir) {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => api_response(Err(internal_err(e))),
    }
}

async fn http_stats(State(state): State<AppState>) -> Response {
    let result = (|| -> Result<Value> {
        let conn = state.db.lock().map_err(|e| anyhow!(e.to_string()))?;
        stats_value(&conn)
    })();
    match result {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => api_response(Err(internal_err(e))),
    }
}

fn query_bool(map: &BTreeMap<String, String>, key: &str, default: bool) -> std::result::Result<bool, ApiError> {
    match map.get(key) {
        None => Ok(default),
        Some(raw) => match raw.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" | "on" => Ok(true),
            "false" | "0" | "no" | "off" => Ok(false),
            other => Err(api_err(
                StatusCode::BAD_REQUEST,
                "bad_query",
                &format!("query `{key}` expects true|false, got `{other}`"),
            )),
        },
    }
}

async fn http_cards(
    State(state): State<AppState>,
    AxQuery(params): AxQuery<BTreeMap<String, String>>,
) -> Response {
    let result = (|| -> ApiResult {
        let conn = state
            .db
            .lock()
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let all = load_cards(&conn).map_err(internal_err)?;
        let mode = params
            .get("mode")
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_else(|| "loose".to_string());
        if !matches!(mode.as_str(), "loose" | "exact") {
            return Err(api_err(
                StatusCode::BAD_REQUEST,
                "bad_query",
                "mode must be loose or exact",
            ));
        }
        let invert = query_bool(&params, "invert", false)?;
        let all_faces = query_bool(&params, "all_faces", false)?;
        let mut args = Vec::new();
        for (key, value) in &params {
            if matches!(
                key.as_str(),
                "mode" | "invert" | "all_faces" | "sort" | "group" | "limit"
            ) {
                continue;
            }
            let arg = query_arg_from_value(key, &Value::String(value.clone()))
                .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e.to_string()))?;
            args.push(arg);
        }
        let limit = match params.get("limit") {
            None => None,
            Some(raw) => Some(raw.parse::<usize>().map_err(|_| {
                api_err(StatusCode::BAD_REQUEST, "bad_query", "limit must be a non-negative integer")
            })?),
        };
        let sort = params.get("sort").map(String::as_str);
        let group = params.get("group").map(String::as_str);
        if let Some(key) = sort {
            validate_sort(key).map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e.to_string()))?;
        }
        if let Some(key) = group {
            validate_group(key).map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e.to_string()))?;
        }
        let exact = mode == "exact";
        let value = if args.is_empty() {
            let mut cards = all.clone();
            if let Some(key) = sort {
                cards = sort_cards(&cards, key).map_err(internal_err)?;
            }
            if let Some(limit) = limit {
                cards.truncate(limit);
            }
            if let Some(key) = group {
                let groups = group_cards(&cards, key).map_err(internal_err)?;
                json!({"object": "cards", "group_by": key, "total": cards.len(), "groups": groups_to_json(&groups)})
            } else {
                json!({"object": "cards", "total": cards.len(), "cards": cards})
            }
        } else {
            let mut cards = filter_cards(&all, &args, exact, invert, all_faces, None);
            if let Some(key) = sort {
                cards = sort_cards(&cards, key).map_err(internal_err)?;
            }
            if let Some(limit) = limit {
                cards.truncate(limit);
            }
            if let Some(key) = group {
                let groups = group_cards(&cards, key).map_err(internal_err)?;
                json!({"object": "cards", "group_by": key, "total": cards.len(), "groups": groups_to_json(&groups)})
            } else {
                json!({"object": "cards", "total": cards.len(), "cards": cards})
            }
        };
        Ok(value)
    })();
    api_response(result)
}

async fn http_card(State(state): State<AppState>, AxPath(id): AxPath<String>) -> Response {
    let result = (|| -> ApiResult {
        let conn = state
            .db
            .lock()
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let cards = load_cards(&conn).map_err(internal_err)?;
        let card = cards
            .into_iter()
            .find(|c| c.id == id)
            .ok_or_else(|| api_err(StatusCode::NOT_FOUND, "not_found", &format!("card `{id}` not found")))?;
        Ok(json!({"object": "card", "card": card}))
    })();
    api_response(result)
}

async fn http_sets(
    State(state): State<AppState>,
    AxQuery(params): AxQuery<BTreeMap<String, String>>,
) -> Response {
    let result = (|| -> ApiResult {
        let conn = state
            .db
            .lock()
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let sets = load_sets(&conn).map_err(internal_err)?;
        let mode = params
            .get("mode")
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_else(|| "loose".to_string());
        if !matches!(mode.as_str(), "loose" | "exact") {
            return Err(api_err(StatusCode::BAD_REQUEST, "bad_query", "mode must be loose or exact"));
        }
        let invert = query_bool(&params, "invert", false)?;
        let mut loose = Vec::new();
        let mut exact = Vec::new();
        for (key, value) in &params {
            if matches!(key.as_str(), "mode" | "invert" | "sort" | "group") {
                continue;
            }
            let normalized = match key.to_ascii_lowercase().as_str() {
                "set_type" | "type" => "set_type".to_string(),
                "code" | "name" | "block" | "released_at" => key.to_ascii_lowercase(),
                other => {
                    return Err(api_err(
                        StatusCode::BAD_REQUEST,
                        "bad_query",
                        &format!("unknown set query key `{other}`"),
                    ))
                }
            };
            let pair = (normalized, value.clone());
            if mode == "exact" {
                exact.push(pair);
            } else {
                loose.push(pair);
            }
        }
        let group = params.get("group").map(|s| s.as_str()).unwrap_or("none");
        let filtered = filter_sets(&sets, &loose, &exact, invert, params.get("sort").map(|s| s.as_str()))
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e.to_string()))?;
        sets_value(&filtered, group).map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e.to_string()))
    })();
    api_response(result)
}

async fn http_set(State(state): State<AppState>, AxPath(code): AxPath<String>) -> Response {
    let result = (|| -> ApiResult {
        let conn = state
            .db
            .lock()
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let sets = load_sets(&conn).map_err(internal_err)?;
        let set = sets
            .into_iter()
            .find(|s| s.code.eq_ignore_ascii_case(&code))
            .ok_or_else(|| api_err(StatusCode::NOT_FOUND, "not_found", &format!("set `{code}` not found")))?;
        let set_cards: Vec<Card> = load_cards(&conn)
            .map_err(internal_err)?
            .into_iter()
            .filter(|c| c.set == set.code)
            .collect();
        Ok(json!({"object": "set", "set": set, "cards": set_cards, "card_count": set_cards.len()}))
    })();
    api_response(result)
}

async fn http_lists(State(state): State<AppState>) -> Response {
    let result = (|| -> ApiResult {
        let conn = state
            .db
            .lock()
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        list_saved(&conn, "list").map_err(internal_err)
    })();
    api_response(result)
}

async fn http_decks(State(state): State<AppState>) -> Response {
    let result = (|| -> ApiResult {
        let conn = state
            .db
            .lock()
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        list_saved(&conn, "deck").map_err(internal_err)
    })();
    api_response(result)
}

fn body_json(body: std::result::Result<Json<Value>, JsonRejection>) -> std::result::Result<Value, ApiError> {
    let Json(body) = body.map_err(|e| {
        api_err(
            StatusCode::BAD_REQUEST,
            "bad_request",
            &format!("invalid JSON body: {e}"),
        )
    })?;
    Ok(body)
}

fn opt_u64(body: &Value, key: &str) -> std::result::Result<Option<u64>, ApiError> {
    match body.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n
            .as_u64()
            .map(Some)
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", &format!("`{key}` must be a non-negative integer"))),
        Some(Value::String(s)) => s
            .trim()
            .parse::<u64>()
            .map(Some)
            .map_err(|_| api_err(StatusCode::BAD_REQUEST, "bad_request", &format!("`{key}` must be a non-negative integer"))),
        _ => Err(api_err(StatusCode::BAD_REQUEST, "bad_request", &format!("`{key}` must be a non-negative integer"))),
    }
}

fn opt_usize(body: &Value, key: &str) -> std::result::Result<Option<usize>, ApiError> {
    Ok(opt_u64(body, key)?.map(|n| n as usize))
}

fn opt_f64(body: &Value, key: &str, default: f64) -> std::result::Result<f64, ApiError> {
    match body.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Number(n)) => n
            .as_f64()
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", &format!("`{key}` must be a finite number"))),
        Some(Value::String(s)) => s
            .trim()
            .parse::<f64>()
            .map_err(|_| api_err(StatusCode::BAD_REQUEST, "bad_request", &format!("`{key}` must be a finite number"))),
        _ => Err(api_err(StatusCode::BAD_REQUEST, "bad_request", &format!("`{key}` must be a finite number"))),
    }
}

fn opt_bool(body: &Value, key: &str, default: bool) -> std::result::Result<bool, ApiError> {
    match body.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Bool(b)) => Ok(*b),
        Some(Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" | "on" => Ok(true),
            "false" | "0" | "no" | "off" => Ok(false),
            _ => Err(api_err(StatusCode::BAD_REQUEST, "bad_request", &format!("`{key}` must be a boolean"))),
        },
        _ => Err(api_err(StatusCode::BAD_REQUEST, "bad_request", &format!("`{key}` must be a boolean"))),
    }
}

fn card_ids_filter(cards: Vec<Card>, body: &Value) -> std::result::Result<Vec<Card>, ApiError> {
    let Some(ids) = body.get("card_ids") else {
        return Ok(cards);
    };
    let Value::Array(items) = ids else {
        return Err(api_err(StatusCode::BAD_REQUEST, "bad_request", "`card_ids` must be an array of strings"));
    };
    let mut wanted = BTreeSet::new();
    for item in items {
        let id = item
            .as_str()
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "`card_ids` must be an array of strings"))?;
        wanted.insert(id.to_string());
    }
    Ok(cards.into_iter().filter(|c| wanted.contains(&c.id)).collect())
}

fn saved_create_with_conn(
    conn: &Connection,
    data_dir: &Path,
    kind: &str,
    body: &Value,
) -> std::result::Result<Value, ApiError> {
    let name = body
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "`name` is required"))?;
    let (cards, sideboard) = if let Some(text) = body.get("text").and_then(|v| v.as_str()) {
        let all = load_cards(conn).map_err(internal_err)?;
        let parsed = parse_deck(
            text,
            &all,
            &DeckParseOptions {
                only_playable: opt_bool(body, "only_playable", true)?,
                seed: opt_u64(body, "seed")?,
            },
        );
        (parsed.cards, parsed.sideboard)
    } else if body.get("cards").is_some() || body.get("card_ids").is_some() {
        let all = load_cards(conn).map_err(internal_err)?;
        let by_id: BTreeMap<String, Card> = all.into_iter().map(|c| (c.id.clone(), c)).collect();
        let resolve = |key: &str| -> std::result::Result<Vec<Card>, ApiError> {
            let Some(value) = body.get(key) else {
                return Ok(Vec::new());
            };
            let Value::Array(items) = value else {
                return Err(api_err(StatusCode::BAD_REQUEST, "bad_request", &format!("`{key}` must be an array of card ids")));
            };
            let mut out = Vec::new();
            for item in items {
                let id = item
                    .as_str()
                    .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", &format!("`{key}` must be an array of card ids")))?;
                let card = by_id
                    .get(id)
                    .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_query", &format!("unknown card id `{id}`")))?;
                out.push(card.clone());
            }
            Ok(out)
        };
        let main = if body.get("cards").is_some() {
            let cards_key = body.get("cards").cloned();
            let mut b2 = body.clone();
            if let Some(v) = cards_key {
                b2["card_ids"] = v;
            }
            let all = load_cards(conn).map_err(internal_err)?;
            let by_id: BTreeMap<String, Card> = all.into_iter().map(|c| (c.id.clone(), c)).collect();
            let Value::Array(items) = &b2["card_ids"] else {
                return Err(api_err(StatusCode::BAD_REQUEST, "bad_request", "`cards` must be an array of card ids"));
            };
            let mut out = Vec::new();
            for item in items {
                let id = item
                    .as_str()
                    .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "`cards` must be an array of card ids"))?;
                let card = by_id
                    .get(id)
                    .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_query", &format!("unknown card id `{id}`")))?;
                out.push(card.clone());
            }
            out
        } else {
            resolve("card_ids")?
        };
        (main, resolve("sideboard")?)
    } else {
        return Err(api_err(
            StatusCode::BAD_REQUEST,
            "bad_request",
            "provide `text` deck content or `cards` id array",
        ));
    };
    save_saved(conn, data_dir, kind, name, &cards, &sideboard, "api:save").map_err(internal_err)
}

async fn http_lists_create(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    http_saved_create(state, "list", body).await
}

async fn http_decks_create(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    http_saved_create(state, "deck", body).await
}

async fn http_saved_create(
    state: AppState,
    kind: &str,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = body_json(body)?;
        let conn = state
            .db
            .lock()
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        saved_create_with_conn(&conn, &state.data_dir, kind, &body)
    })();
    api_response(result)
}

async fn http_list_get(State(state): State<AppState>, AxPath(target): AxPath<String>) -> Response {
    http_saved_get(state, "list", target)
}

async fn http_deck_get(State(state): State<AppState>, AxPath(target): AxPath<String>) -> Response {
    http_saved_get(state, "deck", target)
}

fn http_saved_get(state: AppState, kind: &str, target: String) -> Response {
    let result = (|| -> ApiResult {
        let conn = state
            .db
            .lock()
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        load_saved_full(&conn, kind, &target).map_err(internal_err)
    })();
    api_response(result)
}

async fn http_list_delete(State(state): State<AppState>, AxPath(target): AxPath<String>) -> Response {
    http_saved_delete(state, "list", target)
}

async fn http_deck_delete(State(state): State<AppState>, AxPath(target): AxPath<String>) -> Response {
    http_saved_delete(state, "deck", target)
}

fn http_saved_delete(state: AppState, kind: &str, target: String) -> Response {
    let result = (|| -> ApiResult {
        let conn = state
            .db
            .lock()
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        delete_saved(&conn, kind, &target).map_err(internal_err)
    })();
    api_response(result)
}

async fn http_deck_parse(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = body_json(body)?;
        let text = body
            .get("text")
            .and_then(|v| v.as_str())
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "`text` is required"))?;
        let conn = state
            .db
            .lock()
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let cards = load_cards(&conn).map_err(internal_err)?;
        let parsed = parse_deck(
            text,
            &cards,
            &DeckParseOptions {
                only_playable: opt_bool(&body, "only_playable", true)?,
                seed: opt_u64(&body, "seed")?,
            },
        );
        Ok(parsed_deck_value(&parsed, opt_u64(&body, "seed")?))
    })();
    api_response(result)
}

async fn http_deck_export(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = body_json(body)?;
        let text = body
            .get("text")
            .and_then(|v| v.as_str())
            .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "`text` is required"))?;
        let group_by = body
            .get("group_by")
            .and_then(|v| v.as_str())
            .unwrap_or("type")
            .trim()
            .to_string();
        validate_deck_group(&group_by)
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e.to_string()))?;
        let add_set_codes = opt_bool(&body, "add_set_codes", true)?;
        let conn = state
            .db
            .lock()
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let cards = load_cards(&conn).map_err(internal_err)?;
        let parsed = parse_deck(
            text,
            &cards,
            &DeckParseOptions {
                only_playable: opt_bool(&body, "only_playable", true)?,
                seed: opt_u64(&body, "seed")?,
            },
        );
        let rendered = deck_str(&parsed.cards, &parsed.sideboard, &group_by, add_set_codes)
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e.to_string()))?;
        Ok(json!({
            "object": "deck_export",
            "group_by": group_by,
            "add_set_codes": add_set_codes,
            "card_count": parsed.cards.len(),
            "sideboard_count": parsed.sideboard.len(),
            "deck_str": rendered
        }))
    })();
    api_response(result)
}

async fn http_random_sample(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = body_json(body)?;
        let num = opt_usize(&body, "num")?.ok_or_else(|| {
            api_err(StatusCode::BAD_REQUEST, "bad_request", "`num` is required")
        })?;
        let duplicates = opt_bool(&body, "duplicates", false)?;
        let seed = opt_u64(&body, "seed")?.unwrap_or_else(Rng::seed_from_time);
        let conn = state
            .db
            .lock()
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let cards = card_ids_filter(load_cards(&conn).map_err(internal_err)?, &body)?;
        let mut rng = Rng::new(seed);
        let picked = random_sample(&cards, num, duplicates, &mut rng)
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e.to_string()))?;
        Ok(json!({
            "object": "random_sample",
            "num": num,
            "duplicates": duplicates,
            "seed": seed,
            "count": picked.len(),
            "cards": picked
        }))
    })();
    api_response(result)
}

async fn http_random_card(
    State(state): State<AppState>,
    AxQuery(params): AxQuery<BTreeMap<String, String>>,
) -> Response {
    let result = (|| -> ApiResult {
        let seed = match params.get("seed") {
            None => Rng::seed_from_time(),
            Some(raw) => raw
                .trim()
                .parse::<u64>()
                .map_err(|_| api_err(StatusCode::BAD_REQUEST, "bad_request", "seed must be a non-negative integer"))?,
        };
        let conn = state
            .db
            .lock()
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let cards = load_cards(&conn).map_err(internal_err)?;
        let mut rng = Rng::new(seed);
        let card = random_card(&cards, &mut rng)
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e.to_string()))?;
        Ok(json!({"object": "random_card", "seed": seed, "card": card}))
    })();
    api_response(result)
}

async fn http_random_pack(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = body_json(body)?;
        let num_commons = opt_usize(&body, "commons")?.unwrap_or(11);
        let num_uncommons = opt_usize(&body, "uncommons")?.unwrap_or(3);
        let num_rares = opt_usize(&body, "rares")?.unwrap_or(1);
        let seed = opt_u64(&body, "seed")?.unwrap_or_else(Rng::seed_from_time);
        let conn = state
            .db
            .lock()
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let cards = card_ids_filter(load_cards(&conn).map_err(internal_err)?, &body)?;
        let mut rng = Rng::new(seed);
        let pack = random_pack(&cards, num_commons, num_uncommons, num_rares, &mut rng)
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e.to_string()))?;
        Ok(pack_value(&pack, seed, num_commons, num_uncommons, num_rares))
    })();
    api_response(result)
}

async fn http_images_download(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = body_json(body)?;
        let image_type = body
            .get("image_type")
            .and_then(|v| v.as_str())
            .unwrap_or("normal")
            .trim()
            .to_string();
        validate_image_type(&image_type)
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e.to_string()))?;
        let overwrite = opt_bool(&body, "overwrite", true)?;
        let source_dir = body
            .get("source_dir")
            .and_then(|v| v.as_str())
            .map(PathBuf::from);
        let conn = state
            .db
            .lock()
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let cards = card_ids_filter(load_cards(&conn).map_err(internal_err)?, &body)?;
        drop(conn);
        let out_dir = state
            .data_dir
            .join("images")
            .join(&image_type);
        let value = materialize_images(&cards, &image_type, &out_dir, overwrite, source_dir.as_deref())
            .map_err(internal_err)?;
        Ok(value)
    })();
    api_response(result)
}

async fn http_proxies(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = body_json(body)?;
        let conn = state
            .db
            .lock()
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let all = load_cards(&conn).map_err(internal_err)?;
        let (cards, sideboard) = if let Some(text) = body.get("text").and_then(|v| v.as_str()) {
            let parsed = parse_deck(
                text,
                &all,
                &DeckParseOptions {
                    only_playable: opt_bool(&body, "only_playable", true)?,
                    seed: opt_u64(&body, "seed")?,
                },
            );
            (parsed.cards, parsed.sideboard)
        } else if let Some(target) = body.get("list_id").and_then(|v| v.as_str()) {
            let (_, cards, sideboard) = load_saved_cards(&conn, target).map_err(internal_err)?;
            (cards, sideboard)
        } else {
            return Err(api_err(
                StatusCode::BAD_REQUEST,
                "bad_request",
                "provide `text` deck content or `list_id`",
            ));
        };
        drop(conn);
        let margins = match body.get("margins") {
            None | Some(Value::Null) => (130i64, 130i64),
            Some(Value::Array(items)) if items.len() == 2 => {
                let x = items[0]
                    .as_i64()
                    .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "`margins` must be two integers"))?;
                let y = items[1]
                    .as_i64()
                    .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", "`margins` must be two integers"))?;
                (x, y)
            }
            Some(Value::String(s)) => parse_margins(s)
                .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &e.to_string()))?,
            _ => return Err(api_err(StatusCode::BAD_REQUEST, "bad_request", "`margins` must be two integers or `X,Y`")),
        };
        let quality = opt_u64(&body, "quality")?.unwrap_or(75);
        let quality = u8::try_from(quality)
            .map_err(|_| api_err(StatusCode::BAD_REQUEST, "bad_request", "`quality` must be 1..=95"))?;
        let opts = ProxyOptions {
            scaling_factor: opt_f64(&body, "scaling_factor", 1.0)?,
            margins,
            cut_space: opt_bool(&body, "cut_space", true)?,
            quality,
            image_format: body
                .get("image_format")
                .and_then(|v| v.as_str())
                .unwrap_or("png")
                .to_string(),
            file_names: body
                .get("file_names")
                .and_then(|v| v.as_str())
                .unwrap_or("proxies")
                .to_string(),
            source_dir: body
                .get("source_dir")
                .and_then(|v| v.as_str())
                .map(PathBuf::from),
        };
        let out_dir = state.data_dir.join("proxies");
        let value = run_proxies(&cards, &sideboard, &opts, &out_dir)
            .map_err(internal_err)?;
        Ok(value)
    })();
    api_response(result)
}

async fn http_export(State(state): State<AppState>) -> Response {
    let result = (|| -> ApiResult {
        let conn = state
            .db
            .lock()
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        export_backup_value(&conn).map_err(internal_err)
    })();
    api_response(result)
}

async fn http_import(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = body_json(body)?;
        let raw = serde_json::to_string(&body)
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_request", &format!("serialize body: {e}")))?;
        let conn = state
            .db
            .lock()
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let summary = import_backup_text(&conn, &state.data_dir, &raw, "api:import")
            .map_err(|e| api_err(StatusCode::BAD_REQUEST, "bad_query", &e.to_string()))?;
        Ok(summary)
    })();
    api_response(result)
}

async fn http_sample_deck() -> Response {
    bytes_response("text/plain; charset=utf-8", FIXTURE_DECK.as_bytes().to_vec())
}

async fn http_ui() -> Response {
    ui_response("/")
}

async fn http_asset(AxPath(path): AxPath<String>) -> Response {
    ui_response(&path)
}

async fn http_fallback() -> Response {
    json_status(
        StatusCode::NOT_FOUND,
        error_json(404, "not_found", "no such route"),
    )
}

#[cfg(test)]
mod tests;
