//! P25 — clean-room mtg-ryansaxe parity port.
//!
//! Lightweight single-binary local port of RyanSaxe/mtg behavior: feature
//! extraction, deterministic training/eval CLI, offline weights/inference,
//! simple-bot draft recommendation/simulation, deckbuilder helper,
//! 17Lands-shaped permitted CSV exploration/visualisation, SQLite storage,
//! provenance, embedded UI, CLI + HTTP.

mod core;

#[cfg(test)]
mod tests;

use anyhow::{anyhow, bail, Context, Result};
use axum::extract::rejection::JsonRejection;
use axum::extract::{Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use clap::{Args as ClapArgs, Parser as ClapParser, Subcommand};
use core::{
    allocate_basics, build_deck, build_features, canonical_name, chart_data, chart_json, check_source_permission,
    default_builder_model, default_draft_model, detect_import_kind, draft_sim, ensure_permitted_source,
    evaluate_builder, evaluate_drafter, explore_value, generate_pack, importance_weight,
    is_basic_name, normalize_cards, parse_draft_csv, parse_expansion, parse_game_csv,
    parse_ratings_csv, recommend, render_ascii, render_svg, source_list, sources_value, train_builder,
    train_drafter, BuilderModel, BuilderTrainOpts, CardCount, CardRec, DeckRec, DraftModel,
    DrafterTrainOpts, ExpansionFixture, FeatureSet, PickRec, Rating, RawCard, ATTRIBUTION, SOURCE_PERMISSIONS,
};
use port_core::{health_payload, open_db, record_provenance, resolve_data_dir, sha256_hex};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const PORT_ID: &str = "p25-mtg-ryansaxe";
const MIGRATION: (&str, &str) = (
    "0001_init",
    include_str!("../migrations/0001_init.sql"),
);
const FIXTURE_EXPANSION: &str = include_str!("../fixtures/expansion.json");
const FIXTURE_DRAFT_CSV: &str = include_str!("../fixtures/draft-data.csv");
const FIXTURE_GAME_CSV: &str = include_str!("../fixtures/game-data.csv");
const FIXTURE_RATINGS_CSV: &str = include_str!("../fixtures/ratings.csv");
const NOTICE_TEXT: &str = include_str!("../NOTICE.md");
const ROUTE_COUNT: usize = 23;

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

#[derive(Clone, Debug)]
struct Dataset {
    expansion: String,
    cards: Vec<CardRec>,
    ratings: Vec<Rating>,
    picks: Vec<PickRec>,
    decks: Vec<DeckRec>,
}

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

#[derive(ClapParser)]
#[command(
    name = "port-p25-mtg-ryansaxe",
    version,
    about = "Local clean-room mtg-ryansaxe draft/deckbuilder/feature port (offline, no scraping)"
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

#[derive(ClapArgs, Clone, Debug)]
struct TrainDrafterArgs {
    #[arg(long = "expansion_fname", default_value = "expansion.json")]
    expansion_fname: PathBuf,
    #[arg(long, default_value_t = 32)]
    batch_size: usize,
    #[arg(long, default_value_t = 1.0)]
    train_p: f64,
    #[arg(long, default_value_t = 128)]
    emb_dim: usize,
    #[arg(long, default_value_t = 8)]
    num_encoder_heads: usize,
    #[arg(long, default_value_t = 8)]
    num_decoder_heads: usize,
    #[arg(long, default_value_t = 512)]
    pointwise_ffn_width: usize,
    #[arg(long, default_value_t = 2)]
    num_encoder_layers: usize,
    #[arg(long, default_value_t = 2)]
    num_decoder_layers: usize,
    #[arg(long, default_value_t = 0.0)]
    emb_dropout: f64,
    #[arg(long, default_value_t = 0.1)]
    transformer_dropout: f64,
    #[arg(long, default_value_t = 2000.0)]
    lr_warmup: f64,
    #[arg(long, default_value_t = 1.0)]
    emb_margin: f64,
    #[arg(long, default_value_t = 0.5)]
    emb_lambda: f64,
    #[arg(long, default_value_t = 10.0)]
    rare_lambda: f64,
    #[arg(long, default_value_t = 0.1)]
    cmc_lambda: f64,
    #[arg(long, default_value_t = 1)]
    epochs: usize,
    #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
    verbose: bool,
    #[arg(long = "model_name", default_value = "draft_model")]
    model_name: PathBuf,
    #[arg(long, default_value_t = 42)]
    seed: u64,
}

#[derive(ClapArgs, Clone, Debug)]
struct TrainBuilderArgs {
    #[arg(long = "expansion_fname", default_value = "expansion.json")]
    expansion_fname: PathBuf,
    #[arg(long, default_value_t = 32)]
    batch_size: usize,
    #[arg(long, default_value_t = 1.0)]
    train_p: f64,
    #[arg(long)]
    emb_dim: Option<usize>,
    #[arg(long = "draft_model")]
    draft_model: Option<PathBuf>,
    #[arg(long, default_value_t = 0.2)]
    dropout: f64,
    #[arg(long, default_value_t = 4000.0)]
    lr_warmup: f64,
    #[arg(long, default_value_t = 0.1)]
    cmc_lambda: f64,
    #[arg(long, default_value_t = 1)]
    epochs: usize,
    #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
    verbose: bool,
    #[arg(long = "model_name", default_value = "draft_model")]
    model_name: PathBuf,
    #[arg(long, default_value_t = 42)]
    seed: u64,
}

#[derive(Subcommand)]
enum Command {
    Serve {
        #[arg(long, default_value = "127.0.0.1:18125")]
        addr: String,
    },
    Preprocess {
        #[arg(long, default_value = "p25")]
        expansion: String,
        #[arg(long = "game_data")]
        game_data: Option<PathBuf>,
        #[arg(long = "draft_data")]
        draft_data: Option<PathBuf>,
        #[arg(long = "expansion_fname", default_value = "expansion.json")]
        expansion_fname: PathBuf,
    },
    Features {
        #[arg(long, default_value = "json")]
        format: String,
    },
    Cards,
    Ratings,
    Explore {
        #[arg(long, default_value = "json")]
        format: String,
    },
    Viz {
        #[arg(long, default_value = "colors")]
        chart: String,
        #[arg(long, default_value = "svg")]
        format: String,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    #[command(alias = "infer")]
    Recommend {
        #[arg(long)]
        pack: String,
        #[arg(long, default_value = "")]
        pool: String,
        #[arg(long, default_value_t = 0)]
        position: usize,
        #[arg(long)]
        model: Option<PathBuf>,
    },
    DraftSim {
        #[arg(long, default_value_t = 42)]
        seed: u64,
        #[arg(long, default_value_t = 8)]
        seats: usize,
        #[arg(long, default_value_t = 3)]
        packs: usize,
        #[arg(long, default_value_t = 14)]
        picks_per_pack: usize,
        #[arg(long)]
        model: Option<PathBuf>,
    },
    BuildDeck {
        #[arg(long = "draft-id")]
        draft_id: Option<String>,
        #[arg(long)]
        pool: Option<String>,
        #[arg(long = "pool-file")]
        pool_file: Option<PathBuf>,
        #[arg(long)]
        model: Option<PathBuf>,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    Eval {
        #[arg(long)]
        model: Option<PathBuf>,
        #[arg(long = "builder-model")]
        builder_model: Option<PathBuf>,
    },
    TrainDrafter(TrainDrafterArgs),
    TrainBuilder(TrainBuilderArgs),
    ImportData {
        file: PathBuf,
        #[arg(long, default_value = "auto")]
        kind: String,
        #[arg(long)]
        source: Option<String>,
    },
    Sources,
    Stats,
    Provenance,
    Models,
    Export {
        file: PathBuf,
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
    let data_dir = resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let conn = open_db(&data_dir, &[MIGRATION])?;
    seed_if_empty(&conn, &data_dir)?;

    let mut import_summary: Option<Value> = None;
    if let Some(path) = &cli.import {
        let raw = read_user_file(path)?;
        let source = format!("file:{}", path.display());
        let summary = import_payload(&conn, &data_dir, "auto", &raw, &source)?;
        eprintln!("imported {}", path.display());
        import_summary = Some(summary);
    }
    let mut export_summary: Option<Value> = None;
    if let Some(path) = &cli.export {
        let summary = export_snapshot_file(&conn, path)?;
        eprintln!("exported dataset to {}", path.display());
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
                addr: "127.0.0.1:18125".into(),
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
                eprintln!("port-p25-mtg-ryansaxe listening on http://{addr}");
                axum::serve(listener, app).await?;
                Ok::<(), anyhow::Error>(())
            })?;
        }
        Command::Preprocess {
            expansion,
            game_data,
            draft_data,
            expansion_fname,
        } => {
            let _ = expansion;
            let mut draft_imported = false;
            let mut game_imported = false;
            if let Some(path) = &draft_data {
                let raw = read_user_file(path)?;
                let source = format!("file:{}", path.display());
                import_payload(&conn, &data_dir, "auto", &raw, &source)?;
                draft_imported = true;
            }
            if let Some(path) = &game_data {
                let raw = read_user_file(path)?;
                let source = format!("file:{}", path.display());
                import_payload(&conn, &data_dir, "auto", &raw, &source)?;
                game_imported = true;
            }
            let ds = load_dataset(&conn)?;
            let features = build_features(&ds.cards, &ds.ratings, &ds.expansion);
            let game_rows: i64 = conn.query_row(
                "SELECT COALESCE(SUM(rows_count),0) FROM dataset_rows WHERE kind='game'",
                [],
                |r| r.get(0),
            )?;
            let artifact = json!({
                "schema": "port-p25-mtg-ryansaxe.expansion_artifact.v1",
                "expansion": ds.expansion,
                "cards": ds.cards.len(),
                "feature_dim": features.columns.len(),
                "columns": features.columns,
                "feature_rows": features.rows.len(),
                "picks": ds.picks.len(),
                "decks": ds.decks.len(),
                "game_rows": game_rows,
                "fixture_sha256": sha256_hex(FIXTURE_EXPANSION.as_bytes()),
                "attribution": ATTRIBUTION,
            });
            let text = serde_json::to_string_pretty(&artifact)?;
            write_private(&expansion_fname, &text)?;
            let sha = sha256_hex(text.as_bytes());
            record_provenance(
                &data_dir,
                &format!("artifact:{}", expansion_fname.display()),
                &sha,
                text.len(),
            )?;
            print_json(&json!({
                "object": "preprocess",
                "expansion": ds.expansion,
                "cards": ds.cards.len(),
                "picks": ds.picks.len(),
                "decks": ds.decks.len(),
                "feature_dim": features.columns.len(),
                "feature_rows": features.rows.len(),
                "draft_data_imported": draft_imported,
                "game_data_imported": game_imported,
                "artifact": expansion_fname.display().to_string(),
                "bytes": text.len(),
                "sha256": sha,
                "runtime": "rust-single-binary",
            }));
        }
        Command::Features { format } => {
            let ds = load_dataset(&conn)?;
            let features = build_features(&ds.cards, &ds.ratings, &ds.expansion);
            match format.trim().to_lowercase().as_str() {
                "json" => print_json(&features.to_json()),
                "csv" => print!("{}", features.to_csv()?),
                other => bail!("bad_query: unknown --format `{other}`; expected json|csv"),
            }
        }
        Command::Cards => {
            let ds = load_dataset(&conn)?;
            print_json(&cards_value(&ds.cards));
        }
        Command::Ratings => {
            let ds = load_dataset(&conn)?;
            print_json(&ratings_value(&ds.ratings));
        }
        Command::Explore { format } => {
            let ds = load_dataset(&conn)?;
            let value = explore_value(&ds.cards, &ds.ratings, &ds.picks);
            match format.trim().to_lowercase().as_str() {
                "json" => print_json(&value),
                "text" | "txt" => print!("{}", explore_text(&value)),
                other => bail!("bad_query: unknown --format `{other}`; expected json|text"),
            }
        }
        Command::Viz { chart, format, out } => {
            let ds = load_dataset(&conn)?;
            let (title, unit, labels, values) =
                chart_data(&ds.cards, &ds.ratings, &ds.picks, &chart)?;
            let rendered = match format.trim().to_lowercase().as_str() {
                "svg" => render_svg(&title, &labels, &values, &unit),
                "ascii" | "text" => render_ascii(&title, &labels, &values, &unit),
                "json" => serde_json::to_string_pretty(
                    &chart_json(&ds.cards, &ds.ratings, &ds.picks, &chart)?,
                )?,
                other => bail!("bad_query: unknown --format `{other}`; expected svg|ascii|json"),
            };
            if let Some(path) = out {
                write_private(&path, &rendered)?;
                print_json(&json!({
                    "object": "viz_written",
                    "chart": chart,
                    "format": format,
                    "out": path.display().to_string(),
                    "bytes": rendered.len(),
                    "sha256": sha256_hex(rendered.as_bytes()),
                }));
            } else {
                print!("{rendered}");
            }
        }
        Command::Recommend {
            pack,
            pool,
            position,
            model,
        } => {
            let ds = load_dataset(&conn)?;
            let draft_model = load_draft_model(&conn, model.as_deref(), &ds.cards, &ds.ratings)?;
            let pack_list = parse_card_list(&pack);
            let pool_list = parse_card_list(&pool);
            let value = recommend(&ds.cards, &draft_model, &pack_list, &pool_list, position)?;
            print_json(&value);
        }
        Command::DraftSim {
            seed,
            seats,
            packs,
            picks_per_pack,
            model,
        } => {
            let ds = load_dataset(&conn)?;
            let draft_model = load_draft_model(&conn, model.as_deref(), &ds.cards, &ds.ratings)?;
            let value = draft_sim(&ds.cards, &draft_model, seed, seats, packs, picks_per_pack)?;
            print_json(&value);
        }
        Command::BuildDeck {
            draft_id,
            pool,
            pool_file,
            model,
            out,
        } => {
            let ds = load_dataset(&conn)?;
            let builder_model = load_builder_model(&conn, model.as_deref(), &ds.cards, &ds.ratings)?;
            let pool_map = resolve_pool(&conn, &draft_id, &pool, &pool_file)?;
            let built = build_deck(&ds.cards, &builder_model, &pool_map)?;
            if let Some(path) = out {
                write_private(&path, &built.text)?;
            }
            print_json(&built.to_json());
        }
        Command::Eval {
            model,
            builder_model,
        } => {
            let ds = load_dataset(&conn)?;
            let draft_model = load_draft_model(&conn, model.as_deref(), &ds.cards, &ds.ratings)?;
            let build_model =
                load_builder_model(&conn, builder_model.as_deref(), &ds.cards, &ds.ratings)?;
            let drafter = evaluate_drafter(&ds.cards, &ds.ratings, &ds.picks, &draft_model);
            let builder = evaluate_builder(&ds.cards, &build_model, &ds.decks);
            print_json(&json!({
                "object": "eval",
                "drafter": drafter,
                "builder": builder,
                "runtime": "rust-inference-only",
                "deterministic": true,
            }));
        }
        Command::TrainDrafter(args) => {
            let ds = load_dataset(&conn)?;
            let opts = DrafterTrainOpts {
                epochs: args.epochs,
                batch_size: args.batch_size,
                train_p: args.train_p,
                emb_dim: args.emb_dim,
                num_encoder_heads: args.num_encoder_heads,
                num_decoder_heads: args.num_decoder_heads,
                pointwise_ffn_width: args.pointwise_ffn_width,
                num_encoder_layers: args.num_encoder_layers,
                num_decoder_layers: args.num_decoder_layers,
                emb_dropout: args.emb_dropout,
                transformer_dropout: args.transformer_dropout,
                lr_warmup: args.lr_warmup,
                emb_margin: args.emb_margin,
                emb_lambda: args.emb_lambda,
                rare_lambda: args.rare_lambda,
                cmc_lambda: args.cmc_lambda,
                seed: args.seed,
            };
            let _ = (&args.expansion_fname, args.verbose);
            let model = train_drafter(&ds.cards, &ds.ratings, &ds.picks, &opts)?;
            let text = serde_json::to_string_pretty(&model)?;
            write_private(&args.model_name, &text)?;
            let sha = sha256_hex(text.as_bytes());
            store_draft_model(&conn, "draft_model", &model)?;
            record_provenance(
                &data_dir,
                &format!("trained:draft_model:{}", args.model_name.display()),
                &sha,
                text.len(),
            )?;
            print_json(&json!({
                "object": "train_drafter",
                "model_name": args.model_name.display().to_string(),
                "weights": model.weights.len(),
                "sha256": sha,
                "bytes": text.len(),
                "metrics": model.metrics,
                "metadata": model.metadata,
                "runtime": "rust-inference-only",
                "offline": true,
            }));
        }
        Command::TrainBuilder(args) => {
            let ds = load_dataset(&conn)?;
            let opts = BuilderTrainOpts {
                epochs: args.epochs,
                batch_size: args.batch_size,
                train_p: args.train_p,
                emb_dim: args.emb_dim.unwrap_or(128),
                dropout: args.dropout,
                lr_warmup: args.lr_warmup,
                cmc_lambda: args.cmc_lambda,
                seed: args.seed,
            };
            let _ = (&args.expansion_fname, &args.draft_model, args.verbose);
            let model = train_builder(&ds.cards, &ds.ratings, &ds.decks, &opts)?;
            let text = serde_json::to_string_pretty(&model)?;
            write_private(&args.model_name, &text)?;
            let sha = sha256_hex(text.as_bytes());
            store_builder_model(&conn, "builder_model", &model)?;
            record_provenance(
                &data_dir,
                &format!("trained:builder_model:{}", args.model_name.display()),
                &sha,
                text.len(),
            )?;
            print_json(&json!({
                "object": "train_builder",
                "model_name": args.model_name.display().to_string(),
                "weights": model.weights.len(),
                "sha256": sha,
                "bytes": text.len(),
                "metrics": model.metrics,
                "metadata": model.metadata,
                "runtime": "rust-inference-only",
                "offline": true,
            }));
        }
        Command::ImportData {
            file,
            kind,
            source,
        } => {
            let raw = read_user_file(&file)?;
            let source = source.unwrap_or_else(|| format!("file:{}", file.display()));
            let summary = import_payload(&conn, &data_dir, &kind, &raw, &source)?;
            print_json(&summary);
        }
        Command::Sources => {
            print_json(&sources_value());
        }
        Command::Stats => {
            print_json(&stats_value(&conn, &data_dir)?);
        }
        Command::Provenance => {
            print_json(&provenance_value(&conn, &data_dir)?);
        }
        Command::Models => {
            print_json(&models_value(&conn)?);
        }
        Command::Export { file } => {
            print_json(&export_snapshot_file(&conn, &file)?);
        }
    }
    Ok(())
}

fn print_json(value: &Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".into())
    );
}

fn write_private(path: &Path, text: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .with_context(|| format!("create dir {}", parent.display()))?;
        }
    }
    fs::write(path, text.as_bytes()).with_context(|| format!("write {}", path.display()))?;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    Ok(())
}

fn read_user_file(path: &Path) -> Result<String> {
    let display = path.to_string_lossy();
    if display.starts_with("http://") || display.starts_with("https://") || display.contains("://") {
        bail!("source_refused: URL sources are refused; provide a user-supplied local CSV/JSON file");
    }
    fs::read_to_string(path).with_context(|| format!("read {}", path.display()))
}

fn parse_card_list(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for segment in text.split(|c| c == ',' || c == ';' || c == '\n' || c == '|') {
        let segment = segment.trim();
        if segment.is_empty() {
            continue;
        }
        if let Some((name, qty)) = segment.rsplit_once(':') {
            if let Ok(count) = qty.trim().parse::<u32>() {
                for _ in 0..count {
                    out.push(name.trim().to_string());
                }
                continue;
            }
        }
        out.push(segment.to_string());
    }
    out
}

fn parse_pool_text(text: &str) -> Result<BTreeMap<String, u32>> {
    let mut out: BTreeMap<String, u32> = BTreeMap::new();
    for segment in text.split(|c| c == ',' || c == ';' || c == '\n') {
        let segment = segment.trim();
        if segment.is_empty() {
            continue;
        }
        let (name, qty) = if let Some((name, qty)) = segment.rsplit_once(':') {
            let q = qty
                .trim()
                .parse::<u32>()
                .map_err(|_| anyhow!("bad_query: invalid quantity in `{segment}`"))?;
            (name.trim().to_string(), q)
        } else if let Some((name, qty)) = segment.rsplit_once('=') {
            let q = qty
                .trim()
                .parse::<u32>()
                .map_err(|_| anyhow!("bad_query: invalid quantity in `{segment}`"))?;
            (name.trim().to_string(), q)
        } else {
            let parts: Vec<&str> = segment.split_whitespace().collect();
            if parts.len() >= 2 {
                let first = parts[0].trim_end_matches('x');
                if let Ok(q) = first.parse::<u32>() {
                    (parts[1..].join(" "), q)
                } else {
                    (segment.to_string(), 1)
                }
            } else {
                (segment.to_string(), 1)
            }
        };
        if name.is_empty() {
            bail!("bad_query: empty card name in pool");
        }
        *out.entry(name).or_insert(0) += qty;
    }
    if out.is_empty() {
        bail!("bad_query: pool has no cards");
    }
    Ok(out)
}

fn resolve_pool(
    conn: &Connection,
    draft_id: &Option<String>,
    pool: &Option<String>,
    pool_file: &Option<PathBuf>,
) -> Result<BTreeMap<String, u32>> {
    if let Some(id) = draft_id {
        let row: Option<(String, String)> = conn
            .query_row(
                "SELECT deck_json, sideboard_json FROM decks WHERE draft_id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((deck_json, sideboard_json)) = row else {
            bail!("not_found: deck/draft `{id}` not found");
        };
        let deck: Vec<CardCount> = serde_json::from_str(&deck_json)?;
        let sideboard: Vec<CardCount> = serde_json::from_str(&sideboard_json)?;
        let mut out: BTreeMap<String, u32> = BTreeMap::new();
        for entry in deck.iter().chain(sideboard.iter()) {
            if !is_basic_name(&canonical_name(&entry.name)) {
                *out.entry(entry.name.clone()).or_insert(0) += entry.count;
            }
        }
        if out.is_empty() {
            bail!("bad_query: draft `{id}` has no non-basic cards");
        }
        return Ok(out);
    }
    if let Some(path) = pool_file {
        let raw = read_user_file(path)?;
        return parse_pool_text(&raw);
    }
    if let Some(text) = pool {
        return parse_pool_text(text);
    }
    bail!("bad_query: one of --draft-id, --pool or --pool-file is required")
}

// ---------------------------------------------------------------------------
// SQLite storage / seeding / provenance
// ---------------------------------------------------------------------------

fn meta_get(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
        .optional()?)
}

fn seed_if_empty(conn: &Connection, data_dir: &Path) -> Result<()> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))?;
    if count > 0 {
        return Ok(());
    }
    let fixture = parse_expansion(FIXTURE_EXPANSION)?;
    upsert_expansion(conn, &fixture, "fixture")?;
    record_provenance(
        data_dir,
        "embedded:fixtures/expansion.json",
        &sha256_hex(FIXTURE_EXPANSION.as_bytes()),
        FIXTURE_EXPANSION.len(),
    )?;

    let draft_rows = parse_draft_csv(FIXTURE_DRAFT_CSV)?;
    let draft_count = draft_rows
        .iter()
        .map(|r| r.draft_id.clone())
        .collect::<BTreeSet<_>>()
        .len();
    let importance_mean = draft_rows.iter().map(|r| r.importance).sum::<f64>()
        / draft_rows.len().max(1) as f64;
    insert_draft_rows(conn, &draft_rows, "embedded:fixtures/draft-data.csv")?;
    insert_dataset_row(
        conn,
        "draft",
        "embedded:fixtures/draft-data.csv",
        &sha256_hex(FIXTURE_DRAFT_CSV.as_bytes()),
        draft_rows.len(),
        &json!({
            "rows": draft_rows.len(),
            "drafts": draft_count,
            "importance_mean": (importance_mean * 1_000_000.0).round() / 1_000_000.0,
        }),
    )?;
    record_provenance(
        data_dir,
        "embedded:fixtures/draft-data.csv",
        &sha256_hex(FIXTURE_DRAFT_CSV.as_bytes()),
        FIXTURE_DRAFT_CSV.len(),
    )?;

    let game = parse_game_csv(FIXTURE_GAME_CSV)?;
    insert_dataset_row(
        conn,
        "game",
        "embedded:fixtures/game-data.csv",
        &sha256_hex(FIXTURE_GAME_CSV.as_bytes()),
        game.rows.len(),
        &game.summary,
    )?;
    record_provenance(
        data_dir,
        "embedded:fixtures/game-data.csv",
        &sha256_hex(FIXTURE_GAME_CSV.as_bytes()),
        FIXTURE_GAME_CSV.len(),
    )?;

    let rating_rows = parse_ratings_csv(FIXTURE_RATINGS_CSV)?;
    insert_ratings(conn, &rating_rows, "fixture-csv")?;
    record_provenance(
        data_dir,
        "embedded:fixtures/ratings.csv",
        &sha256_hex(FIXTURE_RATINGS_CSV.as_bytes()),
        FIXTURE_RATINGS_CSV.len(),
    )?;

    let ds = load_dataset(conn)?;
    let draft_model = default_draft_model(&ds.cards, &ds.ratings);
    store_draft_model(conn, "draft_model", &draft_model)?;
    let draft_json = serde_json::to_string(&draft_model)?;
    record_provenance(
        data_dir,
        "derived:models/draft_model",
        &sha256_hex(draft_json.as_bytes()),
        draft_json.len(),
    )?;
    let builder_model = default_builder_model(&ds.cards, &ds.ratings);
    store_builder_model(conn, "builder_model", &builder_model)?;
    let builder_json = serde_json::to_string(&builder_model)?;
    record_provenance(
        data_dir,
        "derived:models/builder_model",
        &sha256_hex(builder_json.as_bytes()),
        builder_json.len(),
    )?;
    Ok(())
}

fn upsert_expansion(
    conn: &Connection,
    fixture: &ExpansionFixture,
    source: &str,
) -> Result<(usize, usize, usize, usize)> {
    let normalized = normalize_cards(&fixture.cards)?;
    let idx_by_name: BTreeMap<String, i64> = normalized
        .iter()
        .map(|c| (c.name.clone(), c.idx))
        .collect();
    let tx = conn.unchecked_transaction()?;
    for raw in &fixture.cards {
        let name = canonical_name(&raw.name);
        let idx = idx_by_name.get(&name).copied().unwrap_or(0);
        tx.execute(
            "INSERT OR REPLACE INTO cards(name, idx, data_json) VALUES (?1, ?2, ?3)",
            params![name, idx, serde_json::to_string(raw)?],
        )?;
    }
    let mut rating_count = 0usize;
    for rating in &fixture.ratings {
        tx.execute(
            "INSERT OR REPLACE INTO ratings(name, color, gih_wr, alsa, iwd, game_count, source)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                canonical_name(&rating.name),
                rating.color.trim().to_uppercase(),
                rating.gih_wr,
                rating.alsa,
                rating.iwd,
                rating.game_count,
                source
            ],
        )?;
        rating_count += 1;
    }
    let mut pick_count = 0usize;
    for pick in &fixture.picks {
        let offered: Vec<String> = pick.offered.iter().map(|n| canonical_name(n)).collect();
        let pool: Vec<String> = pick.pool.iter().map(|n| canonical_name(n)).collect();
        tx.execute(
            "INSERT OR REPLACE INTO picks(draft_id, pack_number, pick_number, offered_json, picked, pool_json, won, rank, user_win_rate_bucket, date, source, importance)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                pick.draft_id,
                pick.pack_number,
                pick.pick_number,
                serde_json::to_string(&offered)?,
                canonical_name(&pick.picked),
                serde_json::to_string(&pool)?,
                pick.won,
                pick.rank.to_lowercase(),
                pick.user_win_rate_bucket,
                pick.date,
                source,
                pick.importance
            ],
        )?;
        pick_count += 1;
    }
    let mut deck_count = 0usize;
    for deck in &fixture.decks {
        let deck_cards: Vec<CardCount> = deck
            .deck
            .iter()
            .map(|c| CardCount {
                name: canonical_name(&c.name),
                count: c.count,
            })
            .collect();
        let sideboard: Vec<CardCount> = deck
            .sideboard
            .iter()
            .map(|c| CardCount {
                name: canonical_name(&c.name),
                count: c.count,
            })
            .collect();
        tx.execute(
            "INSERT OR REPLACE INTO decks(draft_id, deck_json, sideboard_json, source)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                deck.draft_id,
                serde_json::to_string(&deck_cards)?,
                serde_json::to_string(&sideboard)?,
                source
            ],
        )?;
        deck_count += 1;
    }
    tx.execute(
        "INSERT OR REPLACE INTO meta(key, value) VALUES ('expansion', ?1)",
        params![fixture.expansion],
    )?;
    tx.commit()?;
    Ok((
        fixture.cards.len(),
        rating_count,
        pick_count,
        deck_count,
    ))
}

fn insert_ratings(conn: &Connection, rows: &[Rating], source: &str) -> Result<usize> {
    for rating in rows {
        conn.execute(
            "INSERT OR REPLACE INTO ratings(name, color, gih_wr, alsa, iwd, game_count, source)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                canonical_name(&rating.name),
                rating.color.trim().to_uppercase(),
                rating.gih_wr,
                rating.alsa,
                rating.iwd,
                rating.game_count,
                source
            ],
        )?;
    }
    Ok(rows.len())
}

fn insert_draft_rows(
    conn: &Connection,
    rows: &[core::DraftCsvRow],
    source: &str,
) -> Result<usize> {
    for row in rows {
        conn.execute(
            "INSERT OR REPLACE INTO picks(draft_id, pack_number, pick_number, offered_json, picked, pool_json, won, rank, user_win_rate_bucket, date, source, importance)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                row.draft_id,
                row.pack_number,
                row.pick_number,
                serde_json::to_string(&row.offered)?,
                row.picked,
                serde_json::to_string(&row.pool)?,
                row.won,
                row.rank,
                row.user_win_rate_bucket,
                row.date,
                source,
                row.importance
            ],
        )?;
    }
    Ok(rows.len())
}

fn insert_dataset_row(
    conn: &Connection,
    kind: &str,
    source: &str,
    sha256: &str,
    rows_count: usize,
    summary: &Value,
) -> Result<()> {
    conn.execute(
        "INSERT INTO dataset_rows(kind, source, sha256, rows_count, summary_json)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            kind,
            source,
            sha256,
            rows_count as i64,
            summary.to_string()
        ],
    )?;
    Ok(())
}

fn load_dataset(conn: &Connection) -> Result<Dataset> {
    let expansion = meta_get(conn, "expansion")?.unwrap_or_else(|| "p25".to_string());
    let mut raw_cards: Vec<RawCard> = Vec::new();
    {
        let mut stmt = conn.prepare("SELECT data_json FROM cards ORDER BY idx, name")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        for row in rows {
            let raw: RawCard = serde_json::from_str(&row?)
                .map_err(|e| anyhow!("bad_query: invalid stored card JSON: {e}"))?;
            raw_cards.push(raw);
        }
    }
    let cards = normalize_cards(&raw_cards)?;
    let mut ratings = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT name, color, gih_wr, alsa, iwd, game_count FROM ratings ORDER BY name, color",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(Rating {
                name: r.get(0)?,
                color: r.get(1)?,
                gih_wr: r.get(2)?,
                alsa: r.get(3)?,
                iwd: r.get(4)?,
                game_count: r.get(5)?,
            })
        })?;
        for row in rows {
            ratings.push(row?);
        }
    }
    let mut picks = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT draft_id, pack_number, pick_number, offered_json, picked, pool_json, won, rank, user_win_rate_bucket, date, source, importance
             FROM picks ORDER BY draft_id, pack_number, pick_number",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, f64>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, Option<f64>>(8)?,
                r.get::<_, String>(9)?,
                r.get::<_, String>(10)?,
                r.get::<_, Option<f64>>(11)?,
            ))
        })?;
        for row in rows {
            let (
                draft_id,
                pack_number,
                pick_number,
                offered_json,
                picked,
                pool_json,
                won,
                rank,
                user_win_rate_bucket,
                date,
                source,
                importance,
            ) = row?;
            picks.push(PickRec {
                draft_id,
                pack_number,
                pick_number,
                offered: serde_json::from_str(&offered_json)?,
                picked,
                pool: serde_json::from_str(&pool_json)?,
                won,
                rank,
                user_win_rate_bucket,
                date,
                source,
                importance,
            });
        }
    }
    let mut decks = Vec::new();
    {
        let mut stmt =
            conn.prepare("SELECT draft_id, deck_json, sideboard_json FROM decks ORDER BY draft_id")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        for row in rows {
            let (draft_id, deck_json, sideboard_json) = row?;
            decks.push(DeckRec {
                draft_id,
                deck: serde_json::from_str(&deck_json)?,
                sideboard: serde_json::from_str(&sideboard_json)?,
            });
        }
    }
    Ok(Dataset {
        expansion,
        cards,
        ratings,
        picks,
        decks,
    })
}

fn store_draft_model(conn: &Connection, name: &str, model: &DraftModel) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO models(name, kind, weights_json, metrics_json, metadata_json, trained_at)
         VALUES (?1, 'drafter', ?2, ?3, ?4, datetime('now'))",
        params![
            name,
            serde_json::to_string(model)?,
            serde_json::to_string(&model.metrics)?,
            serde_json::to_string(&model.metadata)?
        ],
    )?;
    Ok(())
}

fn store_builder_model(conn: &Connection, name: &str, model: &BuilderModel) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO models(name, kind, weights_json, metrics_json, metadata_json, trained_at)
         VALUES (?1, 'builder', ?2, ?3, ?4, datetime('now'))",
        params![
            name,
            serde_json::to_string(model)?,
            serde_json::to_string(&model.metrics)?,
            serde_json::to_string(&model.metadata)?
        ],
    )?;
    Ok(())
}

fn load_draft_model(
    conn: &Connection,
    path: Option<&Path>,
    cards: &[CardRec],
    ratings: &[Rating],
) -> Result<DraftModel> {
    if let Some(path) = path {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("not_found: read model {}", path.display()))?;
        let model: DraftModel = serde_json::from_str(&raw)
            .map_err(|e| anyhow!("bad_query: invalid draft model JSON: {e}"))?;
        if model.schema != core::DRAFT_MODEL_SCHEMA || model.kind != "drafter" {
            bail!("bad_query: model file is not a drafter model");
        }
        return Ok(model);
    }
    let row: Option<String> = conn
        .query_row(
            "SELECT weights_json FROM models WHERE name = 'draft_model'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    match row {
        Some(text) => {
            let model: DraftModel = serde_json::from_str(&text)
                .map_err(|e| anyhow!("bad_query: invalid stored draft model: {e}"))?;
            Ok(model)
        }
        None => Ok(default_draft_model(cards, ratings)),
    }
}

fn load_builder_model(
    conn: &Connection,
    path: Option<&Path>,
    cards: &[CardRec],
    ratings: &[Rating],
) -> Result<BuilderModel> {
    if let Some(path) = path {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("not_found: read model {}", path.display()))?;
        let model: BuilderModel = serde_json::from_str(&raw)
            .map_err(|e| anyhow!("bad_query: invalid builder model JSON: {e}"))?;
        if model.schema != core::BUILDER_MODEL_SCHEMA || model.kind != "builder" {
            bail!("bad_query: model file is not a builder model");
        }
        return Ok(model);
    }
    let row: Option<String> = conn
        .query_row(
            "SELECT weights_json FROM models WHERE name = 'builder_model'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    match row {
        Some(text) => {
            let model: BuilderModel = serde_json::from_str(&text)
                .map_err(|e| anyhow!("bad_query: invalid stored builder model: {e}"))?;
            Ok(model)
        }
        None => Ok(default_builder_model(cards, ratings)),
    }
}

fn import_payload(
    conn: &Connection,
    data_dir: &Path,
    requested_kind: &str,
    raw: &str,
    source: &str,
) -> Result<Value> {
    ensure_permitted_source(source, raw)?;
    let detected = detect_import_kind(raw);
    let kind = if requested_kind.trim().is_empty() || requested_kind.eq_ignore_ascii_case("auto") {
        detected.to_string()
    } else {
        requested_kind.trim().to_ascii_lowercase()
    };
    if kind == "unknown" {
        bail!("bad_query: could not detect import kind; expected expansion|draft|game|ratings");
    }
    if !["expansion", "draft", "game", "ratings"].contains(&kind.as_str()) {
        bail!("bad_query: unknown import kind `{kind}`; expected expansion|draft|game|ratings");
    }
    let sha = sha256_hex(raw.as_bytes());
    let bytes = raw.len();
    let (summary, row_count) = match kind.as_str() {
        "expansion" => {
            let fixture = parse_expansion(raw)?;
            let (cards, ratings, picks, decks) = upsert_expansion(conn, &fixture, source)?;
            (
                json!({
                    "object": "import",
                    "kind": "expansion",
                    "expansion": fixture.expansion,
                    "cards": cards,
                    "ratings": ratings,
                    "picks": picks,
                    "decks": decks,
                    "sha256": sha,
                    "source": source,
                }),
                cards + ratings + picks + decks,
            )
        }
        "draft" => {
            let rows = parse_draft_csv(raw)?;
            let n = insert_draft_rows(conn, &rows, source)?;
            let drafts = rows
                .iter()
                .map(|r| r.draft_id.clone())
                .collect::<BTreeSet<_>>()
                .len();
            let mean = rows.iter().map(|r| r.importance).sum::<f64>()
                / rows.len().max(1) as f64;
            let summary = json!({
                "rows": rows.len(),
                "drafts": drafts,
                "importance_mean": (mean * 1_000_000.0).round() / 1_000_000.0,
            });
            insert_dataset_row(conn, "draft", source, &sha, n, &summary)?;
            (
                json!({
                    "object": "import",
                    "kind": "draft",
                    "rows": n,
                    "drafts": drafts,
                    "importance_mean": summary["importance_mean"],
                    "sha256": sha,
                    "source": source,
                }),
                n,
            )
        }
        "game" => {
            let game = parse_game_csv(raw)?;
            let n = game.rows.len();
            insert_dataset_row(conn, "game", source, &sha, n, &game.summary)?;
            (
                json!({
                    "object": "import",
                    "kind": "game",
                    "rows": n,
                    "summary": game.summary,
                    "sha256": sha,
                    "source": source,
                }),
                n,
            )
        }
        "ratings" => {
            let rows = parse_ratings_csv(raw)?;
            let n = insert_ratings(conn, &rows, source)?;
            (
                json!({
                    "object": "import",
                    "kind": "ratings",
                    "rows": n,
                    "sha256": sha,
                    "source": source,
                }),
                n,
            )
        }
        _ => unreachable!(),
    };
    record_provenance(data_dir, source, &sha, bytes)?;
    conn.execute(
        "INSERT INTO imports(kind, source, sha256, bytes, rows, summary_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            kind,
            source,
            sha,
            bytes as i64,
            row_count as i64,
            summary.to_string()
        ],
    )?;
    Ok(summary)
}

fn dataset_snapshot(conn: &Connection) -> Result<Value> {
    let ds = load_dataset(conn)?;
    let models = models_value(conn)?;
    Ok(json!({
        "object": "export",
        "schema": "port-p25-mtg-ryansaxe.export.v1",
        "expansion": ds.expansion,
        "cards": ds.cards,
        "ratings": ds.ratings,
        "picks": ds.picks,
        "decks": ds.decks,
        "models": models["models"],
        "attribution": ATTRIBUTION,
    }))
}

fn export_snapshot_file(conn: &Connection, path: &Path) -> Result<Value> {
    let snapshot = dataset_snapshot(conn)?;
    let text = serde_json::to_string_pretty(&snapshot)?;
    write_private(path, &text)?;
    let cards = snapshot["cards"].as_array().map(|a| a.len()).unwrap_or(0);
    let ratings = snapshot["ratings"].as_array().map(|a| a.len()).unwrap_or(0);
    let picks = snapshot["picks"].as_array().map(|a| a.len()).unwrap_or(0);
    let decks = snapshot["decks"].as_array().map(|a| a.len()).unwrap_or(0);
    let models = snapshot["models"].as_array().map(|a| a.len()).unwrap_or(0);
    Ok(json!({
        "object": "export",
        "file": path.display().to_string(),
        "bytes": text.len(),
        "sha256": sha256_hex(text.as_bytes()),
        "exported": {
            "cards": cards,
            "ratings": ratings,
            "picks": picks,
            "decks": decks,
            "models": models,
        }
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

fn provenance_value(conn: &Connection, data_dir: &Path) -> Result<Value> {
    let records = read_provenance(data_dir);
    let imports: i64 = conn.query_row("SELECT COUNT(*) FROM imports", [], |r| r.get(0))?;
    Ok(json!({
        "object": "provenance",
        "embedded_fixture": "embedded:fixtures/expansion.json",
        "embedded_fixture_sha256": sha256_hex(FIXTURE_EXPANSION.as_bytes()),
        "fixtures": {
            "expansion.json": sha256_hex(FIXTURE_EXPANSION.as_bytes()),
            "draft-data.csv": sha256_hex(FIXTURE_DRAFT_CSV.as_bytes()),
            "game-data.csv": sha256_hex(FIXTURE_GAME_CSV.as_bytes()),
            "ratings.csv": sha256_hex(FIXTURE_RATINGS_CSV.as_bytes()),
        },
        "attribution": ATTRIBUTION,
        "notice": NOTICE_TEXT,
        "records": records,
        "imports": imports,
        "network": false,
    }))
}

fn stats_value(conn: &Connection, data_dir: &Path) -> Result<Value> {
    let count = |sql: &str| -> Result<i64> { Ok(conn.query_row(sql, [], |r| r.get(0))?) };
    let ds = load_dataset(conn)?;
    let features = build_features(&ds.cards, &ds.ratings, &ds.expansion);
    let prov = provenance_value(conn, data_dir)?;
    Ok(json!({
        "object": "stats",
        "expansion": ds.expansion,
        "cards": count("SELECT COUNT(*) FROM cards")?,
        "ratings": count("SELECT COUNT(*) FROM ratings")?,
        "picks": count("SELECT COUNT(*) FROM picks")?,
        "decks": count("SELECT COUNT(*) FROM decks")?,
        "models": count("SELECT COUNT(*) FROM models")?,
        "imports": count("SELECT COUNT(*) FROM imports")?,
        "dataset_rows": count("SELECT COUNT(*) FROM dataset_rows")?,
        "feature_dim": features.columns.len(),
        "provenance_records": prov["records"].as_array().map(|a| a.len()).unwrap_or(0),
        "fixture_sha256": sha256_hex(FIXTURE_EXPANSION.as_bytes()),
        "sources": SOURCE_PERMISSIONS.len(),
        "disabled_sources": 2,
        "scraping": "refused",
        "python_runtime": false,
        "offline": true,
    }))
}

fn cards_value(cards: &[CardRec]) -> Value {
    let list: Vec<Value> = cards
        .iter()
        .map(|c| {
            json!({
                "name": c.name,
                "idx": c.idx,
                "mana_cost": c.mana_cost,
                "cmc": c.cmc,
                "colors": c.colors,
                "type_line": c.type_line,
                "rarity": c.rarity,
                "keywords": c.keywords,
                "power": c.power,
                "toughness": c.toughness,
                "layout": c.layout,
                "basic_land_search": c.basic_land_search,
                "flip": c.flip,
                "splash_colors": c.splash_colors,
                "produced_mana": c.produced_mana,
            })
        })
        .collect();
    json!({"object": "cards", "total": list.len(), "cards": list})
}

fn ratings_value(ratings: &[Rating]) -> Value {
    let list: Vec<Value> = ratings
        .iter()
        .map(|r| {
            json!({
                "name": canonical_name(&r.name),
                "color": r.color.to_uppercase(),
                "gih_wr": r.gih_wr,
                "alsa": r.alsa,
                "iwd": r.iwd,
                "game_count": r.game_count,
            })
        })
        .collect();
    json!({"object": "ratings", "total": list.len(), "ratings": list})
}

fn models_value(conn: &Connection) -> Result<Value> {
    let mut models = Vec::new();
    let mut stmt = conn.prepare(
        "SELECT name, kind, weights_json, metrics_json, metadata_json, trained_at FROM models ORDER BY name",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
        ))
    })?;
    for row in rows {
        let (name, kind, weights_json, metrics_json, metadata_json, trained_at) = row?;
        let parsed: Value = serde_json::from_str(&weights_json).unwrap_or(Value::Null);
        let weights_count = parsed
            .get("weights")
            .and_then(|w| w.as_object())
            .map(|o| o.len())
            .unwrap_or(0);
        let metrics: Value = serde_json::from_str(&metrics_json).unwrap_or(Value::Null);
        let metadata: Value = serde_json::from_str(&metadata_json).unwrap_or(Value::Null);
        models.push(json!({
            "name": name,
            "kind": kind,
            "weights_count": weights_count,
            "metrics": metrics,
            "metadata": metadata,
            "trained_at": trained_at,
        }));
    }
    Ok(json!({"object": "models", "total": models.len(), "models": models}))
}

fn explore_text(value: &Value) -> String {
    let mut out = String::new();
    out.push_str("mtg-ryansaxe exploration (permitted corpus only; no scraping)\n");
    let ratings = value["ratings"].as_array().cloned().unwrap_or_default();
    out.push_str(&format!("Ratings: {}\n", ratings.len()));
    for row in ratings.iter().take(8) {
        out.push_str(&format!(
            "  {:.4} GIH WR  alsa {:.2}  iwd {:+.4}  {} ({} games)\n",
            row["gih_wr"].as_f64().unwrap_or(0.0),
            row["alsa"].as_f64().unwrap_or(0.0),
            row["iwd"].as_f64().unwrap_or(0.0),
            row["name"].as_str().unwrap_or(""),
            row["game_count"].as_i64().unwrap_or(0)
        ));
    }
    out.push_str("Colors:\n");
    for row in value["colors"].as_array().cloned().unwrap_or_default() {
        out.push_str(&format!(
            "  {} avg_gih_wr {:.4} cards {}\n",
            row["color"].as_str().unwrap_or(""),
            row["avg_gih_wr"].as_f64().unwrap_or(0.0),
            row["card_count"].as_i64().unwrap_or(0)
        ));
    }
    let draft = &value["draft"];
    out.push_str(&format!(
        "Draft picks: {} across {} drafts; importance mean {:.5}\n",
        draft["pick_count"].as_i64().unwrap_or(0),
        draft["draft_count"].as_i64().unwrap_or(0),
        draft["importance_mean"].as_f64().unwrap_or(0.0)
    ));
    if let Some(top) = draft["importance_top"].as_array() {
        out.push_str("Top importance picks:\n");
        for row in top.iter().take(5) {
            out.push_str(&format!(
                "  {} P{}P{} {} {} importance {:.5}\n",
                row["draft_id"].as_str().unwrap_or(""),
                row["pack_number"].as_i64().unwrap_or(0) + 1,
                row["pick_number"].as_i64().unwrap_or(0) + 1,
                row["picked"].as_str().unwrap_or(""),
                row["rank"].as_str().unwrap_or(""),
                row["importance"].as_f64().unwrap_or(0.0)
            ));
        }
    }
    out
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

fn anyhow_to_api(err: &anyhow::Error) -> ApiError {
    let msg = format!("{err:#}");
    if msg.contains("source_refused") {
        api_err(StatusCode::BAD_REQUEST, "source_refused", &msg)
    } else if msg.contains("not_found") {
        api_err(StatusCode::NOT_FOUND, "not_found", &msg)
    } else if msg.contains("bad_query") {
        api_err(StatusCode::BAD_REQUEST, "bad_query", &msg)
    } else if msg.contains("bad_request") {
        api_err(StatusCode::BAD_REQUEST, "bad_request", &msg)
    } else {
        api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &msg)
    }
}

fn anyhow_response(err: anyhow::Error) -> Response {
    let (status, Json(value)) = anyhow_to_api(&err);
    (status, Json(value)).into_response()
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
        .route("/api/sources", get(http_sources))
        .route("/api/features", get(http_features))
        .route("/api/cards", get(http_cards))
        .route("/api/ratings", get(http_ratings))
        .route("/api/explore", get(http_explore))
        .route("/api/viz", get(http_viz))
        .route("/api/models", get(http_models))
        .route("/api/export", get(http_export))
        .route("/api/sample/draft-data", get(http_sample_draft_data))
        .route("/api/sample/expansion", get(http_sample_expansion))
        .route("/api/recommend", post(http_recommend))
        .route("/api/draft-sim", post(http_draft_sim))
        .route("/api/build-deck", post(http_build_deck))
        .route("/api/eval", post(http_eval))
        .route("/api/import", post(http_import))
        .route("/api/train-drafter", post(http_train_drafter))
        .route("/api/train-builder", post(http_train_builder))
        .route("/api/preprocess", post(http_preprocess))
        .route("/", get(http_ui))
        .route("/{*path}", any(http_asset))
        .fallback(http_fallback)
        .with_state(state)
}

async fn http_healthz(State(state): State<AppState>) -> Json<Value> {
    let conn = state.db.lock().unwrap();
    let count = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0);
    let expansion = meta_get(&conn, "expansion")
        .ok()
        .flatten()
        .unwrap_or_else(|| "p25".to_string());
    Json(health_payload(
        PORT_ID,
        json!({
            "expansion": expansion,
            "cards": count("SELECT COUNT(*) FROM cards"),
            "ratings": count("SELECT COUNT(*) FROM ratings"),
            "picks": count("SELECT COUNT(*) FROM picks"),
            "decks": count("SELECT COUNT(*) FROM decks"),
            "models": count("SELECT COUNT(*) FROM models"),
            "imports": count("SELECT COUNT(*) FROM imports"),
            "routes": ROUTE_COUNT,
            "ui_assets": port_ui::asset_count() + CrateAssets::iter().count(),
            "fixture_sha256": sha256_hex(FIXTURE_EXPANSION.as_bytes()),
            "scraping": "disabled",
            "offline": true,
            "python_runtime": false,
            "runtime_kind": "rust-inference-only",
        }),
    ))
}

async fn http_provenance(State(state): State<AppState>) -> Response {
    let conn = state.db.lock().unwrap();
    match provenance_value(&conn, &state.data_dir) {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => anyhow_response(e),
    }
}

async fn http_stats(State(state): State<AppState>) -> Response {
    let conn = state.db.lock().unwrap();
    match stats_value(&conn, &state.data_dir) {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => anyhow_response(e),
    }
}

async fn http_sources() -> Json<Value> {
    Json(sources_value())
}

async fn http_features(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let result = (|| -> Result<Response> {
        let conn = state.db.lock().unwrap();
        let ds = load_dataset(&conn)?;
        let features = build_features(&ds.cards, &ds.ratings, &ds.expansion);
        let fmt = q
            .get("format")
            .map(|s| s.trim().to_lowercase())
            .unwrap_or_else(|| "json".to_string());
        match fmt.as_str() {
            "json" => Ok(json_status(StatusCode::OK, features.to_json())),
            "csv" => Ok(bytes_response(
                "text/csv; charset=utf-8",
                features.to_csv()?.into_bytes(),
            )),
            other => bail!("bad_query: unknown format `{other}`; expected json|csv"),
        }
    })();
    match result {
        Ok(r) => r,
        Err(e) => anyhow_response(e),
    }
}

async fn http_cards(State(state): State<AppState>) -> Response {
    let result = (|| -> Result<Value> {
        let conn = state.db.lock().unwrap();
        let ds = load_dataset(&conn)?;
        Ok(cards_value(&ds.cards))
    })();
    match result {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => anyhow_response(e),
    }
}

async fn http_ratings(State(state): State<AppState>) -> Response {
    let result = (|| -> Result<Value> {
        let conn = state.db.lock().unwrap();
        let ds = load_dataset(&conn)?;
        Ok(ratings_value(&ds.ratings))
    })();
    match result {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => anyhow_response(e),
    }
}

async fn http_explore(State(state): State<AppState>) -> Response {
    let result = (|| -> Result<Value> {
        let conn = state.db.lock().unwrap();
        let ds = load_dataset(&conn)?;
        Ok(explore_value(&ds.cards, &ds.ratings, &ds.picks))
    })();
    match result {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => anyhow_response(e),
    }
}

async fn http_viz(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let result = (|| -> Result<Response> {
        let conn = state.db.lock().unwrap();
        let ds = load_dataset(&conn)?;
        let chart = q.get("chart").map(String::as_str).unwrap_or("colors");
        let fmt = q
            .get("format")
            .map(|s| s.trim().to_lowercase())
            .unwrap_or_else(|| "svg".to_string());
        match fmt.as_str() {
            "json" => Ok(json_status(
                StatusCode::OK,
                chart_json(&ds.cards, &ds.ratings, &ds.picks, chart)?,
            )),
            "svg" => {
                let (title, unit, labels, values) =
                    chart_data(&ds.cards, &ds.ratings, &ds.picks, chart)?;
                Ok(bytes_response(
                    "image/svg+xml",
                    render_svg(&title, &labels, &values, &unit).into_bytes(),
                ))
            }
            "ascii" | "text" => {
                let (title, unit, labels, values) =
                    chart_data(&ds.cards, &ds.ratings, &ds.picks, chart)?;
                Ok(bytes_response(
                    "text/plain; charset=utf-8",
                    render_ascii(&title, &labels, &values, &unit).into_bytes(),
                ))
            }
            other => bail!("bad_query: unknown format `{other}`; expected svg|ascii|json"),
        }
    })();
    match result {
        Ok(r) => r,
        Err(e) => anyhow_response(e),
    }
}

async fn http_models(State(state): State<AppState>) -> Response {
    let result = (|| -> Result<Value> {
        let conn = state.db.lock().unwrap();
        models_value(&conn)
    })();
    match result {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => anyhow_response(e),
    }
}

async fn http_export(State(state): State<AppState>) -> Response {
    let result = (|| -> Result<Value> {
        let conn = state.db.lock().unwrap();
        dataset_snapshot(&conn)
    })();
    match result {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => anyhow_response(e),
    }
}

async fn http_sample_draft_data() -> Response {
    bytes_response(
        "text/csv; charset=utf-8",
        FIXTURE_DRAFT_CSV.as_bytes().to_vec(),
    )
}

async fn http_sample_expansion() -> Response {
    bytes_response(
        "application/json; charset=utf-8",
        FIXTURE_EXPANSION.as_bytes().to_vec(),
    )
}

fn body_list(body: &Value, key: &str) -> std::result::Result<Vec<String>, ApiError> {
    match body.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::String(s)) => Ok(parse_card_list(s)),
        Some(Value::Array(items)) => {
            let mut out = Vec::new();
            for item in items {
                match item {
                    Value::String(s) => out.push(s.clone()),
                    _ => {
                        return Err(api_err(
                            StatusCode::BAD_REQUEST,
                            "bad_request",
                            &format!("`{key}` array items must be strings"),
                        ))
                    }
                }
            }
            Ok(out)
        }
        Some(_) => Err(api_err(
            StatusCode::BAD_REQUEST,
            "bad_request",
            &format!("`{key}` must be a string or array of strings"),
        )),
    }
}

fn body_pool(body: &Value) -> std::result::Result<BTreeMap<String, u32>, ApiError> {
    match body.get("pool") {
        Some(Value::String(s)) => parse_pool_text(s).map_err(|e| {
            api_err(
                StatusCode::BAD_REQUEST,
                "bad_query",
                &format!("{e:#}"),
            )
        }),
        Some(Value::Array(items)) => {
            let mut map: BTreeMap<String, u32> = BTreeMap::new();
            for item in items {
                match item {
                    Value::String(s) => {
                        let parsed = parse_pool_text(s).map_err(|e| {
                            api_err(StatusCode::BAD_REQUEST, "bad_query", &format!("{e:#}"))
                        })?;
                        for (k, v) in parsed {
                            *map.entry(k).or_insert(0) += v;
                        }
                    }
                    Value::Object(obj) => {
                        let name = obj
                            .get("name")
                            .and_then(|v| v.as_str())
                            .ok_or_else(|| {
                                api_err(
                                    StatusCode::BAD_REQUEST,
                                    "bad_request",
                                    "pool object item needs `name`",
                                )
                            })?;
                        let count = obj
                            .get("count")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(1) as u32;
                        *map.entry(name.to_string()).or_insert(0) += count;
                    }
                    _ => {
                        return Err(api_err(
                            StatusCode::BAD_REQUEST,
                            "bad_request",
                            "pool array items must be strings or {name,count} objects",
                        ))
                    }
                }
            }
            if map.is_empty() {
                return Err(api_err(
                    StatusCode::BAD_REQUEST,
                    "bad_query",
                    "pool has no cards",
                ));
            }
            Ok(map)
        }
        Some(Value::Object(obj)) => {
            let mut map = BTreeMap::new();
            for (name, value) in obj {
                let count = value.as_u64().ok_or_else(|| {
                    api_err(
                        StatusCode::BAD_REQUEST,
                        "bad_request",
                        "pool object values must be non-negative integers",
                    )
                })? as u32;
                *map.entry(name.clone()).or_insert(0) += count;
            }
            if map.is_empty() {
                return Err(api_err(
                    StatusCode::BAD_REQUEST,
                    "bad_query",
                    "pool has no cards",
                ));
            }
            Ok(map)
        }
        None => Err(api_err(
            StatusCode::BAD_REQUEST,
            "bad_request",
            "`pool` is required",
        )),
        Some(_) => Err(api_err(
            StatusCode::BAD_REQUEST,
            "bad_request",
            "`pool` must be a string, array or object",
        )),
    }
}

fn body_usize(body: &Value, key: &str, default: usize) -> std::result::Result<usize, ApiError> {
    match body.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v.as_u64().map(|n| n as usize).ok_or_else(|| {
            api_err(
                StatusCode::BAD_REQUEST,
                "bad_request",
                &format!("`{key}` must be a non-negative integer"),
            )
        }),
    }
}

fn body_u64(body: &Value, key: &str, default: u64) -> std::result::Result<u64, ApiError> {
    match body.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v.as_u64().ok_or_else(|| {
            api_err(
                StatusCode::BAD_REQUEST,
                "bad_request",
                &format!("`{key}` must be a non-negative integer"),
            )
        }),
    }
}

fn body_f64(body: &Value, key: &str, default: f64) -> std::result::Result<f64, ApiError> {
    match body.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v.as_f64().filter(|f| f.is_finite()).ok_or_else(|| {
            api_err(
                StatusCode::BAD_REQUEST,
                "bad_request",
                &format!("`{key}` must be a finite number"),
            )
        }),
    }
}

fn parse_json_body(
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> std::result::Result<Value, ApiError> {
    match body {
        Ok(Json(v)) if v.is_object() => Ok(v),
        Ok(_) => Err(api_err(
            StatusCode::BAD_REQUEST,
            "bad_request",
            "request body must be a JSON object",
        )),
        Err(e) => Err(api_err(
            StatusCode::BAD_REQUEST,
            "bad_request",
            &format!("invalid JSON body: {e}"),
        )),
    }
}

async fn http_recommend(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = parse_json_body(body)?;
        if body.get("pack").is_none() {
            return Err(api_err(
                StatusCode::BAD_REQUEST,
                "bad_request",
                "`pack` is required",
            ));
        }
        let pack = body_list(&body, "pack")?;
        let pool = body_list(&body, "pool")?;
        let position = body_usize(&body, "position", 0)?;
        let conn = state.db.lock().unwrap();
        let ds = load_dataset(&conn).map_err(|e| anyhow_to_api(&e))?;
        let model = load_draft_model(&conn, None, &ds.cards, &ds.ratings)
            .map_err(|e| anyhow_to_api(&e))?;
        recommend(&ds.cards, &model, &pack, &pool, position).map_err(|e| anyhow_to_api(&e))
    })();
    api_response(result)
}

async fn http_draft_sim(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = parse_json_body(body)?;
        let seed = body_u64(&body, "seed", 42)?;
        let seats = body_usize(&body, "seats", 8)?;
        let packs = body_usize(&body, "packs", 3)?;
        let picks_per_pack = body_usize(&body, "picks_per_pack", 14)?;
        let conn = state.db.lock().unwrap();
        let ds = load_dataset(&conn).map_err(|e| anyhow_to_api(&e))?;
        let model = load_draft_model(&conn, None, &ds.cards, &ds.ratings)
            .map_err(|e| anyhow_to_api(&e))?;
        draft_sim(&ds.cards, &model, seed, seats, packs, picks_per_pack)
            .map_err(|e| anyhow_to_api(&e))
    })();
    api_response(result)
}

async fn http_build_deck(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = parse_json_body(body)?;
        let conn = state.db.lock().unwrap();
        let ds = load_dataset(&conn).map_err(|e| anyhow_to_api(&e))?;
        let model = load_builder_model(&conn, None, &ds.cards, &ds.ratings)
            .map_err(|e| anyhow_to_api(&e))?;
        let pool = if let Some(draft_id) = body.get("draft_id").and_then(|v| v.as_str()) {
            resolve_pool(&conn, &Some(draft_id.to_string()), &None, &None)
                .map_err(|e| anyhow_to_api(&e))?
        } else {
            body_pool(&body)?
        };
        let built = build_deck(&ds.cards, &model, &pool).map_err(|e| anyhow_to_api(&e))?;
        Ok(built.to_json())
    })();
    api_response(result)
}

async fn http_eval(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let _ = parse_json_body(body)?;
        let conn = state.db.lock().unwrap();
        let ds = load_dataset(&conn).map_err(|e| anyhow_to_api(&e))?;
        let draft_model = load_draft_model(&conn, None, &ds.cards, &ds.ratings)
            .map_err(|e| anyhow_to_api(&e))?;
        let builder_model = load_builder_model(&conn, None, &ds.cards, &ds.ratings)
            .map_err(|e| anyhow_to_api(&e))?;
        Ok(json!({
            "object": "eval",
            "drafter": evaluate_drafter(&ds.cards, &ds.ratings, &ds.picks, &draft_model),
            "builder": evaluate_builder(&ds.cards, &builder_model, &ds.decks),
            "runtime": "rust-inference-only",
            "deterministic": true,
        }))
    })();
    api_response(result)
}

async fn http_import(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = parse_json_body(body)?;
        let content = body
            .get("content")
            .or_else(|| body.get("payload"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                api_err(
                    StatusCode::BAD_REQUEST,
                    "bad_request",
                    "`content` (CSV/JSON string) is required",
                )
            })?;
        let kind = body
            .get("kind")
            .and_then(|v| v.as_str())
            .unwrap_or("auto");
        let source = body
            .get("source")
            .and_then(|v| v.as_str())
            .unwrap_or("api:import");
        let conn = state.db.lock().unwrap();
        import_payload(&conn, &state.data_dir, kind, content, source)
            .map_err(|e| anyhow_to_api(&e))
    })();
    api_response(result)
}

async fn http_train_drafter(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = parse_json_body(body)?;
        let opts = DrafterTrainOpts {
            epochs: body_usize(&body, "epochs", 1)?,
            batch_size: body_usize(&body, "batch_size", 32)?,
            train_p: body_f64(&body, "train_p", 1.0)?,
            emb_dim: body_usize(&body, "emb_dim", 128)?,
            num_encoder_heads: body_usize(&body, "num_encoder_heads", 8)?,
            num_decoder_heads: body_usize(&body, "num_decoder_heads", 8)?,
            pointwise_ffn_width: body_usize(&body, "pointwise_ffn_width", 512)?,
            num_encoder_layers: body_usize(&body, "num_encoder_layers", 2)?,
            num_decoder_layers: body_usize(&body, "num_decoder_layers", 2)?,
            emb_dropout: body_f64(&body, "emb_dropout", 0.0)?,
            transformer_dropout: body_f64(&body, "transformer_dropout", 0.1)?,
            lr_warmup: body_f64(&body, "lr_warmup", 2000.0)?,
            emb_margin: body_f64(&body, "emb_margin", 1.0)?,
            emb_lambda: body_f64(&body, "emb_lambda", 0.5)?,
            rare_lambda: body_f64(&body, "rare_lambda", 10.0)?,
            cmc_lambda: body_f64(&body, "cmc_lambda", 0.1)?,
            seed: body_u64(&body, "seed", 42)?,
        };
        let conn = state.db.lock().unwrap();
        let ds = load_dataset(&conn).map_err(|e| anyhow_to_api(&e))?;
        let model = train_drafter(&ds.cards, &ds.ratings, &ds.picks, &opts)
            .map_err(|e| anyhow_to_api(&e))?;
        let text = serde_json::to_string_pretty(&model)
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let sha = sha256_hex(text.as_bytes());
        store_draft_model(&conn, "draft_model", &model).map_err(|e| anyhow_to_api(&e))?;
        record_provenance(&state.data_dir, "api:trained_draft_model", &sha, text.len())
            .map_err(|e| anyhow_to_api(&e))?;
        Ok(json!({
            "object": "train_drafter",
            "weights": model.weights.len(),
            "sha256": sha,
            "bytes": text.len(),
            "metrics": model.metrics,
            "metadata": model.metadata,
            "runtime": "rust-inference-only",
            "offline": true,
        }))
    })();
    api_response(result)
}

async fn http_train_builder(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = parse_json_body(body)?;
        let opts = BuilderTrainOpts {
            epochs: body_usize(&body, "epochs", 1)?,
            batch_size: body_usize(&body, "batch_size", 32)?,
            train_p: body_f64(&body, "train_p", 1.0)?,
            emb_dim: body_usize(&body, "emb_dim", 128)?,
            dropout: body_f64(&body, "dropout", 0.2)?,
            lr_warmup: body_f64(&body, "lr_warmup", 4000.0)?,
            cmc_lambda: body_f64(&body, "cmc_lambda", 0.1)?,
            seed: body_u64(&body, "seed", 42)?,
        };
        let conn = state.db.lock().unwrap();
        let ds = load_dataset(&conn).map_err(|e| anyhow_to_api(&e))?;
        let model = train_builder(&ds.cards, &ds.ratings, &ds.decks, &opts)
            .map_err(|e| anyhow_to_api(&e))?;
        let text = serde_json::to_string_pretty(&model)
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &e.to_string()))?;
        let sha = sha256_hex(text.as_bytes());
        store_builder_model(&conn, "builder_model", &model).map_err(|e| anyhow_to_api(&e))?;
        record_provenance(&state.data_dir, "api:trained_builder_model", &sha, text.len())
            .map_err(|e| anyhow_to_api(&e))?;
        Ok(json!({
            "object": "train_builder",
            "weights": model.weights.len(),
            "sha256": sha,
            "bytes": text.len(),
            "metrics": model.metrics,
            "metadata": model.metadata,
            "runtime": "rust-inference-only",
            "offline": true,
        }))
    })();
    api_response(result)
}

async fn http_preprocess(
    State(state): State<AppState>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Response {
    let result = (|| -> ApiResult {
        let body = parse_json_body(body)?;
        let conn = state.db.lock().unwrap();
        let mut draft_imported = false;
        let mut game_imported = false;
        if let Some(draft) = body.get("draft_data").and_then(|v| v.as_str()) {
            import_payload(&conn, &state.data_dir, "draft", draft, "api:preprocess:draft")
                .map_err(|e| anyhow_to_api(&e))?;
            draft_imported = true;
        }
        if let Some(game) = body.get("game_data").and_then(|v| v.as_str()) {
            import_payload(&conn, &state.data_dir, "game", game, "api:preprocess:game")
                .map_err(|e| anyhow_to_api(&e))?;
            game_imported = true;
        }
        let ds = load_dataset(&conn).map_err(|e| anyhow_to_api(&e))?;
        let features = build_features(&ds.cards, &ds.ratings, &ds.expansion);
        Ok(json!({
            "object": "preprocess",
            "expansion": ds.expansion,
            "cards": ds.cards.len(),
            "picks": ds.picks.len(),
            "decks": ds.decks.len(),
            "feature_dim": features.columns.len(),
            "feature_rows": features.rows.len(),
            "columns": features.columns,
            "draft_data_imported": draft_imported,
            "game_data_imported": game_imported,
            "runtime": "rust-single-binary",
        }))
    })();
    api_response(result)
}

async fn http_ui() -> Response {
    ui_response("/")
}

async fn http_asset(axum::extract::Path(path): axum::extract::Path<String>) -> Response {
    ui_response(&path)
}

async fn http_fallback() -> Response {
    json_status(
        StatusCode::NOT_FOUND,
        error_json(404, "not_found", "no route matches this request"),
    )
}

// Re-export a few helpers so tests can use them without duplicating main logic.
#[allow(dead_code)]
fn _unused_helpers_for_tests(
    _conn: &Connection,
    _data_dir: &Path,
    _features: &FeatureSet,
    _a: [usize; 5],
) {
    let _ = allocate_basics(&[1.0, 0.0, 0.0, 0.0, 0.0], 1);
    let _ = check_source_permission("fixture");
    let _ = generate_pack;
    let _ = importance_weight;
    let _ = source_list();
}
