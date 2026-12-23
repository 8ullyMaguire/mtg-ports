//! P05 — clean-room EDHREC-shaped commander statistics port.
//!
//! EDHREC is a closed site with no official API. This binary never scrapes,
//! fetches or ingests EDHREC. It computes its own deterministic statistics from
//! the embedded synthetic sample corpus or a user-supplied/permitted corpus
//! import, and serves an EDHREC-shaped local API and embedded UI.

use anyhow::{anyhow, Context, Result};
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use clap::{Parser as ClapParser, Subcommand};
use port_core::{health_payload, open_db, record_provenance, resolve_data_dir, sha256_hex};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const PORT_ID: &str = "p05-edhrec";
const MIGRATION: (&str, &str) = ("0001_init", include_str!("../migrations/0001_init.sql"));
const FIXTURE_CORPUS: &str = include_str!("../fixtures/corpus.json");
const CORPUS_SCHEMA: &str = "port-p05-edhrec.corpus.v1";
const ATTRIBUTION: &str =
    "Clean-room commander statistics computed from a local permitted synthetic sample corpus; not sourced from EDHREC and never scrapes or ingests EDHREC.";
const NOTICE_TEXT: &str = include_str!("../NOTICE.md");

const BUDGET_BANDS: [&str; 3] = ["budget", "middle", "expensive"];

const TAG_RULES: &[(&str, &[&str])] = &[
    ("infect", &["infect"]),
    ("+1/+1 counters", &["+1/+1 counter"]),
    ("proliferate", &["proliferate"]),
    ("planeswalkers", &["planeswalker"]),
    ("phyrexians", &["phyrexian"]),
    ("tokens", &["token"]),
    ("sacrifice", &["sacrifice"]),
    ("spellslinger", &["instant or sorcery", "whenever you cast a spell"]),
];

const SALT_PHRASES: &[&str] = &[
    "destroy all",
    "extra turn",
    "return all nonland permanents",
    "can't be countered",
    "unless that player pays",
    "the player doesn't",
    "each opponent can cast spells only",
    "additional cost",
    "exile all creatures",
    "opponents can't",
];

const CARD_LIST_ORDER: &[&str] = &[
    "New Cards",
    "Top Cards",
    "Creatures",
    "Instants",
    "Sorceries",
    "Utility Artifacts",
    "Mana Artifacts",
    "Enchantments",
    "Planeswalkers",
    "Battles",
    "Utility Lands",
    "Lands",
    "Other",
];

const TABS: &[(&str, &str)] = &[
    ("cards", "Cards"),
    ("decks", "Decks"),
    ("tags", "Tags"),
    ("budgets", "Budgets"),
    ("brackets", "Brackets"),
    ("savedates", "Savedates"),
    ("similar", "Similar"),
    ("average-deck", "Average deck"),
    ("high-synergy", "High synergy"),
];

const ROUTE_COUNT: usize = 34;

type Db = Arc<Mutex<Connection>>;
type ApiError = (StatusCode, Json<Value>);
type ApiResult = std::result::Result<Value, ApiError>;

#[derive(rust_embed::RustEmbed)]
#[folder = "assets/"]
struct CrateAssets;

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

#[derive(ClapParser)]
#[command(
    name = "port-p05-edhrec",
    version,
    about = "Local clean-room EDHREC-shaped commander statistics port (never scrapes EDHREC)"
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
        #[arg(long, default_value = "127.0.0.1:18105")]
        addr: String,
    },
    Commanders {
        #[arg(long)]
        color: Option<String>,
        #[arg(long)]
        theme: Option<String>,
        #[arg(long)]
        budget: Option<String>,
        #[arg(long)]
        salt_min: Option<i64>,
    },
    Commander {
        slug: String,
        #[arg(long)]
        budget: Option<String>,
        #[arg(long)]
        theme: Option<String>,
    },
    Cards {
        commander: String,
        #[arg(long = "type")]
        card_type: Option<String>,
        #[arg(long)]
        budget: Option<String>,
        #[arg(long)]
        theme: Option<String>,
        #[arg(long)]
        salt_min: Option<i64>,
    },
    Card {
        card: String,
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
    Tag {
        tag: String,
    },
    Tags {
        #[arg(long)]
        commander: Option<String>,
    },
    Similar {
        target: String,
        #[arg(long, default_value = "auto")]
        kind: String,
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
    SimilarCommanders {
        commander: String,
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
    AverageDeck {
        commander: String,
        #[arg(long, default_value = "json")]
        format: String,
        #[arg(long)]
        budget: Option<String>,
        #[arg(long)]
        theme: Option<String>,
    },
    Search {
        q: String,
    },
    Autocomplete {
        q: String,
    },
    TopCards {
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
    TopCommanders {
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
    HighSynergy {
        #[arg(long)]
        commander: Option<String>,
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
    Combos {
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    Decks {
        #[arg(long)]
        commander: Option<String>,
    },
    Deck {
        id: String,
    },
    Stats,
    Provenance,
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
    let mut conn = open_db(&data_dir, &[MIGRATION])?;
    seed_if_empty(&mut conn, &data_dir)?;
    if let Some(path) = &cli.import {
        let raw = std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
        import_corpus(&mut conn, &data_dir, &raw, &format!("file:{}", path.display()))?;
        eprintln!("imported corpus from {}", path.display());
    }
    if let Some(path) = &cli.export {
        let n = export_corpus(&conn, path)?;
        eprintln!("exported {n} cards to {}", path.display());
    }
    let db: Db = Arc::new(Mutex::new(conn));
    match cli.command.unwrap_or(Command::Serve { addr: "127.0.0.1:18105".into() }) {
        Command::Serve { addr } => {
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(async move {
                let app = router(db);
                let listener = tokio::net::TcpListener::bind(&addr).await?;
                eprintln!("port-p05-edhrec listening on http://{addr}");
                axum::serve(listener, app).await?;
                Ok::<(), anyhow::Error>(())
            })?;
        }
        Command::Commanders { color, theme, budget, salt_min } => {
            let conn = db.lock().unwrap();
            let corpus = load_corpus(&conn)?;
            let budget = normalize_budget(budget.as_deref()).map_err(api_err_anyhow)?;
            let theme = normalize_theme(theme.as_deref()).map_err(api_err_anyhow)?;
            print_json(&api_anyhow(commander_directory(&corpus, budget, theme, salt_min, color.as_deref(), None))?);
        }
        Command::Commander { slug, budget, theme } => {
            let conn = db.lock().unwrap();
            let corpus = load_corpus(&conn)?;
            let budget = normalize_budget(budget.as_deref()).map_err(api_err_anyhow)?;
            let theme = normalize_theme(theme.as_deref()).map_err(api_err_anyhow)?;
            print_json(&api_anyhow(commander_page(&corpus, &slug, budget, theme, None))?);
        }
        Command::Cards { commander, card_type, budget, theme, salt_min } => {
            let conn = db.lock().unwrap();
            let corpus = load_corpus(&conn)?;
            let budget = normalize_budget(budget.as_deref()).map_err(api_err_anyhow)?;
            let theme = normalize_theme(theme.as_deref()).map_err(api_err_anyhow)?;
            if let Some(v) = salt_min {
                if v < 0 {
                    anyhow::bail!("salt_min must be >= 0");
                }
            }
            print_json(&api_anyhow(commander_cards(&corpus, &commander, card_type.as_deref(), budget, theme, salt_min))?);
        }
        Command::Card { card, limit } => {
            let conn = db.lock().unwrap();
            let corpus = load_corpus(&conn)?;
            print_json(&api_anyhow(card_page(&corpus, &card, limit))?);
        }
        Command::Tag { tag } => {
            let conn = db.lock().unwrap();
            let corpus = load_corpus(&conn)?;
            print_json(&api_anyhow(tag_page(&corpus, &tag))?);
        }
        Command::Tags { commander } => {
            let conn = db.lock().unwrap();
            let corpus = load_corpus(&conn)?;
            print_json(&api_anyhow(tag_list(&corpus, commander.as_deref()))?);
        }
        Command::Similar { target, kind, limit } => {
            let conn = db.lock().unwrap();
            let corpus = load_corpus(&conn)?;
            let value = match kind.as_str() {
                "card" => api_anyhow(similar_cards_response(&corpus, &target, limit))?,
                "commander" => api_anyhow(similar_commanders_response(&corpus, &target, limit))?,
                "auto" => {
                    if resolve_commander(&corpus, &target).is_some() {
                        api_anyhow(similar_commanders_response(&corpus, &target, limit))?
                    } else {
                        api_anyhow(similar_cards_response(&corpus, &target, limit))?
                    }
                }
                other => anyhow::bail!("unknown --kind {other}; expected auto|card|commander"),
            };
            print_json(&value);
        }
        Command::SimilarCommanders { commander, limit } => {
            let conn = db.lock().unwrap();
            let corpus = load_corpus(&conn)?;
            print_json(&api_anyhow(similar_commanders_response(&corpus, &commander, limit))?);
        }
        Command::AverageDeck { commander, format, budget, theme } => {
            let conn = db.lock().unwrap();
            let corpus = load_corpus(&conn)?;
            let budget = normalize_budget(budget.as_deref()).map_err(api_err_anyhow)?;
            let theme = normalize_theme(theme.as_deref()).map_err(api_err_anyhow)?;
            let value = api_anyhow(average_deck(&corpus, &commander, budget, theme, None))?;
            if format.eq_ignore_ascii_case("decklist") || format.eq_ignore_ascii_case("txt") {
                println!("{}", value["decklist"].as_str().unwrap_or(""));
            } else if format.eq_ignore_ascii_case("json") {
                print_json(&value);
            } else {
                anyhow::bail!("unknown --format {format}; expected json|decklist");
            }
        }
        Command::Search { q } => {
            let conn = db.lock().unwrap();
            let corpus = load_corpus(&conn)?;
            print_json(&api_anyhow(search_response(&corpus, &q))?);
        }
        Command::Autocomplete { q } => {
            let conn = db.lock().unwrap();
            let corpus = load_corpus(&conn)?;
            print_json(&api_anyhow(autocomplete_response(&corpus, &q))?);
        }
        Command::TopCards { limit } => {
            let conn = db.lock().unwrap();
            let corpus = load_corpus(&conn)?;
            print_json(&api_anyhow(top_cards_value(&corpus, limit))?);
        }
        Command::TopCommanders { limit } => {
            let conn = db.lock().unwrap();
            let corpus = load_corpus(&conn)?;
            print_json(&api_anyhow(commander_directory(&corpus, None, None, None, None, Some(limit)))?);
        }
        Command::HighSynergy { commander, limit } => {
            let conn = db.lock().unwrap();
            let corpus = load_corpus(&conn)?;
            print_json(&api_anyhow(high_synergy_value(&corpus, commander.as_deref(), None, None, None, limit))?);
        }
        Command::Combos { limit } => {
            let conn = db.lock().unwrap();
            let corpus = load_corpus(&conn)?;
            print_json(&api_anyhow(combos_value(&corpus, limit))?);
        }
        Command::Decks { commander } => {
            let conn = db.lock().unwrap();
            let corpus = load_corpus(&conn)?;
            print_json(&api_anyhow(decks_value(&corpus, commander.as_deref(), None, None))?);
        }
        Command::Deck { id } => {
            let conn = db.lock().unwrap();
            let corpus = load_corpus(&conn)?;
            print_json(&api_anyhow(deck_page(&corpus, &id))?);
        }
        Command::Stats => {
            let conn = db.lock().unwrap();
            let corpus = load_corpus(&conn)?;
            print_json(&stats_value(&corpus, &conn)?);
        }
        Command::Provenance => {
            let conn = db.lock().unwrap();
            print_json(&provenance_value(&conn)?);
        }
        Command::Export { file } => {
            let conn = db.lock().unwrap();
            let n = export_corpus(&conn, &file)?;
            print_json(&json!({"exported": n, "file": file.display().to_string()}));
        }
    }
    Ok(())
}

fn print_json(value: &Value) {
    println!("{}", serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".into()));
}

// ---------------------------------------------------------------------------
// Corpus model and loading
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct Card {
    id: String,
    name: String,
    slug: String,
    type_line: String,
    oracle_text: String,
    mana_cost: String,
    cmc: f64,
    color_identity: Vec<String>,
    price_usd: f64,
    released_at: String,
    keywords: Vec<String>,
}

#[derive(Clone, Debug)]
struct Commander {
    id: String,
    card_id: String,
    name: String,
    slug: String,
    color_identity: Vec<String>,
}

#[derive(Clone, Debug)]
struct DeckCard {
    card_id: String,
    qty: i64,
}

#[derive(Clone, Debug)]
struct Deck {
    id: String,
    name: String,
    commander_slug: String,
    saved_at: String,
    bracket: i64,
    budget_usd: f64,
    source: String,
    cards: Vec<DeckCard>,
}

struct CorpusData {
    cards: HashMap<String, Card>,
    card_order: Vec<String>,
    by_slug: HashMap<String, String>,
    by_name: HashMap<String, String>,
    commanders: Vec<Commander>,
    decks: Vec<Deck>,
}

fn load_corpus(conn: &Connection) -> Result<CorpusData> {
    let mut cards = HashMap::new();
    let mut card_order = Vec::new();
    let mut by_slug = HashMap::new();
    let mut by_name = HashMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT id, name, slug, type_line, oracle_text, mana_cost, cmc, color_identity, price_usd, released_at, keywords
             FROM cards ORDER BY name",
        )?;
        let rows = stmt.query_map([], |row| {
            let ci: String = row.get(7)?;
            let kw: String = row.get(10)?;
            Ok(Card {
                id: row.get(0)?,
                name: row.get(1)?,
                slug: row.get(2)?,
                type_line: row.get(3)?,
                oracle_text: row.get(4)?,
                mana_cost: row.get(5)?,
                cmc: row.get(6)?,
                color_identity: serde_json::from_str(&ci).unwrap_or_default(),
                price_usd: row.get(8)?,
                released_at: row.get(9)?,
                keywords: serde_json::from_str(&kw).unwrap_or_default(),
            })
        })?;
        for row in rows {
            let card = row?;
            card_order.push(card.id.clone());
            by_slug.insert(card.slug.clone(), card.id.clone());
            by_name.insert(card.name.to_lowercase(), card.id.clone());
            cards.insert(card.id.clone(), card);
        }
    }
    let mut commanders = Vec::new();
    {
        let mut stmt = conn.prepare("SELECT id, card_id, name, slug, color_identity FROM commanders ORDER BY name")?;
        let rows = stmt.query_map([], |row| {
            let ci: String = row.get(4)?;
            Ok(Commander {
                id: row.get(0)?,
                card_id: row.get(1)?,
                name: row.get(2)?,
                slug: row.get(3)?,
                color_identity: serde_json::from_str(&ci).unwrap_or_default(),
            })
        })?;
        for row in rows {
            commanders.push(row?);
        }
    }
    let mut deck_cards: HashMap<String, Vec<DeckCard>> = HashMap::new();
    {
        let mut stmt = conn.prepare("SELECT deck_id, card_id, qty FROM deck_cards ORDER BY card_id")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, DeckCard { card_id: row.get(1)?, qty: row.get(2)? }))
        })?;
        for row in rows {
            let (deck_id, dc) = row?;
            deck_cards.entry(deck_id).or_default().push(dc);
        }
    }
    let mut decks = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT id, name, commander_slug, saved_at, bracket, budget_usd, source FROM decks ORDER BY id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(Deck {
                id: row.get(0)?,
                name: row.get(1)?,
                commander_slug: row.get(2)?,
                saved_at: row.get(3)?,
                bracket: row.get(4)?,
                budget_usd: row.get(5)?,
                source: row.get(6)?,
                cards: Vec::new(),
            })
        })?;
        for row in rows {
            let mut deck = row?;
            deck.cards = deck_cards.remove(&deck.id).unwrap_or_default();
            decks.push(deck);
        }
    }
    Ok(CorpusData { cards, card_order, by_slug, by_name, commanders, decks })
}

// ---------------------------------------------------------------------------
// Seeding, import, export, provenance
// ---------------------------------------------------------------------------

fn slugify(input: &str) -> String {
    let mut out = String::new();
    let mut pending_dash = false;
    for ch in input.chars() {
        if ch == '\'' || ch == '\u{2019}' {
            continue;
        }
        if ch.is_ascii_alphanumeric() {
            if pending_dash && !out.is_empty() {
                out.push('-');
            }
            pending_dash = false;
            out.push(ch.to_ascii_lowercase());
        } else if !out.is_empty() {
            pending_dash = true;
        }
    }
    out
}

fn lookup_card_id(conn: &Connection, input: &str) -> Result<Option<String>> {
    let slug = slugify(input);
    let found: Option<String> = conn
        .query_row(
            "SELECT id FROM cards WHERE id = ?1 OR slug = ?2 OR lower(name) = lower(?1) LIMIT 1",
            params![input, slug],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found)
}

fn lookup_commander_slug(conn: &Connection, input: &str) -> Result<Option<String>> {
    let slug = slugify(input);
    let found: Option<String> = conn
        .query_row(
            "SELECT slug FROM commanders WHERE slug = ?1 OR slug = ?2 OR lower(name) = lower(?3) LIMIT 1",
            params![input, slug, input],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found)
}

fn import_corpus(conn: &mut Connection, data_dir: &Path, raw: &str, source: &str) -> Result<()> {
    let value: Value = serde_json::from_str(raw).context("corpus.json parse")?;
    let cards = value.get("cards").and_then(|v| v.as_array()).context("corpus.cards array is required")?;
    if cards.is_empty() {
        return Err(anyhow!("corpus.cards must not be empty"));
    }
    let digest = sha256_hex(raw.as_bytes());
    let tx = conn.transaction()?;
    for c in cards {
        let id = c.get("id").and_then(|v| v.as_str()).context("card missing id")?;
        let name = c.get("name").and_then(|v| v.as_str()).context("card missing name")?;
        let type_line = c.get("type_line").and_then(|v| v.as_str()).context("card missing type_line")?;
        let slug = slugify(name);
        let ci = match c.get("color_identity") {
            Some(Value::Array(_)) => c.get("color_identity").unwrap().to_string(),
            Some(_) => return Err(anyhow!("card {name}: color_identity must be an array")),
            None => "[]".to_string(),
        };
        let keywords = match c.get("keywords") {
            Some(Value::Array(_)) => c.get("keywords").unwrap().to_string(),
            Some(_) => return Err(anyhow!("card {name}: keywords must be an array")),
            None => "[]".to_string(),
        };
        let oracle_text = c.get("oracle_text").and_then(|v| v.as_str()).unwrap_or("");
        let mana_cost = c.get("mana_cost").and_then(|v| v.as_str()).unwrap_or("");
        let cmc = c.get("cmc").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let price_usd = c.get("price_usd").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let released_at = c.get("released_at").and_then(|v| v.as_str()).unwrap_or("");
        tx.execute(
            "INSERT OR REPLACE INTO cards
             (id, name, slug, type_line, oracle_text, mana_cost, cmc, color_identity, price_usd, released_at, keywords, data)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            params![id, name, slug, type_line, oracle_text, mana_cost, cmc, ci, price_usd, released_at, keywords, c.to_string()],
        )?;
    }
    if let Some(cmds) = value.get("commanders").and_then(|v| v.as_array()) {
        for c in cmds {
            let card_ref = c
                .get("card_id")
                .and_then(|v| v.as_str())
                .or_else(|| c.get("name").and_then(|v| v.as_str()))
                .or_else(|| c.get("slug").and_then(|v| v.as_str()))
                .context("commander missing card_id")?;
            let card_id = lookup_card_id(&tx, card_ref)?.ok_or_else(|| anyhow!("commander references unknown card {card_ref}"))?;
            let id = c.get("id").and_then(|v| v.as_str()).map(|s| s.to_string()).unwrap_or_else(|| format!("cmd-{}", slugify(&card_id)));
            let (name, slug, ci): (String, String, String) = tx.query_row(
                "SELECT name, slug, color_identity FROM cards WHERE id = ?1",
                [&card_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?;
            tx.execute(
                "INSERT OR REPLACE INTO commanders(id, card_id, name, slug, color_identity) VALUES (?1,?2,?3,?4,?5)",
                params![id, card_id, name, slug, ci],
            )?;
        }
    }
    if let Some(decks) = value.get("decks").and_then(|v| v.as_array()) {
        for d in decks {
            let id = d.get("id").and_then(|v| v.as_str()).context("deck missing id")?;
            let name = d.get("name").and_then(|v| v.as_str()).context("deck missing name")?;
            let commander_ref = d.get("commander").and_then(|v| v.as_str()).context("deck missing commander")?;
            let saved_at = d.get("saved_at").and_then(|v| v.as_str()).context("deck missing saved_at")?;
            let bracket = d.get("bracket").and_then(|v| v.as_i64()).unwrap_or(1);
            if !(1..=5).contains(&bracket) {
                return Err(anyhow!("deck {id}: bracket must be 1..5"));
            }
            let commander_slug = lookup_commander_slug(&tx, commander_ref)?
                .ok_or_else(|| anyhow!("deck {id}: unknown commander {commander_ref}"))?;
            let card_list = d.get("cards").and_then(|v| v.as_array()).context("deck missing cards array")?;
            if card_list.is_empty() {
                return Err(anyhow!("deck {id}: cards must not be empty"));
            }
            let mut computed_budget = 0.0;
            let mut resolved: Vec<(String, i64)> = Vec::new();
            for item in card_list {
                let (card_ref, qty) = if let Some(s) = item.as_str() {
                    (s, 1i64)
                } else {
                    let r = item
                        .get("name")
                        .or_else(|| item.get("slug"))
                        .or_else(|| item.get("id"))
                        .and_then(|v| v.as_str())
                        .with_context(|| format!("deck {id}: card entry missing name"))?;
                    (r, item.get("qty").and_then(|v| v.as_i64()).unwrap_or(1))
                };
                if qty <= 0 {
                    return Err(anyhow!("deck {id}: card quantity must be positive"));
                }
                let card_id = lookup_card_id(&tx, card_ref)?.ok_or_else(|| anyhow!("deck {id}: unknown card {card_ref}"))?;
                let price: f64 = tx.query_row("SELECT price_usd FROM cards WHERE id = ?1", [&card_id], |r| r.get(0))?;
                computed_budget += price * qty as f64;
                resolved.push((card_id, qty));
            }
            let budget_usd = d.get("budget_usd").and_then(|v| v.as_f64()).unwrap_or(computed_budget);
            let deck_source = d.get("source").and_then(|v| v.as_str()).unwrap_or("user");
            tx.execute(
                "INSERT OR REPLACE INTO decks(id, name, commander_slug, saved_at, bracket, budget_usd, source, data)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                params![id, name, commander_slug, saved_at, bracket, budget_usd, deck_source, d.to_string()],
            )?;
            tx.execute("DELETE FROM deck_cards WHERE deck_id = ?1", [id])?;
            for (card_id, qty) in resolved {
                tx.execute(
                    "INSERT OR REPLACE INTO deck_cards(deck_id, card_id, qty) VALUES (?1,?2,?3)",
                    params![id, card_id, qty],
                )?;
            }
        }
    }
    tx.execute(
        "INSERT INTO imports(source, sha256, bytes) VALUES (?1, ?2, ?3)",
        params![source, digest, raw.len() as i64],
    )?;
    tx.execute("INSERT OR REPLACE INTO meta(key, value) VALUES ('attribution', ?1)", [ATTRIBUTION])?;
    tx.commit()?;
    record_provenance(data_dir, source, &digest, raw.len())?;
    Ok(())
}

fn seed_if_empty(conn: &mut Connection, data_dir: &Path) -> Result<()> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))?;
    if count == 0 {
        import_corpus(conn, data_dir, FIXTURE_CORPUS, "embedded:fixtures/corpus.json")?;
        let digest = sha256_hex(FIXTURE_CORPUS.as_bytes());
        conn.execute("INSERT OR REPLACE INTO meta(key, value) VALUES ('fixture_sha256', ?1)", [digest])?;
        conn.execute("INSERT OR REPLACE INTO meta(key, value) VALUES ('attribution', ?1)", [ATTRIBUTION])?;
    }
    Ok(())
}

fn card_fixture_json(card: &Card) -> Value {
    json!({
        "id": card.id,
        "name": card.name,
        "type_line": card.type_line,
        "oracle_text": card.oracle_text,
        "mana_cost": card.mana_cost,
        "cmc": card.cmc,
        "color_identity": card.color_identity,
        "price_usd": card.price_usd,
        "released_at": card.released_at,
        "keywords": card.keywords
    })
}

fn export_corpus(conn: &Connection, path: &Path) -> Result<usize> {
    let corpus = load_corpus(conn)?;
    let cards: Vec<Value> = corpus.card_order.iter().filter_map(|id| corpus.cards.get(id)).map(card_fixture_json).collect();
    let commanders: Vec<Value> = corpus
        .commanders
        .iter()
        .map(|c| json!({"id": c.id, "card_id": c.card_id}))
        .collect();
    let mut decks: Vec<Value> = Vec::new();
    for d in &corpus.decks {
        let mut items: Vec<Value> = d
            .cards
            .iter()
            .filter_map(|dc| corpus.cards.get(&dc.card_id).map(|c| json!({"name": c.name, "qty": dc.qty})))
            .collect();
        items.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
        decks.push(json!({
            "id": d.id,
            "name": d.name,
            "commander": d.commander_slug,
            "saved_at": d.saved_at,
            "bracket": d.bracket,
            "budget_usd": d.budget_usd,
            "source": d.source,
            "cards": items
        }));
    }
    decks.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    let out = json!({
        "schema": CORPUS_SCHEMA,
        "attribution": ATTRIBUTION,
        "license": "GPL-3.0-only",
        "cards": cards,
        "commanders": commanders,
        "decks": decks
    });
    std::fs::write(path, format!("{}\n", serde_json::to_string_pretty(&out)?))?;
    Ok(cards.len())
}

fn provenance_value(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare("SELECT source, sha256, bytes, imported_at FROM imports ORDER BY id")?;
    let rows = stmt.query_map([], |row| {
        Ok(json!({
            "source": row.get::<_, String>(0)?,
            "sha256": row.get::<_, String>(1)?,
            "bytes": row.get::<_, i64>(2)?,
            "imported_at": row.get::<_, String>(3)?
        }))
    })?;
    let imports: Vec<Value> = rows.collect::<rusqlite::Result<_>>()?;
    let fixture_sha: Option<String> = conn
        .query_row("SELECT value FROM meta WHERE key = 'fixture_sha256'", [], |r| r.get(0))
        .optional()?;
    Ok(json!({
        "object": "provenance",
        "attribution": ATTRIBUTION,
        "embedded_fixture": "embedded:fixtures/corpus.json",
        "embedded_fixture_sha256": fixture_sha.unwrap_or_else(|| sha256_hex(FIXTURE_CORPUS.as_bytes())),
        "fixture_note": "Synthetic clean-room sample commander corpus; not sourced from EDHREC.",
        "notice_sha256": sha256_hex(NOTICE_TEXT.as_bytes()),
        "imports": imports,
        "provenance_file": "provenance.jsonl"
    }))
}

fn stats_value(corpus: &CorpusData, conn: &Connection) -> Result<Value> {
    let total = corpus.decks.len();
    let mut tags: HashMap<&str, i64> = HashMap::new();
    for d in &corpus.decks {
        for (tag, _) in TAG_RULES {
            if deck_has_tag(d, corpus, tag) {
                *tags.entry(tag).or_default() += 1;
            }
        }
    }
    let (budget_counts, bracket_counts) = corpus_counts(corpus, &corpus.decks.iter().collect::<Vec<_>>());
    Ok(json!({
        "object": "stats",
        "cards": corpus.cards.len(),
        "commanders": corpus.commanders.len(),
        "decks": total,
        "tags": tags,
        "budget_counts": budget_counts,
        "bracket_counts": bracket_counts,
        "attribution": ATTRIBUTION,
        "fixture_sha256": sha256_hex(FIXTURE_CORPUS.as_bytes()),
        "imports": provenance_value(conn)?["imports"].clone()
    }))
}

// ---------------------------------------------------------------------------
// Derived-stat helpers
// ---------------------------------------------------------------------------

fn round4(value: f64) -> f64 {
    (value * 10000.0).round() / 10000.0
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

fn budget_band(price: f64) -> &'static str {
    if price < 100.0 {
        "budget"
    } else if price < 500.0 {
        "middle"
    } else {
        "expensive"
    }
}

fn card_tags(card: &Card) -> Vec<&'static str> {
    let haystack = format!("{} {} {} {}", card.name, card.type_line, card.oracle_text, card.keywords.join(" ")).to_lowercase();
    TAG_RULES
        .iter()
        .filter(|(_, patterns)| patterns.iter().any(|p| haystack.contains(*p)))
        .map(|(tag, _)| *tag)
        .collect()
}

fn card_salt_score(card: &Card) -> i64 {
    let hay = card.oracle_text.to_lowercase();
    SALT_PHRASES.iter().filter(|p| hay.contains(**p)).count() as i64
}

fn land_is_mana_only(oracle: &str) -> bool {
    let lines: Vec<String> = oracle.lines().map(|l| l.trim().to_lowercase()).filter(|l| !l.is_empty()).collect();
    !lines.is_empty()
        && lines.iter().all(|l| {
            l.contains("add {")
                || l.contains("add one mana")
                || l.contains("pay 2 life")
                || l.contains("enters the battlefield tapped")
                || l.contains("enters tapped")
        })
}

fn card_category(card: &Card) -> &'static str {
    let tl = card.type_line.to_lowercase();
    if tl.contains("planeswalker") {
        "Planeswalkers"
    } else if tl.contains("battle") {
        "Battles"
    } else if tl.contains("creature") {
        "Creatures"
    } else if tl.contains("instant") {
        "Instants"
    } else if tl.contains("sorcery") {
        "Sorceries"
    } else if tl.contains("enchantment") {
        "Enchantments"
    } else if tl.contains("artifact") {
        let oracle = card.oracle_text.to_lowercase();
        if oracle.contains("{t}") && (oracle.contains("add {") || oracle.contains("add one mana")) {
            "Mana Artifacts"
        } else {
            "Utility Artifacts"
        }
    } else if tl.contains("land") {
        if land_is_mana_only(&card.oracle_text) {
            "Lands"
        } else {
            "Utility Lands"
        }
    } else {
        "Other"
    }
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn parse_date(input: &str) -> Option<(i64, i64, i64)> {
    let t = input.trim();
    if t.len() < 10 {
        return None;
    }
    let y: i64 = t[0..4].parse().ok()?;
    let m: i64 = t[5..7].parse().ok()?;
    let d: i64 = t[8..10].parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some((y, m, d))
}

fn format_date(y: i64, m: i64, d: i64) -> String {
    format!("{y:04}-{m:02}-{d:02}")
}

fn new_card_cutoff(corpus: &CorpusData) -> String {
    let latest = corpus
        .decks
        .iter()
        .filter_map(|d| parse_date(&d.saved_at))
        .map(|(y, m, d)| days_from_civil(y, m, d))
        .max();
    match latest {
        Some(days) => {
            let (y, m, d) = civil_from_days(days - 180);
            format_date(y, m, d)
        }
        None => String::new(),
    }
}

fn normalize_budget(input: Option<&str>) -> std::result::Result<Option<&'static str>, ApiError> {
    match input {
        None => Ok(None),
        Some(v) if v.trim().is_empty() => Ok(None),
        Some(v) => match v.trim().to_ascii_lowercase().as_str() {
            "budget" => Ok(Some("budget")),
            "middle" => Ok(Some("middle")),
            "expensive" => Ok(Some("expensive")),
            other => Err(api_err(StatusCode::BAD_REQUEST, "bad_request", &format!("unknown budget band {other}"))),
        },
    }
}

fn normalize_theme(input: Option<&str>) -> std::result::Result<Option<&'static str>, ApiError> {
    match input {
        None => Ok(None),
        Some(v) if v.trim().is_empty() => Ok(None),
        Some(v) => {
            let needle = slugify(v);
            TAG_RULES
                .iter()
                .find(|(tag, _)| tag.eq_ignore_ascii_case(v.trim()) || slugify(tag) == needle)
                .map(|(tag, _)| Some(*tag))
                .ok_or_else(|| api_err(StatusCode::BAD_REQUEST, "bad_request", &format!("unknown theme {v}")))
        }
    }
}

fn deck_has_tag(deck: &Deck, corpus: &CorpusData, tag: &str) -> bool {
    deck.cards.iter().any(|dc| {
        corpus
            .cards
            .get(&dc.card_id)
            .map(|c| card_tags(c).iter().any(|t| *t == tag))
            .unwrap_or(false)
    })
}

fn deck_salt_score(deck: &Deck, corpus: &CorpusData) -> i64 {
    deck.cards
        .iter()
        .map(|dc| corpus.cards.get(&dc.card_id).map(card_salt_score).unwrap_or(0) * dc.qty)
        .sum()
}

fn deck_matches(deck: &Deck, corpus: &CorpusData, budget: Option<&str>, theme: Option<&str>) -> bool {
    if let Some(b) = budget {
        if budget_band(deck.budget_usd) != b {
            return false;
        }
    }
    if let Some(t) = theme {
        if !deck_has_tag(deck, corpus, t) {
            return false;
        }
    }
    true
}

fn commander_decks<'a>(corpus: &'a CorpusData, slug: &str, budget: Option<&str>, theme: Option<&str>) -> Vec<&'a Deck> {
    let mut decks: Vec<&Deck> = corpus
        .decks
        .iter()
        .filter(|d| d.commander_slug == slug && deck_matches(d, corpus, budget, theme))
        .collect();
    decks.sort_by(|a, b| (a.saved_at.as_str(), a.id.as_str()).cmp(&(b.saved_at.as_str(), b.id.as_str())));
    decks
}

fn resolve_commander<'a>(corpus: &'a CorpusData, input: &str) -> Option<&'a Commander> {
    let slug = slugify(input);
    corpus
        .commanders
        .iter()
        .find(|c| c.slug == input.to_lowercase() || c.slug == slug || c.name.eq_ignore_ascii_case(input.trim()))
}

fn resolve_card<'a>(corpus: &'a CorpusData, input: &str) -> Option<&'a Card> {
    if let Some(c) = corpus.cards.get(input) {
        return Some(c);
    }
    let slug = slugify(input);
    if let Some(id) = corpus.by_slug.get(&slug) {
        return corpus.cards.get(id);
    }
    if let Some(id) = corpus.by_name.get(&input.trim().to_lowercase()) {
        return corpus.cards.get(id);
    }
    None
}

fn resolve_tag(input: &str) -> Option<&'static str> {
    let needle = slugify(input);
    TAG_RULES
        .iter()
        .find(|(tag, _)| tag.eq_ignore_ascii_case(input.trim()) || slugify(tag) == needle)
        .map(|(tag, _)| *tag)
}

fn savedate_counts(decks: &[&Deck]) -> Value {
    let mut counts: BTreeMap<String, i64> = BTreeMap::new();
    for d in decks {
        let month = if d.saved_at.len() >= 7 { d.saved_at[..7].to_string() } else { d.saved_at.clone() };
        *counts.entry(month).or_default() += 1;
    }
    json!(counts)
}

fn bracket_counts(decks: &[&Deck]) -> Value {
    let mut map: BTreeMap<String, i64> = BTreeMap::new();
    for b in 1..=5 {
        map.insert(b.to_string(), 0);
    }
    for d in decks {
        if let Some(v) = map.get_mut(&d.bracket.to_string()) {
            *v += 1;
        }
    }
    json!(map)
}

fn budget_counts(decks: &[&Deck]) -> Value {
    let mut map: BTreeMap<String, i64> = BTreeMap::new();
    for b in BUDGET_BANDS {
        map.insert(b.to_string(), 0);
    }
    for d in decks {
        if let Some(v) = map.get_mut(budget_band(d.budget_usd)) {
            *v += 1;
        }
    }
    json!(map)
}

fn corpus_counts(corpus: &CorpusData, decks: &[&Deck]) -> (Value, Value) {
    let _ = corpus;
    (budget_counts(decks), bracket_counts(decks))
}

fn tag_counts_map(corpus: &CorpusData, decks: &[&Deck]) -> BTreeMap<String, i64> {
    let mut counts: BTreeMap<String, i64> = BTreeMap::new();
    for (tag, _) in TAG_RULES {
        let n = decks.iter().filter(|d| deck_has_tag(d, corpus, tag)).count() as i64;
        if n > 0 {
            counts.insert((*tag).to_string(), n);
        }
    }
    counts
}

fn themes_sorted(corpus: &CorpusData, decks: &[&Deck]) -> Vec<Value> {
    let counts = tag_counts_map(corpus, decks);
    let mut items: Vec<(String, i64)> = counts.into_iter().collect();
    items.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    items.into_iter().map(|(tag, count)| json!({"tag": tag, "count": count})).collect()
}

// ---------------------------------------------------------------------------
// Core statistics
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct CardStat {
    card: Card,
    num_decks: i64,
    potential_decks: i64,
    inclusion: f64,
    synergy: f64,
    lift: f64,
    trend: f64,
    trend_zscore: f64,
    avg_quantity: f64,
    salt_score: i64,
    tags: Vec<&'static str>,
    category: &'static str,
    new_card: bool,
}

fn trend_for(card_id: &str, commander_decks: &[&Deck], inclusion: f64) -> (f64, f64) {
    let n = commander_decks.len();
    if n < 2 {
        return (0.0, 0.0);
    }
    let split = n / 2;
    let older = &commander_decks[..split];
    let recent = &commander_decks[split..];
    let rate = |set: &[&Deck]| -> f64 {
        if set.is_empty() {
            0.0
        } else {
            set.iter().filter(|d| d.cards.iter().any(|c| c.card_id == card_id)).count() as f64 / set.len() as f64
        }
    };
    let older_rate = rate(older);
    let recent_rate = rate(recent);
    let trend = recent_rate - older_rate;
    let se = (inclusion * (1.0 - inclusion) * (1.0 / older.len() as f64 + 1.0 / recent.len() as f64)).sqrt();
    let z = if se > 0.0 { trend / se } else { 0.0 };
    (round4(trend), round4(z))
}

fn compute_card_stats(
    corpus: &CorpusData,
    commander_slug: &str,
    budget: Option<&str>,
    theme: Option<&str>,
) -> Vec<CardStat> {
    let universe: Vec<&Deck> = corpus
        .decks
        .iter()
        .filter(|d| deck_matches(d, corpus, budget, theme))
        .collect();
    let commander_decks = commander_decks(corpus, commander_slug, budget, theme);
    if commander_decks.is_empty() || universe.is_empty() {
        return Vec::new();
    }
    let potential = commander_decks.len() as i64;
    let universe_total = universe.len() as f64;
    let cutoff = new_card_cutoff(corpus);
    let cmd_card_id = corpus.commanders.iter().find(|c| c.slug == commander_slug).map(|c| c.card_id.clone());

    let mut candidates: HashSet<String> = HashSet::new();
    for d in &commander_decks {
        for dc in &d.cards {
            if Some(&dc.card_id) != cmd_card_id.as_ref() {
                candidates.insert(dc.card_id.clone());
            }
        }
    }

    let mut stats = Vec::new();
    for cid in candidates {
        let Some(card) = corpus.cards.get(&cid) else { continue };
        let mut num = 0i64;
        let mut total_qty = 0i64;
        for d in &commander_decks {
            if let Some(dc) = d.cards.iter().find(|x| x.card_id == cid) {
                num += 1;
                total_qty += dc.qty;
            }
        }
        let global_decks = universe
            .iter()
            .filter(|d| d.cards.iter().any(|x| x.card_id == cid))
            .count() as f64;
        let baseline_rate = global_decks / universe_total;
        let inclusion = num as f64 / potential as f64;
        let synergy = round4(inclusion - baseline_rate);
        let lift = if baseline_rate > 0.0 { round4(inclusion / baseline_rate) } else { 0.0 };
        let (trend, trend_zscore) = trend_for(&cid, &commander_decks, inclusion);
        let avg_quantity = round4(total_qty as f64 / num as f64);
        let new_card = !cutoff.is_empty() && !card.released_at.is_empty() && card.released_at.as_str() >= cutoff.as_str();
        stats.push(CardStat {
            card: card.clone(),
            num_decks: num,
            potential_decks: potential,
            inclusion,
            synergy,
            lift,
            trend,
            trend_zscore,
            avg_quantity,
            salt_score: card_salt_score(card),
            tags: card_tags(card),
            category: card_category(card),
            new_card,
        });
    }
    stats
}

fn sort_stats(stats: &mut Vec<&CardStat>) {
    stats.sort_by(|a, b| {
        b.num_decks
            .cmp(&a.num_decks)
            .then_with(|| b.synergy.partial_cmp(&a.synergy).unwrap_or(Ordering::Equal))
            .then_with(|| a.card.name.cmp(&b.card.name))
    });
}

fn card_entry_json(stat: &CardStat) -> Value {
    json!({
        "id": stat.card.id,
        "name": stat.card.name,
        "slug": stat.card.slug,
        "url": format!("/cards/{}", stat.card.slug),
        "image_version": Value::Null,
        "synergy": stat.synergy,
        "lift": stat.lift,
        "num_decks": stat.num_decks,
        "potential_decks": stat.potential_decks,
        "trend": stat.trend,
        "trend_zscore": stat.trend_zscore,
        "inclusion": round4(stat.inclusion),
        "type_line": stat.card.type_line,
        "category": stat.category,
        "salt_score": stat.salt_score,
        "tags": stat.tags,
        "new_card": stat.new_card
    })
}

fn build_cardlists(stats: &[CardStat], type_filter: Option<&str>) -> std::result::Result<Vec<Value>, ApiError> {
    let build_group = |group: &str| -> Vec<Value> {
        let mut subset: Vec<&CardStat> = match group {
            "New Cards" => stats.iter().filter(|s| s.new_card).collect(),
            "Top Cards" => stats.iter().collect(),
            _ => stats.iter().filter(|s| s.category == group).collect(),
        };
        sort_stats(&mut subset);
        if group == "Top Cards" {
            subset.truncate(10);
        }
        subset.iter().map(|s| card_entry_json(s)).collect()
    };

    if let Some(filter) = type_filter {
        let normalized = slugify(filter);
        let group = CARD_LIST_ORDER
            .iter()
            .find(|g| slugify(g) == normalized)
            .ok_or_else(|| api_err(StatusCode::NOT_FOUND, "not_found", &format!("unknown cardlist type {filter}")))?;
        let cards = build_group(group);
        return Ok(vec![json!({
            "name": group,
            "slug": slugify(group),
            "count": cards.len(),
            "cards": cards
        })]);
    }

    let mut lists = Vec::new();
    for group in CARD_LIST_ORDER {
        let cards = build_group(group);
        if !cards.is_empty() {
            lists.push(json!({
                "name": group,
                "slug": slugify(group),
                "count": cards.len(),
                "cards": cards
            }));
        }
    }
    Ok(lists)
}

// ---------------------------------------------------------------------------
// API value builders (pure over corpus)
// ---------------------------------------------------------------------------

fn api_err(status: StatusCode, code: &str, details: &str) -> ApiError {
    (status, Json(error_json(status.as_u16(), code, details)))
}

fn error_json(status: u16, code: &str, details: &str) -> Value {
    json!({"object": "error", "code": code, "status": status, "details": details})
}

fn db_err_status(message: impl Into<String>) -> ApiError {
    api_err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", &message.into())
}

fn commander_card_json(card: &Card) -> Value {
    json!({
        "id": card.id,
        "name": card.name,
        "slug": card.slug,
        "url": format!("/commanders/{}", card.slug),
        "type_line": card.type_line,
        "oracle_text": card.oracle_text,
        "mana_cost": card.mana_cost,
        "cmc": card.cmc,
        "color_identity": card.color_identity,
        "price_usd": card.price_usd,
        "released_at": card.released_at,
        "image_version": Value::Null
    })
}

fn card_base_json(card: &Card) -> Value {
    json!({
        "id": card.id,
        "name": card.name,
        "slug": card.slug,
        "url": format!("/cards/{}", card.slug),
        "type_line": card.type_line,
        "oracle_text": card.oracle_text,
        "mana_cost": card.mana_cost,
        "cmc": card.cmc,
        "color_identity": card.color_identity,
        "price_usd": card.price_usd,
        "released_at": card.released_at,
        "keywords": card.keywords,
        "image_version": Value::Null,
        "salt_score": card_salt_score(card),
        "tags": card_tags(card),
        "category": card_category(card)
    })
}

fn tabs_json(slug: &str) -> Value {
    let tabs: Vec<Value> = TABS
        .iter()
        .map(|(key, label)| json!({"key": key, "label": label, "href": format!("/commanders/{slug}/{key}")}))
        .collect();
    json!({"object": "commander_tabs", "commander": slug, "tabs": tabs})
}

fn commander_summary(
    corpus: &CorpusData,
    cmd: &Commander,
    budget: Option<&str>,
    theme: Option<&str>,
    salt_min: Option<i64>,
) -> Option<Value> {
    let decks = commander_decks(corpus, &cmd.slug, budget, theme);
    if decks.is_empty() {
        return None;
    }
    let salt_avg = decks
        .iter()
        .map(|d| deck_salt_score(d, corpus) as f64)
        .sum::<f64>()
        / decks.len() as f64;
    if let Some(min) = salt_min {
        if salt_avg < min as f64 {
            return None;
        }
    }
    let tag_counts = tag_counts_map(corpus, &decks);
    Some(json!({
        "id": cmd.id,
        "name": cmd.name,
        "slug": cmd.slug,
        "url": format!("/commanders/{}", cmd.slug),
        "card_id": cmd.card_id,
        "color_identity": cmd.color_identity,
        "num_decks": decks.len(),
        "salt_avg": round2(salt_avg),
        "themes": themes_sorted(corpus, &decks),
        "tag_counts": tag_counts,
        "budget_counts": budget_counts(&decks),
        "bracket_counts": bracket_counts(&decks),
        "savedate_counts": savedate_counts(&decks)
    }))
}

fn commander_directory(
    corpus: &CorpusData,
    budget: Option<&str>,
    theme: Option<&str>,
    salt_min: Option<i64>,
    color: Option<&str>,
    limit: Option<usize>,
) -> ApiResult {
    let color_filter = color.map(|c| c.trim().to_ascii_uppercase()).filter(|c| !c.is_empty());
    if let Some(c) = &color_filter {
        if !["W", "U", "B", "R", "G"].contains(&c.as_str()) {
            return Err(api_err(StatusCode::BAD_REQUEST, "bad_request", &format!("unknown color {c}")));
        }
    }
    let mut rows: Vec<(usize, Value)> = Vec::new();
    for cmd in &corpus.commanders {
        if let Some(c) = &color_filter {
            if !cmd.color_identity.iter().any(|x| x.eq_ignore_ascii_case(c)) {
                continue;
            }
        }
        if let Some(summary) = commander_summary(corpus, cmd, budget, theme, salt_min) {
            rows.push((summary["num_decks"].as_u64().unwrap_or(0) as usize, summary));
        }
    }
    rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1["name"].as_str().cmp(&b.1["name"].as_str())));
    let total = rows.len();
    let mut commanders: Vec<Value> = Vec::new();
    for (idx, (_decks, mut summary)) in rows.into_iter().enumerate() {
        if let Some(obj) = summary.as_object_mut() {
            obj.insert("rank".into(), json!(idx + 1));
        }
        commanders.push(summary);
    }
    if let Some(lim) = limit {
        commanders.truncate(lim);
    }
    Ok(json!({
        "object": "commander_directory",
        "total_commanders": total,
        "commanders": commanders,
        "filters": {"budget": budget, "theme": theme, "salt_min": salt_min, "color": color_filter},
        "attribution": ATTRIBUTION
    }))
}

fn commander_page(
    corpus: &CorpusData,
    input: &str,
    budget: Option<&str>,
    theme: Option<&str>,
    salt_min: Option<i64>,
) -> ApiResult {
    let cmd = resolve_commander(corpus, input)
        .ok_or_else(|| api_err(StatusCode::NOT_FOUND, "not_found", &format!("commander {input} not found")))?;
    let decks = commander_decks(corpus, &cmd.slug, budget, theme);
    let mut stats = compute_card_stats(corpus, &cmd.slug, budget, theme);
    if let Some(min) = salt_min {
        stats.retain(|s| s.salt_score >= min);
    }
    let cardlists = build_cardlists(&stats, None)?;
    let tag_counts = tag_counts_map(corpus, &decks);
    let budgets = budget_counts(&decks);
    let brackets = bracket_counts(&decks);
    let savedates = savedate_counts(&decks);
    let similar = similar_commanders_for(corpus, &cmd.slug, 10)?;
    let tag_arr = themes_sorted(corpus, &decks);
    let cmd_card = corpus
        .cards
        .get(&cmd.card_id)
        .map(commander_card_json)
        .unwrap_or_else(|| json!({"id": cmd.card_id, "name": cmd.name, "slug": cmd.slug}));
    let json_dict = json!({
        "card": cmd_card,
        "cardlists": cardlists,
        "tag_counts": tag_counts.clone(),
        "budget_counts": budgets.clone(),
        "bracket_counts": brackets.clone(),
        "savedate_counts": savedates.clone(),
        "similar": similar.clone()
    });
    Ok(json!({
        "object": "edhrec_page",
        "commander": {
            "id": cmd.id,
            "name": cmd.name,
            "slug": cmd.slug,
            "url": format!("/commanders/{}", cmd.slug),
            "card_id": cmd.card_id,
            "color_identity": cmd.color_identity,
            "themes": tag_arr
        },
        "num_decks": decks.len(),
        "container": {"json_dict": json_dict},
        "tag_counts": tag_counts,
        "budget_counts": budgets,
        "bracket_counts": brackets,
        "savedate_counts": savedates,
        "similar": similar,
        "tabs": tabs_json(&cmd.slug),
        "filters": {"budget": budget, "theme": theme, "salt_min": salt_min},
        "attribution": ATTRIBUTION,
        "fixture_sha256": sha256_hex(FIXTURE_CORPUS.as_bytes())
    }))
}

fn commander_cards(
    corpus: &CorpusData,
    input: &str,
    type_filter: Option<&str>,
    budget: Option<&str>,
    theme: Option<&str>,
    salt_min: Option<i64>,
) -> ApiResult {
    let cmd = resolve_commander(corpus, input)
        .ok_or_else(|| api_err(StatusCode::NOT_FOUND, "not_found", &format!("commander {input} not found")))?;
    let mut stats = compute_card_stats(corpus, &cmd.slug, budget, theme);
    if let Some(min) = salt_min {
        stats.retain(|s| s.salt_score >= min);
    }
    let lists = build_cardlists(&stats, type_filter)?;
    Ok(json!({
        "object": "commander_cards",
        "commander": {"id": cmd.id, "name": cmd.name, "slug": cmd.slug, "url": format!("/commanders/{}", cmd.slug)},
        "filters": {"type": type_filter, "budget": budget, "theme": theme, "salt_min": salt_min},
        "lists": lists,
        "attribution": ATTRIBUTION
    }))
}

fn similar_cards_for(corpus: &CorpusData, card_id: &str, limit: usize) -> Vec<Value> {
    let target_decks: HashSet<&str> = corpus
        .decks
        .iter()
        .filter(|d| d.cards.iter().any(|c| c.card_id == card_id))
        .map(|d| d.id.as_str())
        .collect();
    if target_decks.is_empty() {
        return Vec::new();
    }
    let total = corpus.decks.len();
    let mut items: Vec<(f64, usize, String, String, String, usize)> = Vec::new();
    for cid in &corpus.card_order {
        if cid == card_id {
            continue;
        }
        let Some(card) = corpus.cards.get(cid) else { continue };
        let other: HashSet<&str> = corpus
            .decks
            .iter()
            .filter(|d| d.cards.iter().any(|c| c.card_id == *cid))
            .map(|d| d.id.as_str())
            .collect();
        let intersection = target_decks.intersection(&other).count();
        if intersection == 0 {
            continue;
        }
        let union = target_decks.union(&other).count();
        let score = round4(intersection as f64 / union as f64);
        items.push((score, other.len(), card.name.clone(), card.slug.clone(), card.id.clone(), intersection));
    }
    items.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(Ordering::Equal)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    items.truncate(limit);
    items
        .into_iter()
        .map(|(score, num_decks, name, slug, id, co)| {
            json!({
                "id": id,
                "name": name,
                "slug": slug,
                "url": format!("/cards/{slug}"),
                "image_version": Value::Null,
                "similarity": score,
                "co_decks": co,
                "num_decks": num_decks,
                "potential_decks": total
            })
        })
        .collect()
}

fn commander_vector(corpus: &CorpusData, slug: &str) -> (HashMap<String, f64>, usize) {
    let decks = commander_decks(corpus, slug, None, None);
    if decks.is_empty() {
        return (HashMap::new(), 0);
    }
    let n = decks.len() as f64;
    let mut counts: HashMap<String, f64> = HashMap::new();
    for d in &decks {
        let seen: HashSet<&str> = d.cards.iter().map(|c| c.card_id.as_str()).collect();
        for cid in seen {
            *counts.entry(cid.to_string()).or_default() += 1.0;
        }
    }
    for v in counts.values_mut() {
        *v /= n;
    }
    (counts, decks.len())
}

fn similar_commanders_for(corpus: &CorpusData, slug: &str, limit: usize) -> std::result::Result<Vec<Value>, ApiError> {
    let target_cmd = resolve_commander(corpus, slug)
        .ok_or_else(|| api_err(StatusCode::NOT_FOUND, "not_found", &format!("commander {slug} not found")))?;
    let (target_vec, _target_n) = commander_vector(corpus, &target_cmd.slug);
    let target_norm: f64 = target_vec.values().map(|v| v * v).sum::<f64>().sqrt();
    let mut items: Vec<(f64, usize, String, String, String, Vec<String>)> = Vec::new();
    for cmd in &corpus.commanders {
        if cmd.slug == target_cmd.slug {
            continue;
        }
        let (vec, n) = commander_vector(corpus, &cmd.slug);
        let norm: f64 = vec.values().map(|v| v * v).sum::<f64>().sqrt();
        let dot: f64 = target_vec
            .iter()
            .map(|(k, v)| v * vec.get(k).unwrap_or(&0.0))
            .sum();
        let sim = if target_norm > 0.0 && norm > 0.0 {
            round4(dot / (target_norm * norm))
        } else {
            0.0
        };
        if sim <= 0.0 {
            continue;
        }
        items.push((sim, n, cmd.name.clone(), cmd.slug.clone(), cmd.id.clone(), cmd.color_identity.clone()));
    }
    items.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(Ordering::Equal)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    items.truncate(limit);
    Ok(items
        .into_iter()
        .map(|(sim, num_decks, name, slug, id, ci)| {
            json!({
                "id": id,
                "name": name,
                "slug": slug,
                "url": format!("/commanders/{slug}"),
                "image_version": Value::Null,
                "similarity": sim,
                "num_decks": num_decks,
                "color_identity": ci
            })
        })
        .collect())
}

fn similar_cards_response(corpus: &CorpusData, input: &str, limit: usize) -> ApiResult {
    let card = resolve_card(corpus, input)
        .ok_or_else(|| api_err(StatusCode::NOT_FOUND, "not_found", &format!("card {input} not found")))?;
    Ok(json!({
        "object": "similar_cards",
        "card": {"id": card.id, "name": card.name, "slug": card.slug, "url": format!("/cards/{}", card.slug)},
        "similar": similar_cards_for(corpus, &card.id, limit),
        "metric": "jaccard_cooccurrence",
        "attribution": ATTRIBUTION
    }))
}

fn similar_commanders_response(corpus: &CorpusData, input: &str, limit: usize) -> ApiResult {
    let cmd = resolve_commander(corpus, input)
        .ok_or_else(|| api_err(StatusCode::NOT_FOUND, "not_found", &format!("commander {input} not found")))?;
    Ok(json!({
        "object": "similar_commanders",
        "commander": {"id": cmd.id, "name": cmd.name, "slug": cmd.slug, "url": format!("/commanders/{}", cmd.slug)},
        "similar": similar_commanders_for(corpus, &cmd.slug, limit)?,
        "metric": "cosine_card_frequency",
        "attribution": ATTRIBUTION
    }))
}

fn card_page(corpus: &CorpusData, input: &str, limit: usize) -> ApiResult {
    let card = resolve_card(corpus, input)
        .ok_or_else(|| api_err(StatusCode::NOT_FOUND, "not_found", &format!("card {input} not found")))?;
    let mut commanders: Vec<(i64, Value)> = Vec::new();
    for cmd in &corpus.commanders {
        let decks = commander_decks(corpus, &cmd.slug, None, None);
        let num = decks.iter().filter(|d| d.cards.iter().any(|c| c.card_id == card.id)).count() as i64;
        if num == 0 {
            continue;
        }
        let stats = compute_card_stats(corpus, &cmd.slug, None, None);
        let Some(stat) = stats.iter().find(|s| s.card.id == card.id) else { continue };
        commanders.push((
            num,
            json!({
                "id": cmd.id,
                "name": cmd.name,
                "slug": cmd.slug,
                "url": format!("/commanders/{}", cmd.slug),
                "num_decks": num,
                "potential_decks": stat.potential_decks,
                "inclusion": round4(stat.inclusion),
                "synergy": stat.synergy,
                "lift": stat.lift
            }),
        ));
    }
    commanders.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1["name"].as_str().cmp(&b.1["name"].as_str())));
    let similar = similar_cards_for(corpus, &card.id, limit);
    let decks: Vec<String> = corpus
        .decks
        .iter()
        .filter(|d| d.cards.iter().any(|c| c.card_id == card.id))
        .map(|d| d.id.clone())
        .collect();
    Ok(json!({
        "object": "card_page",
        "card": card_base_json(card),
        "url": format!("/cards/{}", card.slug),
        "salt_score": card_salt_score(card),
        "tags": card_tags(card),
        "category": card_category(card),
        "commanders": commanders.into_iter().map(|(_, v)| v).collect::<Vec<_>>(),
        "similar_cards": similar,
        "decks": decks,
        "attribution": ATTRIBUTION,
        "fixture_sha256": sha256_hex(FIXTURE_CORPUS.as_bytes())
    }))
}

fn average_deck(
    corpus: &CorpusData,
    input: &str,
    budget: Option<&str>,
    theme: Option<&str>,
    salt_min: Option<i64>,
) -> ApiResult {
    let cmd = resolve_commander(corpus, input)
        .ok_or_else(|| api_err(StatusCode::NOT_FOUND, "not_found", &format!("commander {input} not found")))?;
    let decks = commander_decks(corpus, &cmd.slug, budget, theme);
    let mut stats = compute_card_stats(corpus, &cmd.slug, budget, theme);
    if let Some(min) = salt_min {
        stats.retain(|s| s.salt_score >= min);
    }
    let mut chosen: Vec<&CardStat> = stats.iter().filter(|s| s.inclusion >= 0.5).collect();
    chosen.sort_by(|a, b| {
        b.inclusion
            .partial_cmp(&a.inclusion)
            .unwrap_or(Ordering::Equal)
            .then_with(|| b.avg_quantity.partial_cmp(&a.avg_quantity).unwrap_or(Ordering::Equal))
            .then_with(|| a.card.name.cmp(&b.card.name))
    });
    let mut entries: Vec<Value> = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    let mut total_cards: i64 = 0;
    for stat in chosen {
        if total_cards >= 99 {
            break;
        }
        let mut qty = stat.avg_quantity.round() as i64;
        if qty < 1 {
            qty = 1;
        }
        if total_cards + qty > 99 {
            qty = 99 - total_cards;
        }
        if qty <= 0 {
            break;
        }
        total_cards += qty;
        lines.push(format!("{qty} {}", stat.card.name));
        entries.push(json!({
            "name": stat.card.name,
            "slug": stat.card.slug,
            "url": format!("/cards/{}", stat.card.slug),
            "qty": qty,
            "average_quantity": stat.avg_quantity,
            "inclusion": round4(stat.inclusion),
            "num_decks": stat.num_decks,
            "potential_decks": stat.potential_decks,
            "type_line": stat.card.type_line,
            "category": stat.category
        }));
    }
    Ok(json!({
        "object": "average_deck",
        "commander": {"id": cmd.id, "name": cmd.name, "slug": cmd.slug, "url": format!("/commanders/{}", cmd.slug)},
        "deck_count": decks.len(),
        "inclusion_threshold": 0.5,
        "total_cards": total_cards,
        "cards": entries,
        "decklist": lines.join("\n"),
        "filters": {"budget": budget, "theme": theme, "salt_min": salt_min},
        "attribution": ATTRIBUTION
    }))
}

fn tag_list(corpus: &CorpusData, commander: Option<&str>) -> ApiResult {
    let deck_refs: Vec<&Deck> = if let Some(input) = commander {
        let cmd = resolve_commander(corpus, input)
            .ok_or_else(|| api_err(StatusCode::NOT_FOUND, "not_found", &format!("commander {input} not found")))?;
        commander_decks(corpus, &cmd.slug, None, None)
    } else {
        corpus.decks.iter().collect()
    };
    let counts = tag_counts_map(corpus, &deck_refs);
    let mut items: Vec<Value> = Vec::new();
    for (tag, _) in TAG_RULES {
        let n = counts.get(*tag).copied().unwrap_or(0);
        if n == 0 {
            continue;
        }
        let num_cards = corpus.cards.values().filter(|c| card_tags(c).contains(tag)).count();
        items.push(json!({
            "tag": tag,
            "slug": slugify(tag),
            "url": format!("/tags/{}", slugify(tag)),
            "num_decks": n,
            "num_cards": num_cards
        }));
    }
    items.sort_by(|a, b| {
        b["num_decks"]
            .as_i64()
            .cmp(&a["num_decks"].as_i64())
            .then_with(|| a["tag"].as_str().cmp(&b["tag"].as_str()))
    });
    Ok(json!({
        "object": "tag_list",
        "total_tags": items.len(),
        "tags": items,
        "commander": commander,
        "attribution": ATTRIBUTION
    }))
}

fn tag_page(corpus: &CorpusData, input: &str) -> ApiResult {
    let tag = resolve_tag(input)
        .ok_or_else(|| api_err(StatusCode::NOT_FOUND, "not_found", &format!("tag {input} not found")))?;
    let total_decks = corpus.decks.len();
    let decks: Vec<&Deck> = corpus.decks.iter().filter(|d| deck_has_tag(d, corpus, tag)).collect();
    let cards: Vec<Value> = corpus
        .card_order
        .iter()
        .filter_map(|id| corpus.cards.get(id))
        .filter(|c| card_tags(c).contains(&tag))
        .map(|c| {
            let num = corpus.decks.iter().filter(|d| d.cards.iter().any(|dc| dc.card_id == c.id)).count();
            json!({
                "id": c.id,
                "name": c.name,
                "slug": c.slug,
                "url": format!("/cards/{}", c.slug),
                "type_line": c.type_line,
                "num_decks": num,
                "potential_decks": total_decks,
                "salt_score": card_salt_score(c),
                "tags": card_tags(c)
            })
        })
        .collect();
    let mut commanders: Vec<Value> = Vec::new();
    for cmd in &corpus.commanders {
        let all = commander_decks(corpus, &cmd.slug, None, None);
        let num = all.iter().filter(|d| deck_has_tag(d, corpus, tag)).count();
        if num > 0 {
            commanders.push(json!({
                "name": cmd.name,
                "slug": cmd.slug,
                "url": format!("/commanders/{}", cmd.slug),
                "num_decks": num,
                "potential_decks": all.len()
            }));
        }
    }
    commanders.sort_by(|a, b| {
        b["num_decks"]
            .as_i64()
            .cmp(&a["num_decks"].as_i64())
            .then_with(|| a["name"].as_str().cmp(&b["name"].as_str()))
    });
    Ok(json!({
        "object": "tag_page",
        "tag": tag,
        "slug": slugify(tag),
        "url": format!("/tags/{}", slugify(tag)),
        "num_decks": decks.len(),
        "potential_decks": total_decks,
        "num_cards": cards.len(),
        "cards": cards,
        "commanders": commanders,
        "attribution": ATTRIBUTION
    }))
}

fn commander_counts_response(
    corpus: &CorpusData,
    input: &str,
    kind: &str,
    budget: Option<&str>,
    theme: Option<&str>,
) -> ApiResult {
    let cmd = resolve_commander(corpus, input)
        .ok_or_else(|| api_err(StatusCode::NOT_FOUND, "not_found", &format!("commander {input} not found")))?;
    let decks = commander_decks(corpus, &cmd.slug, budget, theme);
    let commander = json!({"id": cmd.id, "name": cmd.name, "slug": cmd.slug, "url": format!("/commanders/{}", cmd.slug)});
    let filters = json!({"budget": budget, "theme": theme});
    Ok(match kind {
        "tags" => json!({"object": "commander_tags", "commander": commander, "tag_counts": tag_counts_map(corpus, &decks), "themes": themes_sorted(corpus, &decks), "num_decks": decks.len(), "filters": filters}),
        "budgets" => json!({"object": "commander_budgets", "commander": commander, "budget_counts": budget_counts(&decks), "num_decks": decks.len(), "filters": filters}),
        "brackets" => json!({"object": "commander_brackets", "commander": commander, "bracket_counts": bracket_counts(&decks), "num_decks": decks.len(), "filters": filters}),
        "savedates" => json!({"object": "commander_savedates", "commander": commander, "savedate_counts": savedate_counts(&decks), "num_decks": decks.len(), "filters": filters}),
        _ => unreachable!(),
    })
}

fn deck_summary_json(corpus: &CorpusData, deck: &Deck) -> Value {
    let commander_name = corpus
        .commanders
        .iter()
        .find(|c| c.slug == deck.commander_slug)
        .map(|c| c.name.clone())
        .unwrap_or_else(|| deck.commander_slug.clone());
    let card_count: i64 = deck.cards.iter().map(|c| c.qty).sum();
    let tags: Vec<&str> = TAG_RULES
        .iter()
        .filter(|(tag, _)| deck_has_tag(deck, corpus, tag))
        .map(|(tag, _)| *tag)
        .collect();
    json!({
        "id": deck.id,
        "name": deck.name,
        "url": format!("/decks/{}", deck.id),
        "commander": deck.commander_slug,
        "commander_name": commander_name,
        "commander_url": format!("/commanders/{}", deck.commander_slug),
        "saved_at": deck.saved_at,
        "bracket": deck.bracket,
        "budget_usd": deck.budget_usd,
        "budget_band": budget_band(deck.budget_usd),
        "card_count": card_count,
        "distinct_cards": deck.cards.len(),
        "salt_score": deck_salt_score(deck, corpus),
        "tags": tags,
        "source": deck.source
    })
}

fn deck_page(corpus: &CorpusData, id: &str) -> ApiResult {
    let deck = corpus
        .decks
        .iter()
        .find(|d| d.id == id)
        .ok_or_else(|| api_err(StatusCode::NOT_FOUND, "not_found", &format!("deck {id} not found")))?;
    let mut cards: Vec<Value> = Vec::new();
    let mut computed_price = 0.0;
    for dc in &deck.cards {
        let Some(card) = corpus.cards.get(&dc.card_id) else { continue };
        computed_price += card.price_usd * dc.qty as f64;
        cards.push(json!({
            "name": card.name,
            "slug": card.slug,
            "url": format!("/cards/{}", card.slug),
            "qty": dc.qty,
            "type_line": card.type_line,
            "mana_cost": card.mana_cost,
            "cmc": card.cmc,
            "price_usd": card.price_usd,
            "salt_score": card_salt_score(card),
            "tags": card_tags(card),
            "category": card_category(card)
        }));
    }
    cards.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Ok(json!({
        "object": "deck_page",
        "deck": deck_summary_json(corpus, deck),
        "cards": cards,
        "total_price_usd": round2(computed_price),
        "attribution": ATTRIBUTION,
        "fixture_sha256": sha256_hex(FIXTURE_CORPUS.as_bytes())
    }))
}

fn decks_value(
    corpus: &CorpusData,
    commander: Option<&str>,
    budget: Option<&str>,
    theme: Option<&str>,
) -> ApiResult {
    let commander_slug = if let Some(input) = commander {
        let cmd = resolve_commander(corpus, input)
            .ok_or_else(|| api_err(StatusCode::NOT_FOUND, "not_found", &format!("commander {input} not found")))?;
        Some(cmd.slug.clone())
    } else {
        None
    };
    let mut decks: Vec<&Deck> = corpus
        .decks
        .iter()
        .filter(|d| commander_slug.as_ref().map(|s| &d.commander_slug == s).unwrap_or(true) && deck_matches(d, corpus, budget, theme))
        .collect();
    decks.sort_by(|a, b| (b.saved_at.as_str(), a.id.as_str()).cmp(&(a.saved_at.as_str(), b.id.as_str())));
    let summaries: Vec<Value> = decks.iter().map(|d| deck_summary_json(corpus, d)).collect();
    let by_commander: BTreeMap<String, i64> =
        decks.iter().fold(BTreeMap::new(), |mut acc, d| {
            *acc.entry(d.commander_slug.clone()).or_default() += 1;
            acc
        });
    let agg_tags = tag_counts_map(corpus, &decks);
    Ok(json!({
        "object": "deck_aggregation",
        "total_decks": decks.len(),
        "decks": summaries,
        "aggregate": {
            "by_commander": by_commander,
            "budget_counts": budget_counts(&decks),
            "bracket_counts": bracket_counts(&decks),
            "tag_counts": agg_tags
        },
        "commander": commander_slug,
        "filters": {"budget": budget, "theme": theme},
        "attribution": ATTRIBUTION
    }))
}

fn top_cards_value(corpus: &CorpusData, limit: usize) -> ApiResult {
    let total = corpus.decks.len();
    let mut rows: Vec<(usize, f64, Value)> = Vec::new();
    for id in &corpus.card_order {
        let Some(card) = corpus.cards.get(id) else { continue };
        let num = corpus.decks.iter().filter(|d| d.cards.iter().any(|c| c.card_id == *id)).count();
        if num == 0 {
            continue;
        }
        let inclusion = if total > 0 { round4(num as f64 / total as f64) } else { 0.0 };
        rows.push((
            num,
            inclusion,
            json!({
                "id": card.id,
                "name": card.name,
                "slug": card.slug,
                "url": format!("/cards/{}", card.slug),
                "type_line": card.type_line,
                "category": card_category(card),
                "num_decks": num,
                "potential_decks": total,
                "inclusion": inclusion,
                "salt_score": card_salt_score(card),
                "tags": card_tags(card)
            }),
        ));
    }
    rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.partial_cmp(&a.1).unwrap_or(Ordering::Equal)).then_with(|| a.2["name"].as_str().cmp(&b.2["name"].as_str())));
    rows.truncate(limit);
    Ok(json!({
        "object": "top_cards",
        "total_cards": rows.len(),
        "cards": rows.into_iter().map(|(_, _, v)| v).collect::<Vec<_>>(),
        "attribution": ATTRIBUTION
    }))
}

fn high_synergy_value(
    corpus: &CorpusData,
    commander: Option<&str>,
    budget: Option<&str>,
    theme: Option<&str>,
    salt_min: Option<i64>,
    limit: usize,
) -> ApiResult {
    let mut rows: Vec<(f64, i64, String, Value)> = Vec::new();
    let commanders: Vec<&Commander> = if let Some(input) = commander {
        let cmd = resolve_commander(corpus, input)
            .ok_or_else(|| api_err(StatusCode::NOT_FOUND, "not_found", &format!("commander {input} not found")))?;
        vec![cmd]
    } else {
        corpus.commanders.iter().collect()
    };
    for cmd in commanders {
        let mut stats = compute_card_stats(corpus, &cmd.slug, budget, theme);
        if let Some(min) = salt_min {
            stats.retain(|s| s.salt_score >= min);
        }
        for stat in stats {
            let mut entry = card_entry_json(&stat);
            if let Some(obj) = entry.as_object_mut() {
                obj.insert("commander".into(), json!({"name": cmd.name, "slug": cmd.slug, "url": format!("/commanders/{}", cmd.slug)}));
            }
            rows.push((stat.synergy, stat.num_decks, stat.card.name.clone(), entry));
        }
    }
    rows.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(Ordering::Equal)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    rows.truncate(limit);
    Ok(json!({
        "object": "high_synergy",
        "commander": commander,
        "filters": {"budget": budget, "theme": theme, "salt_min": salt_min},
        "total_items": rows.len(),
        "items": rows.into_iter().map(|(_, _, _, v)| v).collect::<Vec<_>>(),
        "attribution": ATTRIBUTION
    }))
}

fn combos_value(corpus: &CorpusData, limit: usize) -> ApiResult {
    let total = corpus.decks.len() as f64;
    if total == 0.0 {
        return Ok(json!({"object": "combos", "total_items": 0, "items": [], "attribution": ATTRIBUTION}));
    }
    let mut card_decks: HashMap<&str, HashSet<&str>> = HashMap::new();
    for d in &corpus.decks {
        for dc in &d.cards {
            card_decks.entry(dc.card_id.as_str()).or_default().insert(d.id.as_str());
        }
    }
    let ids: Vec<&str> = corpus.card_order.iter().map(|s| s.as_str()).filter(|id| card_decks.contains_key(id)).collect();
    let mut pairs: Vec<(f64, usize, String, String, f64, usize, String, String)> = Vec::new();
    for i in 0..ids.len() {
        for j in (i + 1)..ids.len() {
            let a = ids[i];
            let b = ids[j];
            let Some(set_a) = card_decks.get(a) else { continue };
            let Some(set_b) = card_decks.get(b) else { continue };
            let co = set_a.intersection(set_b).count();
            if co < 2 {
                continue;
            }
            let rate_a = set_a.len() as f64 / total;
            let rate_b = set_b.len() as f64 / total;
            let co_rate = co as f64 / total;
            let expected = rate_a * rate_b;
            let synergy = round4(co_rate - expected);
            if synergy <= 0.0 || expected <= 0.0 {
                continue;
            }
            let lift = round4(co_rate / expected);
            let card_a = &corpus.cards[a];
            let card_b = &corpus.cards[b];
            pairs.push((synergy, co, card_a.name.clone(), card_b.name.clone(), lift, set_a.len(), card_a.slug.clone(), card_b.slug.clone()));
        }
    }
    pairs.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(Ordering::Equal)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.2.cmp(&b.2))
            .then_with(|| a.3.cmp(&b.3))
    });
    let total_items = pairs.len();
    pairs.truncate(limit);
    let items: Vec<Value> = pairs
        .into_iter()
        .map(|(synergy, co, name_a, name_b, lift, _decks_a, slug_a, slug_b)| {
            json!({
                "cards": [
                    {"name": name_a, "slug": slug_a, "url": format!("/cards/{slug_a}")},
                    {"name": name_b, "slug": slug_b, "url": format!("/cards/{slug_b}")}
                ],
                "co_decks": co,
                "synergy": synergy,
                "lift": lift
            })
        })
        .collect();
    Ok(json!({
        "object": "combos",
        "total_items": total_items,
        "items": items,
        "metric": "cooccurrence_synergy",
        "attribution": ATTRIBUTION
    }))
}

fn search_response(corpus: &CorpusData, q: &str) -> ApiResult {
    let needle = q.trim().to_lowercase();
    if needle.is_empty() {
        return Err(api_err(StatusCode::BAD_REQUEST, "bad_query", "q is required"));
    }
    let cards: Vec<Value> = corpus
        .card_order
        .iter()
        .filter_map(|id| corpus.cards.get(id))
        .filter(|c| c.name.to_lowercase().contains(&needle) || c.type_line.to_lowercase().contains(&needle))
        .map(|c| {
            json!({
                "id": c.id,
                "name": c.name,
                "slug": c.slug,
                "url": format!("/cards/{}", c.slug),
                "type_line": c.type_line,
                "mana_cost": c.mana_cost,
                "cmc": c.cmc,
                "color_identity": c.color_identity
            })
        })
        .collect();
    let commanders: Vec<Value> = corpus
        .commanders
        .iter()
        .filter(|c| c.name.to_lowercase().contains(&needle))
        .map(|c| {
            json!({
                "id": c.id,
                "name": c.name,
                "slug": c.slug,
                "url": format!("/commanders/{}", c.slug),
                "color_identity": c.color_identity
            })
        })
        .collect();
    let total = cards.len() + commanders.len();
    Ok(json!({
        "object": "search_results",
        "query": q,
        "total": total,
        "cards": cards,
        "commanders": commanders,
        "attribution": ATTRIBUTION
    }))
}

fn autocomplete_response(corpus: &CorpusData, q: &str) -> ApiResult {
    let needle = q.trim().to_lowercase();
    if needle.is_empty() {
        return Err(api_err(StatusCode::BAD_REQUEST, "bad_query", "q is required"));
    }
    let mut names: Vec<String> = corpus
        .cards
        .values()
        .filter(|c| c.name.to_lowercase().contains(&needle))
        .map(|c| c.name.clone())
        .chain(corpus.commanders.iter().filter(|c| c.name.to_lowercase().contains(&needle)).map(|c| c.name.clone()))
        .collect();
    names.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| a.cmp(b)));
    names.dedup();
    names.truncate(20);
    Ok(json!({"object": "autocomplete", "query": q, "total": names.len(), "data": names}))
}

// ---------------------------------------------------------------------------
// HTTP
// ---------------------------------------------------------------------------

fn wants_html(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.to_ascii_lowercase().contains("text/html"))
        .unwrap_or(false)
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
    json_status(StatusCode::NOT_FOUND, error_json(404, "not_found", &format!("no route or asset for /{normalized}")))
}

fn bytes_response(mime: &str, bytes: Vec<u8>) -> Response {
    let mut response = (StatusCode::OK, bytes).into_response();
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_str(mime).unwrap_or(HeaderValue::from_static("application/octet-stream")));
    response
}

fn index_html_response() -> Response {
    ui_response("/")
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

fn api_err_anyhow(e: ApiError) -> anyhow::Error {
    let (status, Json(value)) = e;
    anyhow!("HTTP {}: {}", status.as_u16(), value)
}

fn api_anyhow(result: ApiResult) -> Result<Value> {
    result.map_err(api_err_anyhow)
}

fn corpus_api(db: &Db, f: impl FnOnce(&CorpusData) -> ApiResult) -> Response {
    let result = (|| -> ApiResult {
        let conn = db.lock().map_err(|e| db_err_status(e.to_string()))?;
        let corpus = load_corpus(&conn).map_err(|e| db_err_status(e.to_string()))?;
        f(&corpus)
    })();
    api_response(result)
}

fn qget<'a>(q: &'a HashMap<String, String>, key: &str) -> Option<&'a str> {
    q.get(key).map(|s| s.as_str()).filter(|s| !s.trim().is_empty())
}

fn parse_salt_min(input: Option<&str>) -> std::result::Result<Option<i64>, ApiError> {
    match input {
        None => Ok(None),
        Some(s) => {
            let v: i64 = s
                .trim()
                .parse()
                .map_err(|_| api_err(StatusCode::BAD_REQUEST, "bad_request", "salt_min must be an integer"))?;
            if v < 0 {
                return Err(api_err(StatusCode::BAD_REQUEST, "bad_request", "salt_min must be >= 0"));
            }
            Ok(Some(v))
        }
    }
}

fn parse_limit(q: &HashMap<String, String>, default: usize) -> std::result::Result<usize, ApiError> {
    match qget(q, "limit") {
        None => Ok(default),
        Some(s) => {
            let v: usize = s
                .trim()
                .parse()
                .map_err(|_| api_err(StatusCode::BAD_REQUEST, "bad_request", "limit must be a positive integer"))?;
            if v == 0 || v > 100 {
                return Err(api_err(StatusCode::BAD_REQUEST, "bad_request", "limit must be 1..100"));
            }
            Ok(v)
        }
    }
}

fn parse_query_filters(q: &HashMap<String, String>) -> std::result::Result<(Option<&'static str>, Option<&'static str>, Option<i64>), ApiError> {
    let budget = normalize_budget(qget(q, "budget"))?;
    let theme = normalize_theme(qget(q, "theme"))?;
    let salt = parse_salt_min(qget(q, "salt_min"))?;
    Ok((budget, theme, salt))
}

fn router(db: Db) -> Router {
    Router::new()
        .route("/healthz", get(http_healthz))
        .route("/provenance", get(http_provenance))
        .route("/stats", get(http_stats))
        .route("/commanders", get(http_commanders))
        .route("/commanders/{slug}", get(http_commander))
        .route("/commanders/{slug}/cards", get(http_commander_cards))
        .route("/commanders/{slug}/cards/{kind}", get(http_commander_cards_type))
        .route("/commanders/{slug}/decks", get(http_commander_decks))
        .route("/commanders/{slug}/tags", get(http_commander_tags))
        .route("/commanders/{slug}/budgets", get(http_commander_budgets))
        .route("/commanders/{slug}/brackets", get(http_commander_brackets))
        .route("/commanders/{slug}/savedates", get(http_commander_savedates))
        .route("/commanders/{slug}/similar", get(http_commander_similar))
        .route("/commanders/{slug}/average-deck", get(http_average_deck))
        .route("/commanders/{slug}/high-synergy", get(http_commander_high_synergy))
        .route("/commanders/{slug}/tabs", get(http_commander_tabs))
        .route("/pages/commanders/{file}", get(http_page_commander))
        .route("/pages/cards/{file}", get(http_page_card))
        .route("/cards/{slug}", get(http_card))
        .route("/cards/{slug}/similar", get(http_card_similar))
        .route("/decks", get(http_decks))
        .route("/decks/{id}", get(http_deck))
        .route("/tags", get(http_tags))
        .route("/tags/{tag}", get(http_tag))
        .route("/top", get(http_top))
        .route("/top/cards", get(http_top_cards))
        .route("/top/commanders", get(http_top_commanders))
        .route("/high-synergy", get(http_high_synergy))
        .route("/combos", get(http_combos))
        .route("/search", get(http_search))
        .route("/autocomplete", get(http_autocomplete))
        .route("/", get(http_ui))
        .route("/{*path}", get(http_ui_asset))
        .with_state(db)
}

async fn http_healthz(State(db): State<Db>) -> Json<Value> {
    let conn = db.lock().unwrap();
    let cards: i64 = conn.query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0)).unwrap_or(0);
    let commanders: i64 = conn.query_row("SELECT COUNT(*) FROM commanders", [], |r| r.get(0)).unwrap_or(0);
    let decks: i64 = conn.query_row("SELECT COUNT(*) FROM decks", [], |r| r.get(0)).unwrap_or(0);
    Json(health_payload(
        PORT_ID,
        json!({
            "cards": cards,
            "commanders": commanders,
            "decks": decks,
            "routes": ROUTE_COUNT,
            "ui_assets": port_ui::asset_count() + CrateAssets::iter().count(),
            "fixture_sha256": sha256_hex(FIXTURE_CORPUS.as_bytes())
        }),
    ))
}

async fn http_provenance(State(db): State<Db>, headers: HeaderMap) -> Response {
    if wants_html(&headers) {
        return index_html_response();
    }
    let result = (|| -> Result<Value> {
        let conn = db.lock().unwrap();
        provenance_value(&conn)
    })();
    match result {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => json_status(StatusCode::INTERNAL_SERVER_ERROR, error_json(500, "internal_error", &e.to_string())),
    }
}

async fn http_stats(State(db): State<Db>) -> Response {
    let result = (|| -> Result<Value> {
        let conn = db.lock().unwrap();
        let corpus = load_corpus(&conn)?;
        stats_value(&corpus, &conn)
    })();
    match result {
        Ok(v) => json_status(StatusCode::OK, v),
        Err(e) => json_status(StatusCode::INTERNAL_SERVER_ERROR, error_json(500, "internal_error", &e.to_string())),
    }
}

async fn http_commanders(State(db): State<Db>, Query(q): Query<HashMap<String, String>>, headers: HeaderMap) -> Response {
    if wants_html(&headers) {
        return index_html_response();
    }
    corpus_api(&db, |corpus| {
        let (budget, theme, salt) = parse_query_filters(&q)?;
        commander_directory(corpus, budget, theme, salt, qget(&q, "color"), parse_limit(&q, 100).ok())
    })
}

async fn http_commander(
    State(db): State<Db>,
    AxPath(slug): AxPath<String>,
    Query(q): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    if wants_html(&headers) {
        return index_html_response();
    }
    corpus_api(&db, |corpus| {
        let (budget, theme, salt) = parse_query_filters(&q)?;
        commander_page(corpus, &slug, budget, theme, salt)
    })
}

async fn http_commander_cards(
    State(db): State<Db>,
    AxPath(slug): AxPath<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let type_filter = qget(&q, "type").or_else(|| qget(&q, "cardlist")).map(|s| s.to_string());
    corpus_api(&db, |corpus| {
        let (budget, theme, salt) = parse_query_filters(&q)?;
        commander_cards(corpus, &slug, type_filter.as_deref(), budget, theme, salt)
    })
}

async fn http_commander_cards_type(
    State(db): State<Db>,
    AxPath((slug, kind)): AxPath<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    corpus_api(&db, |corpus| {
        let (budget, theme, salt) = parse_query_filters(&q)?;
        commander_cards(corpus, &slug, Some(&kind), budget, theme, salt)
    })
}

async fn http_commander_decks(
    State(db): State<Db>,
    AxPath(slug): AxPath<String>,
    Query(q): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    if wants_html(&headers) {
        return index_html_response();
    }
    corpus_api(&db, |corpus| {
        let (budget, theme, _) = parse_query_filters(&q)?;
        decks_value(corpus, Some(&slug), budget, theme)
    })
}

async fn http_commander_tags(
    State(db): State<Db>,
    AxPath(slug): AxPath<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    corpus_api(&db, |corpus| {
        let (budget, theme, _) = parse_query_filters(&q)?;
        commander_counts_response(corpus, &slug, "tags", budget, theme)
    })
}
async fn http_commander_budgets(
    State(db): State<Db>,
    AxPath(slug): AxPath<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    corpus_api(&db, |corpus| {
        let (budget, theme, _) = parse_query_filters(&q)?;
        commander_counts_response(corpus, &slug, "budgets", budget, theme)
    })
}
async fn http_commander_brackets(
    State(db): State<Db>,
    AxPath(slug): AxPath<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    corpus_api(&db, |corpus| {
        let (budget, theme, _) = parse_query_filters(&q)?;
        commander_counts_response(corpus, &slug, "brackets", budget, theme)
    })
}
async fn http_commander_savedates(
    State(db): State<Db>,
    AxPath(slug): AxPath<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    corpus_api(&db, |corpus| {
        let (budget, theme, _) = parse_query_filters(&q)?;
        commander_counts_response(corpus, &slug, "savedates", budget, theme)
    })
}
async fn http_commander_similar(State(db): State<Db>, AxPath(slug): AxPath<String>, Query(q): Query<HashMap<String, String>>) -> Response {
    corpus_api(&db, |corpus| {
        let limit = parse_limit(&q, 10)?;
        similar_commanders_response(corpus, &slug, limit)
    })
}

async fn http_average_deck(
    State(db): State<Db>,
    AxPath(slug): AxPath<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let format = qget(&q, "format").unwrap_or("json").to_string();
    let result = (|| -> ApiResult {
        let conn = db.lock().map_err(|e| db_err_status(e.to_string()))?;
        let corpus = load_corpus(&conn).map_err(|e| db_err_status(e.to_string()))?;
        let (budget, theme, salt) = parse_query_filters(&q)?;
        let value = average_deck(&corpus, &slug, budget, theme, salt)?;
        if format.eq_ignore_ascii_case("decklist") || format.eq_ignore_ascii_case("txt") {
            return Ok(json!({"__text__": value["decklist"].as_str().unwrap_or("")}));
        }
        if !(format.eq_ignore_ascii_case("json")) {
            return Err(api_err(StatusCode::BAD_REQUEST, "bad_request", &format!("unknown format {format}")));
        }
        Ok(value)
    })();
    match result {
        Ok(v) => {
            if let Some(text) = v.get("__text__").and_then(|x| x.as_str()) {
                let mut response = (StatusCode::OK, text.to_string()).into_response();
                response.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain; charset=utf-8"));
                return response;
            }
            let _ = v;
            json_status(StatusCode::OK, v)
        }
        Err(e) => api_response(Err(e)),
    }
}

async fn http_commander_high_synergy(
    State(db): State<Db>,
    AxPath(slug): AxPath<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    corpus_api(&db, |corpus| {
        let cmd = resolve_commander(corpus, &slug)
            .ok_or_else(|| api_err(StatusCode::NOT_FOUND, "not_found", &format!("commander {slug} not found")))?;
        let (budget, theme, salt) = parse_query_filters(&q)?;
        let limit = parse_limit(&q, 10)?;
        high_synergy_value(corpus, Some(&cmd.slug), budget, theme, salt, limit)
    })
}

async fn http_commander_tabs(State(db): State<Db>, AxPath(slug): AxPath<String>) -> Response {
    corpus_api(&db, |corpus| {
        let cmd = resolve_commander(corpus, &slug)
            .ok_or_else(|| api_err(StatusCode::NOT_FOUND, "not_found", &format!("commander {slug} not found")))?;
        Ok(tabs_json(&cmd.slug))
    })
}

async fn http_page_commander(State(db): State<Db>, AxPath(file): AxPath<String>) -> Response {
    let Some(slug) = file.strip_suffix(".json") else {
        return json_status(StatusCode::NOT_FOUND, error_json(404, "not_found", "expected {slug}.json"));
    };
    let slug = slug.to_string();
    corpus_api(&db, move |corpus| commander_page(corpus, &slug, None, None, None))
}

async fn http_page_card(State(db): State<Db>, AxPath(file): AxPath<String>) -> Response {
    let Some(slug) = file.strip_suffix(".json") else {
        return json_status(StatusCode::NOT_FOUND, error_json(404, "not_found", "expected {slug}.json"));
    };
    let slug = slug.to_string();
    corpus_api(&db, move |corpus| card_page(corpus, &slug, 10))
}

async fn http_card(State(db): State<Db>, AxPath(slug): AxPath<String>, Query(q): Query<HashMap<String, String>>, headers: HeaderMap) -> Response {
    if wants_html(&headers) {
        return index_html_response();
    }
    corpus_api(&db, |corpus| {
        let limit = parse_limit(&q, 10)?;
        card_page(corpus, &slug, limit)
    })
}

async fn http_card_similar(State(db): State<Db>, AxPath(slug): AxPath<String>, Query(q): Query<HashMap<String, String>>) -> Response {
    corpus_api(&db, |corpus| {
        let limit = parse_limit(&q, 10)?;
        similar_cards_response(corpus, &slug, limit)
    })
}

async fn http_decks(State(db): State<Db>, Query(q): Query<HashMap<String, String>>, headers: HeaderMap) -> Response {
    if wants_html(&headers) {
        return index_html_response();
    }
    let commander = qget(&q, "commander").map(|s| s.to_string());
    corpus_api(&db, move |corpus| {
        let (budget, theme, _) = parse_query_filters(&q)?;
        decks_value(corpus, commander.as_deref(), budget, theme)
    })
}

async fn http_deck(State(db): State<Db>, AxPath(id): AxPath<String>, headers: HeaderMap) -> Response {
    if wants_html(&headers) {
        return index_html_response();
    }
    corpus_api(&db, |corpus| deck_page(corpus, &id))
}

async fn http_tags(State(db): State<Db>, Query(q): Query<HashMap<String, String>>, headers: HeaderMap) -> Response {
    if wants_html(&headers) {
        return index_html_response();
    }
    let commander = qget(&q, "commander").map(|s| s.to_string());
    corpus_api(&db, move |corpus| tag_list(corpus, commander.as_deref()))
}

async fn http_tag(State(db): State<Db>, AxPath(tag): AxPath<String>, headers: HeaderMap) -> Response {
    if wants_html(&headers) {
        return index_html_response();
    }
    corpus_api(&db, |corpus| tag_page(corpus, &tag))
}

async fn http_top(State(db): State<Db>, Query(q): Query<HashMap<String, String>>, headers: HeaderMap) -> Response {
    if wants_html(&headers) {
        return index_html_response();
    }
    corpus_api(&db, |corpus| {
        let limit = parse_limit(&q, 10)?;
        Ok(json!({
            "object": "top",
            "commanders": commander_directory(corpus, None, None, None, None, Some(limit))?["commanders"].clone(),
            "cards": top_cards_value(corpus, limit)?["cards"].clone(),
            "attribution": ATTRIBUTION
        }))
    })
}

async fn http_top_cards(State(db): State<Db>, Query(q): Query<HashMap<String, String>>) -> Response {
    corpus_api(&db, |corpus| {
        let limit = parse_limit(&q, 10)?;
        top_cards_value(corpus, limit)
    })
}

async fn http_top_commanders(State(db): State<Db>, Query(q): Query<HashMap<String, String>>) -> Response {
    corpus_api(&db, |corpus| {
        let limit = parse_limit(&q, 10)?;
        commander_directory(corpus, None, None, None, None, Some(limit))
    })
}

async fn http_high_synergy(State(db): State<Db>, Query(q): Query<HashMap<String, String>>, headers: HeaderMap) -> Response {
    if wants_html(&headers) {
        return index_html_response();
    }
    let commander = qget(&q, "commander").map(|s| s.to_string());
    corpus_api(&db, move |corpus| {
        let (budget, theme, salt) = parse_query_filters(&q)?;
        let limit = parse_limit(&q, 10)?;
        high_synergy_value(corpus, commander.as_deref(), budget, theme, salt, limit)
    })
}

async fn http_combos(State(db): State<Db>, Query(q): Query<HashMap<String, String>>, headers: HeaderMap) -> Response {
    if wants_html(&headers) {
        return index_html_response();
    }
    corpus_api(&db, |corpus| {
        let limit = parse_limit(&q, 20)?;
        combos_value(corpus, limit)
    })
}

async fn http_search(
    State(db): State<Db>,
    Query(q): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    if wants_html(&headers) {
        return index_html_response();
    }
    let Some(query) = q.get("q") else {
        return json_status(StatusCode::BAD_REQUEST, error_json(400, "bad_query", "q is required"));
    };
    let query = query.clone();
    corpus_api(&db, move |corpus| search_response(corpus, &query))
}

async fn http_autocomplete(State(db): State<Db>, Query(q): Query<HashMap<String, String>>) -> Response {
    let Some(query) = q.get("q") else {
        return json_status(StatusCode::BAD_REQUEST, error_json(400, "bad_query", "q is required"));
    };
    let query = query.clone();
    corpus_api(&db, move |corpus| autocomplete_response(corpus, &query))
}

async fn http_ui() -> Response {
    ui_response("/")
}

async fn http_ui_asset(AxPath(path): AxPath<String>, headers: HeaderMap) -> Response {
    let normalized = path.trim_start_matches('/');
    let normalized = if normalized.is_empty() { "index.html" } else { normalized };
    if port_ui::get(&path).is_some() || CrateAssets::get(normalized).is_some() {
        return ui_response(&path);
    }
    if wants_html(&headers) {
        return index_html_response();
    }
    ui_response(&path)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db() -> (Db, tempfile::TempDir) {
        let dir = tempfile::TempDir::new().unwrap();
        let mut conn = open_db(dir.path(), &[MIGRATION]).unwrap();
        seed_if_empty(&mut conn, dir.path()).unwrap();
        (Arc::new(Mutex::new(conn)), dir)
    }

    fn with_corpus<T>(db: &Db, f: impl FnOnce(&CorpusData) -> T) -> T {
        let conn = db.lock().unwrap();
        let corpus = load_corpus(&conn).unwrap();
        f(&corpus)
    }

    fn cardlist_cards<'a>(page: &'a Value, list: &str) -> Vec<&'a Value> {
        page["container"]["json_dict"]["cardlists"]
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["name"] == list)
            .map(|l| l["cards"].as_array().unwrap().iter().collect())
            .unwrap_or_default()
    }

    #[test]
    fn p05_card_metrics_synergy_lift_num_potential_trend() {
        let (db, _d) = temp_db();
        with_corpus(&db, |corpus| {
            let stats = compute_card_stats(corpus, "atraxa-praetors-voice", None, None);
            let hardened = stats.iter().find(|s| s.card.name == "Hardened Scales").unwrap();
            assert_eq!(hardened.num_decks, 2);
            assert_eq!(hardened.potential_decks, 4);
            assert_eq!(hardened.synergy, 0.375);
            assert_eq!(hardened.lift, 4.0);
            let sol = stats.iter().find(|s| s.card.name == "Sol Ring").unwrap();
            assert_eq!(sol.num_decks, 4);
            assert_eq!(sol.synergy, 0.0);
            assert_eq!(sol.lift, 1.0);
            let elesh = stats.iter().find(|s| s.card.name == "Elesh Norn, Grand Cenobite").unwrap();
            assert_eq!(elesh.synergy, 0.5625);
            assert_eq!(elesh.lift, 4.0);
            let gu = stats.iter().find(|s| s.card.name == "Atraxa, Grand Unifier").unwrap();
            assert_eq!(gu.trend, -0.5);
            assert!((gu.trend_zscore - (-1.1547)).abs() < 0.0001, "z was {}", gu.trend_zscore);
            let page = commander_page(corpus, "atraxa-praetors-voice", None, None, None).unwrap();
            let cards = cardlist_cards(&page, "Enchantments");
            let entry = cards.iter().find(|c| c["name"] == "Hardened Scales").unwrap();
            for key in ["id", "name", "slug", "url", "image_version", "synergy", "lift", "num_decks", "potential_decks", "trend", "trend_zscore"] {
                assert!(entry.get(key).is_some(), "missing per-card key {key}");
            }
            assert!(entry["image_version"].is_null());
            assert_eq!(entry["url"], "/cards/hardened-scales");
        });
    }

    #[test]
    fn p05_type_grouped_cardlists() {
        let (db, _d) = temp_db();
        with_corpus(&db, |corpus| {
            let page = commander_page(corpus, "atraxa-praetors-voice", None, None, None).unwrap();
            let names: Vec<&str> = page["container"]["json_dict"]["cardlists"]
                .as_array()
                .unwrap()
                .iter()
                .map(|l| l["name"].as_str().unwrap())
                .collect();
            for expected in ["New Cards", "Top Cards", "Creatures", "Instants", "Sorceries", "Utility Artifacts", "Mana Artifacts", "Enchantments", "Planeswalkers", "Utility Lands", "Lands"] {
                assert!(names.contains(&expected), "missing cardlist {expected}: {names:?}");
            }
            let in_list = |name: &str, card: &str| -> bool {
                page["container"]["json_dict"]["cardlists"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|l| l["name"] == name)
                    .map(|l| l["cards"].as_array().unwrap().iter().any(|c| c["name"] == card))
                    .unwrap_or(false)
            };
            assert!(in_list("Mana Artifacts", "Sol Ring"));
            assert!(in_list("Utility Artifacts", "Lightning Greaves"));
            assert!(in_list("Lands", "Command Tower"));
            assert!(in_list("Utility Lands", "Reliquary Tower"));
            assert!(in_list("Instants", "Abrupt Decay"));
            assert!(in_list("Sorceries", "Cultivate"));
            assert!(in_list("Planeswalkers", "Vraska, Golgari Queen"));
            assert!(in_list("New Cards", "Atraxa, Grand Unifier"));
            assert!(in_list("New Cards", "Sunfall"));
            assert!(!in_list("Creatures", "Atraxa, Praetors' Voice"), "commander excluded from cardlists");
            let top = cardlist_cards(&page, "Top Cards");
            assert!(!top.is_empty() && top.len() <= 10);
            assert!(top.iter().any(|c| c["name"] == "Sol Ring"));
            let cards = commander_cards(corpus, "atraxa-praetors-voice", Some("creatures"), None, None, None).unwrap();
            assert_eq!(cards["lists"].as_array().unwrap().len(), 1);
            assert_eq!(cards["lists"][0]["name"], "Creatures");
            let err = commander_cards(corpus, "atraxa-praetors-voice", Some("bogus-type"), None, None, None).unwrap_err();
            assert_eq!(err.0, StatusCode::NOT_FOUND);
            assert_eq!(err.1 .0["code"], "not_found");
        });
    }

    #[test]
    fn p05_commander_metadata_directory_ranking() {
        let (db, _d) = temp_db();
        with_corpus(&db, |corpus| {
            let page = commander_page(corpus, "Atraxa, Praetors' Voice", None, None, None).unwrap();
            assert_eq!(page["commander"]["slug"], "atraxa-praetors-voice");
            assert_eq!(page["commander"]["url"], "/commanders/atraxa-praetors-voice");
            assert_eq!(page["commander"]["color_identity"], json!(["W", "U", "B", "G"]));
            assert_eq!(page["num_decks"], 4);
            let themes = page["commander"]["themes"].as_array().unwrap();
            assert!(!themes.is_empty());
            assert!(themes.iter().all(|t| t["tag"].is_string() && t["count"].as_i64().unwrap() > 0));
            let dir = commander_directory(corpus, None, None, None, None, None).unwrap();
            assert_eq!(dir["total_commanders"], 4);
            let list = dir["commanders"].as_array().unwrap();
            assert_eq!(list[0]["name"], "Atraxa, Praetors' Voice");
            assert_eq!(list[0]["rank"], 1);
            for (i, c) in list.iter().enumerate() {
                assert_eq!(c["rank"], (i + 1) as u64);
            }
            let ranked = commander_directory(corpus, None, None, None, None, Some(2)).unwrap();
            assert_eq!(ranked["commanders"].as_array().unwrap().len(), 2);
            let blue = commander_directory(corpus, None, None, None, Some("U"), None).unwrap();
            let blue_names: Vec<&str> = blue["commanders"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
            assert!(blue_names.contains(&"Atraxa, Praetors' Voice"));
            assert!(blue_names.contains(&"Muldrotha, the Gravetide"));
            assert!(blue_names.contains(&"Talrand, Sky Summoner"));
            assert!(!blue_names.contains(&"Krenko, Mob Boss"));
            let red = commander_directory(corpus, None, None, None, Some("R"), None).unwrap();
            assert_eq!(red["commanders"].as_array().unwrap().len(), 1);
            assert_eq!(red["commanders"][0]["name"], "Krenko, Mob Boss");
        });
    }

    #[test]
    fn p05_tags_budget_savedate_bracket_counts() {
        let (db, _d) = temp_db();
        with_corpus(&db, |corpus| {
            let page = commander_page(corpus, "atraxa-praetors-voice", None, None, None).unwrap();
            let tags = &page["tag_counts"];
            assert_eq!(tags["infect"], 1);
            assert_eq!(tags["+1/+1 counters"], 2);
            assert_eq!(tags["proliferate"], 3);
            assert_eq!(tags["planeswalkers"], 3);
            assert_eq!(tags["phyrexians"], 3);
            assert_eq!(tags["tokens"], 3);
            assert_eq!(tags["sacrifice"], 4);
            assert_eq!(tags["spellslinger"], 3);
            assert_eq!(page["budget_counts"]["budget"], 1);
            assert_eq!(page["budget_counts"]["middle"], 1);
            assert_eq!(page["budget_counts"]["expensive"], 2);
            assert_eq!(page["bracket_counts"]["1"], 0);
            assert_eq!(page["bracket_counts"]["2"], 1);
            assert_eq!(page["bracket_counts"]["3"], 1);
            assert_eq!(page["bracket_counts"]["4"], 1);
            assert_eq!(page["bracket_counts"]["5"], 1);
            assert_eq!(page["savedate_counts"]["2023-01"], 1);
            assert_eq!(page["savedate_counts"]["2023-03"], 1);
            assert_eq!(page["savedate_counts"]["2023-05"], 1);
            assert_eq!(page["savedate_counts"]["2023-06"], 1);
            let krenko = commander_page(corpus, "krenko-mob-boss", None, None, None).unwrap();
            assert_eq!(krenko["budget_counts"]["budget"], 2);
            assert_eq!(krenko["budget_counts"]["middle"], 2);
            assert_eq!(krenko["budget_counts"]["expensive"], 0);
            let tag = tag_page(corpus, "infect").unwrap();
            assert_eq!(tag["tag"], "infect");
            assert_eq!(tag["num_decks"], 4);
            assert_eq!(tag["num_cards"], 2);
            let card_names: Vec<&str> = tag["cards"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
            assert!(card_names.contains(&"Triumph of the Hordes"));
            assert!(card_names.contains(&"Phyresis"));
            let cmd_names: Vec<(&str, i64)> = tag["commanders"].as_array().unwrap().iter().map(|c| (c["name"].as_str().unwrap(), c["num_decks"].as_i64().unwrap())).collect();
            assert!(cmd_names.contains(&("Muldrotha, the Gravetide", 3)));
            assert!(cmd_names.contains(&("Atraxa, Praetors' Voice", 1)));
            let list = tag_list(corpus, None).unwrap();
            assert!(list["total_tags"].as_u64().unwrap() >= 8);
            let first_decks = list["tags"][0]["num_decks"].as_i64().unwrap();
            assert!(list["tags"].as_array().unwrap().iter().all(|t| t["num_decks"].as_i64().unwrap() <= first_decks));
            let budgets = commander_counts_response(corpus, "atraxa-praetors-voice", "budgets", None, None).unwrap();
            assert_eq!(budgets["budget_counts"]["expensive"], 2);
            let brackets = commander_counts_response(corpus, "atraxa-praetors-voice", "brackets", None, None).unwrap();
            assert_eq!(brackets["bracket_counts"]["5"], 1);
            let savedates = commander_counts_response(corpus, "atraxa-praetors-voice", "savedates", None, None).unwrap();
            assert_eq!(savedates["savedate_counts"]["2023-01"], 1);
            let filtered_budgets = commander_counts_response(corpus, "atraxa-praetors-voice", "budgets", Some("expensive"), None).unwrap();
            assert_eq!(filtered_budgets["num_decks"], 2);
            assert_eq!(filtered_budgets["budget_counts"]["expensive"], 2);
            assert_eq!(filtered_budgets["budget_counts"]["budget"], 0);
            assert_eq!(filtered_budgets["budget_counts"]["middle"], 0);
            let filtered_brackets = commander_counts_response(corpus, "atraxa-praetors-voice", "brackets", Some("expensive"), None).unwrap();
            assert_eq!(filtered_brackets["bracket_counts"]["4"], 1);
            assert_eq!(filtered_brackets["bracket_counts"]["5"], 1);
            assert_eq!(filtered_brackets["bracket_counts"]["1"], 0);
            let filtered_tags = commander_counts_response(corpus, "atraxa-praetors-voice", "tags", None, Some("infect")).unwrap();
            assert_eq!(filtered_tags["tag_counts"]["infect"], 1);
            assert_eq!(filtered_tags["num_decks"], 1);
        });
    }

    #[test]
    fn p05_similar_cards_and_commanders() {
        let (db, _d) = temp_db();
        with_corpus(&db, |corpus| {
            let resp = similar_cards_response(corpus, "hardened-scales", 10).unwrap();
            let sims = resp["similar"].as_array().unwrap();
            assert!(!sims.is_empty());
            assert!(sims.iter().all(|s| s["slug"] != "hardened-scales"));
            assert_eq!(sims[0]["name"], "Swords to Plowshares");
            assert_eq!(sims[0]["similarity"], 0.6667);
            assert_eq!(sims[0]["co_decks"], 2);
            for w in sims.windows(2) {
                assert!(w[0]["similarity"].as_f64().unwrap() >= w[1]["similarity"].as_f64().unwrap());
            }
            let cmd_sim = similar_commanders_response(corpus, "atraxa-praetors-voice", 10).unwrap();
            let sim_cmds = cmd_sim["similar"].as_array().unwrap();
            assert_eq!(sim_cmds.len(), 3);
            assert_eq!(sim_cmds[0]["name"], "Muldrotha, the Gravetide");
            assert!(sim_cmds.iter().all(|s| s["slug"] != "atraxa-praetors-voice"));
            let page = card_page(corpus, "hardened-scales", 10).unwrap();
            assert_eq!(page["card"]["slug"], "hardened-scales");
            assert!(page["commanders"].as_array().unwrap().iter().any(|c| c["slug"] == "atraxa-praetors-voice"));
            assert!(!page["similar_cards"].as_array().unwrap().is_empty());
        });
    }

    #[test]
    fn p05_average_deck_and_deck_pages() {
        let (db, _d) = temp_db();
        with_corpus(&db, |corpus| {
            let avg = average_deck(corpus, "atraxa-praetors-voice", None, None, None).unwrap();
            assert_eq!(avg["deck_count"], 4);
            assert!(avg["total_cards"].as_i64().unwrap() <= 99);
            let cards = avg["cards"].as_array().unwrap();
            assert!(!cards.is_empty());
            assert!(cards.iter().all(|c| c["inclusion"].as_f64().unwrap() >= 0.5));
            let sol = cards.iter().find(|c| c["name"] == "Sol Ring").unwrap();
            assert_eq!(sol["qty"], 1);
            assert_eq!(sol["average_quantity"], 1.0);
            let decklist = avg["decklist"].as_str().unwrap();
            assert!(decklist.lines().any(|l| l == "1 Sol Ring"), "decklist missing Sol Ring: {decklist}");
            let page = deck_page(corpus, "d-a1").unwrap();
            assert_eq!(page["deck"]["commander"], "atraxa-praetors-voice");
            assert_eq!(page["deck"]["bracket"], 3);
            let fixture: Value = serde_json::from_str(FIXTURE_CORPUS).unwrap();
            let fixture_deck = fixture["decks"].as_array().unwrap().iter().find(|d| d["id"] == "d-a1").unwrap();
            let mut expected: Vec<(String, i64)> = fixture_deck["cards"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| (c["name"].as_str().unwrap().to_string(), c["qty"].as_i64().unwrap()))
                .collect();
            expected.sort();
            let mut got: Vec<(String, i64)> = page["cards"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| (c["name"].as_str().unwrap().to_string(), c["qty"].as_i64().unwrap()))
                .collect();
            got.sort();
            assert_eq!(got, expected);
            let missing = deck_page(corpus, "d-missing").unwrap_err();
            assert_eq!(missing.0, StatusCode::NOT_FOUND);
            assert_eq!(missing.1 .0["code"], "not_found");
            let decks = decks_value(corpus, Some("krenko-mob-boss"), None, None).unwrap();
            assert_eq!(decks["total_decks"], 4);
            assert_eq!(decks["aggregate"]["by_commander"]["krenko-mob-boss"], 4);
            let all = decks_value(corpus, None, None, None).unwrap();
            assert_eq!(all["total_decks"], 16);
            let expensive = decks_value(corpus, Some("atraxa-praetors-voice"), Some("expensive"), None).unwrap();
            assert_eq!(expensive["total_decks"], 2);
            assert!(expensive["decks"].as_array().unwrap().iter().all(|d| d["budget_band"] == "expensive"));
            let all_expensive = decks_value(corpus, None, Some("expensive"), None).unwrap();
            assert_eq!(all_expensive["total_decks"], 4);
            let infect = decks_value(corpus, None, None, Some("infect")).unwrap();
            assert_eq!(infect["total_decks"], 4);
        });
    }

    #[test]
    fn p05_search_autocomplete_card_pages_errors() {
        let (db, _d) = temp_db();
        with_corpus(&db, |corpus| {
            let search = search_response(corpus, "atraxa").unwrap();
            assert_eq!(search["object"], "search_results");
            assert!(search["commanders"].as_array().unwrap().iter().any(|c| c["slug"] == "atraxa-praetors-voice"));
            assert!(search["cards"].as_array().unwrap().iter().any(|c| c["slug"] == "atraxa-grand-unifier"));
            let auto = autocomplete_response(corpus, "sol").unwrap();
            assert_eq!(auto["data"][0], "Sol Ring");
            let empty = search_response(corpus, "  ").unwrap_err();
            assert_eq!(empty.0, StatusCode::BAD_REQUEST);
            assert_eq!(empty.1 .0["code"], "bad_query");
            let auto_empty = autocomplete_response(corpus, "").unwrap_err();
            assert_eq!(auto_empty.0, StatusCode::BAD_REQUEST);
            let page = card_page(corpus, "abrupt-decay", 10).unwrap();
            assert_eq!(page["card"]["name"], "Abrupt Decay");
            assert_eq!(page["salt_score"], 1);
            assert_eq!(page["url"], "/cards/abrupt-decay");
            let elesh = card_page(corpus, "Elesh Norn, Grand Cenobite", 10).unwrap();
            assert!(elesh["tags"].as_array().unwrap().iter().any(|t| t == "phyrexians"));
            let missing = card_page(corpus, "definitely-missing", 10).unwrap_err();
            assert_eq!(missing.0, StatusCode::NOT_FOUND);
            assert_eq!(missing.1 .0["code"], "not_found");
            let cmd_missing = commander_page(corpus, "definitely-missing", None, None, None).unwrap_err();
            assert_eq!(cmd_missing.0, StatusCode::NOT_FOUND);
            let tags = card_page(corpus, "sol-ring", 10).unwrap();
            assert_eq!(tags["commanders"].as_array().unwrap().len(), 4);
            let resp = pages_commander(corpus, "atraxa-praetors-voice").unwrap();
            let jd = &resp["container"]["json_dict"];
            assert!(jd["cardlists"].is_array());
            assert!(jd["card"]["name"] == "Atraxa, Praetors' Voice");
            for key in ["tag_counts", "budget_counts", "bracket_counts", "savedate_counts", "similar"] {
                assert!(jd.get(key).is_some(), "json_dict missing {key}");
            }
            let card_page_json = pages_card(corpus, "ligthning-greaves-no").unwrap_err();
            assert_eq!(card_page_json.0, StatusCode::NOT_FOUND);
        });
    }

    fn pages_commander(corpus: &CorpusData, slug: &str) -> ApiResult {
        commander_page(corpus, slug, None, None, None)
    }
    fn pages_card(corpus: &CorpusData, slug: &str) -> ApiResult {
        card_page(corpus, slug, 10)
    }

    #[test]
    fn p05_top_high_synergy_combos() {
        let (db, _d) = temp_db();
        with_corpus(&db, |corpus| {
            let top_cmds = commander_directory(corpus, None, None, None, None, Some(10)).unwrap();
            // all four commanders have 4 decks; tie broken by name ascending
            let names: Vec<&str> = top_cmds["commanders"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
            assert_eq!(names[0], "Atraxa, Praetors' Voice");
            assert_eq!(names[1], "Krenko, Mob Boss");
            let top_cards = top_cards_value(corpus, 10).unwrap();
            let cards = top_cards["cards"].as_array().unwrap();
            assert_eq!(cards[0]["num_decks"], 16);
            assert!(cards.iter().any(|c| c["name"] == "Sol Ring"));
            assert_eq!(cards[0]["potential_decks"], 16);
            let hs = high_synergy_value(corpus, Some("atraxa-praetors-voice"), None, None, None, 10).unwrap();
            let items = hs["items"].as_array().unwrap();
            assert!(!items.is_empty());
            for w in items.windows(2) {
                assert!(w[0]["synergy"].as_f64().unwrap() >= w[1]["synergy"].as_f64().unwrap());
            }
            assert!(items.iter().all(|i| i["commander"]["slug"] == "atraxa-praetors-voice"));
            let hs_mid = high_synergy_value(corpus, Some("atraxa-praetors-voice"), Some("middle"), None, None, 10).unwrap();
            let mid_items = hs_mid["items"].as_array().unwrap();
            assert!(!mid_items.is_empty());
            assert!(mid_items.iter().all(|i| i["potential_decks"] == 1), "filtered high synergy should use 1 middle deck");
            let hs_salt = high_synergy_value(corpus, Some("atraxa-praetors-voice"), None, None, Some(1), 10).unwrap();
            assert!(hs_salt["items"].as_array().unwrap().iter().all(|i| i["salt_score"].as_i64().unwrap() >= 1));
            let hs_global = high_synergy_value(corpus, None, None, None, None, 5).unwrap();
            assert_eq!(hs_global["items"].as_array().unwrap().len(), 5);
            let combos = combos_value(corpus, 20).unwrap();
            let citems = combos["items"].as_array().unwrap();
            assert!(!citems.is_empty());
            for c in citems {
                assert!(c["co_decks"].as_i64().unwrap() >= 2);
                assert!(c["synergy"].as_f64().unwrap() > 0.0);
                assert_eq!(c["cards"].as_array().unwrap().len(), 2);
            }
            for w in citems.windows(2) {
                assert!(w[0]["synergy"].as_f64().unwrap() >= w[1]["synergy"].as_f64().unwrap());
            }
        });
    }

    #[test]
    fn p05_budget_salt_theme_filters() {
        let (db, _d) = temp_db();
        with_corpus(&db, |corpus| {
            let cards = commander_cards(corpus, "atraxa-praetors-voice", None, Some("middle"), None, None).unwrap();
            let lists = cards["lists"].as_array().unwrap();
            let all_cards: Vec<&Value> = lists.iter().flat_map(|l| l["cards"].as_array().unwrap().iter()).collect();
            let sol = all_cards.iter().find(|c| c["name"] == "Sol Ring").unwrap();
            assert_eq!(sol["num_decks"], 1);
            assert_eq!(sol["potential_decks"], 1);
            assert!(all_cards.iter().any(|c| c["name"] == "Elesh Norn, Grand Cenobite"));
            assert!(!all_cards.iter().any(|c| c["name"] == "Teferi, Time Raveler"));
            let infect = commander_cards(corpus, "atraxa-praetors-voice", None, None, Some("infect"), None).unwrap();
            let infect_cards: Vec<&Value> = infect["lists"].as_array().unwrap().iter().flat_map(|l| l["cards"].as_array().unwrap().iter()).collect();
            assert!(infect_cards.iter().any(|c| c["name"] == "Triumph of the Hordes"));
            assert!(infect_cards.iter().all(|c| c["potential_decks"] == 1));
            let salted = commander_cards(corpus, "atraxa-praetors-voice", None, None, None, Some(1)).unwrap();
            let salted_cards: Vec<&Value> = salted["lists"].as_array().unwrap().iter().flat_map(|l| l["cards"].as_array().unwrap().iter()).collect();
            assert!(!salted_cards.is_empty());
            assert!(salted_cards.iter().all(|c| c["salt_score"].as_i64().unwrap() >= 1));
            assert!(!salted_cards.iter().any(|c| c["name"] == "Sol Ring"));
            assert!(salted_cards.iter().any(|c| c["name"] == "Abrupt Decay"));
            let typed = commander_cards(corpus, "atraxa-praetors-voice", Some("instants"), None, None, Some(1)).unwrap();
            assert_eq!(typed["lists"].as_array().unwrap().len(), 1);
            assert!(typed["lists"][0]["cards"].as_array().unwrap().iter().all(|c| c["salt_score"].as_i64().unwrap() >= 1));
            let dir_exp = commander_directory(corpus, Some("expensive"), None, None, None, None).unwrap();
            let names: Vec<&str> = dir_exp["commanders"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
            assert!(!names.contains(&"Krenko, Mob Boss"));
            assert_eq!(names.len(), 3);
            let dir_infect = commander_directory(corpus, None, Some("infect"), None, None, None).unwrap();
            let names: Vec<&str> = dir_infect["commanders"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
            assert_eq!(names.len(), 2);
            assert!(names.contains(&"Atraxa, Praetors' Voice"));
            assert!(names.contains(&"Muldrotha, the Gravetide"));
            let dir_salt = commander_directory(corpus, None, None, Some(2), None, None).unwrap();
            let names: Vec<&str> = dir_salt["commanders"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
            assert_eq!(names.len(), 2);
            assert!(names.contains(&"Atraxa, Praetors' Voice"));
            assert!(names.contains(&"Talrand, Sky Summoner"));
            let bad = normalize_budget(Some("cheap")).unwrap_err();
            assert_eq!(bad.0, StatusCode::BAD_REQUEST);
            let bad_theme = normalize_theme(Some("bogus")).unwrap_err();
            assert_eq!(bad_theme.0, StatusCode::BAD_REQUEST);
        });
    }

    #[test]
    fn p05_deck_import_export_provenance() {
        let dir = tempfile::TempDir::new().unwrap();
        let mut conn = open_db(dir.path(), &[MIGRATION]).unwrap();
        seed_if_empty(&mut conn, dir.path()).unwrap();
        let prov = provenance_value(&conn).unwrap();
        let expected_sha = sha256_hex(FIXTURE_CORPUS.as_bytes());
        assert_eq!(prov["embedded_fixture_sha256"], expected_sha);
        let prov_file = std::fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap();
        assert!(prov_file.contains("embedded:fixtures/corpus.json"));
        assert!(prov_file.contains(&expected_sha));
        let out = dir.path().join("export.json");
        let n = export_corpus(&conn, &out).unwrap();
        assert_eq!(n, 64);
        let exported: Value = serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
        assert_eq!(exported["cards"].as_array().unwrap().len(), 64);
        assert_eq!(exported["decks"].as_array().unwrap().len(), 16);
        assert!(exported["attribution"].as_str().unwrap().contains("not sourced from EDHREC"));
        let user_corpus = json!({
            "cards": [
                {"id": "u-cmd", "name": "Sample Commander", "type_line": "Legendary Creature — Wizard", "oracle_text": "Whenever you cast a spell, proliferate.", "mana_cost": "{2}{U}", "cmc": 3, "color_identity": ["U"], "price_usd": 2.0, "released_at": "2024-01-01", "keywords": []},
                {"id": "u-card", "name": "Sample Spell", "type_line": "Instant", "oracle_text": "Draw a card.", "mana_cost": "{U}", "cmc": 1, "color_identity": ["U"], "price_usd": 0.5, "released_at": "2024-01-01", "keywords": []}
            ],
            "commanders": [{"id": "u-cmd-rec", "card_id": "u-cmd"}],
            "decks": [{"id": "u-deck", "name": "User Sample Deck", "commander": "sample-commander", "saved_at": "2024-06-01", "bracket": 2, "budget_usd": 150.0, "cards": [{"name": "Sample Spell", "qty": 2}]}]
        });
        import_corpus(&mut conn, dir.path(), &user_corpus.to_string(), "file:user-corpus.json").unwrap();
        let corpus = load_corpus(&conn).unwrap();
        assert_eq!(corpus.cards.len(), 66);
        assert_eq!(corpus.decks.len(), 17);
        assert!(resolve_card(&corpus, "sample-spell").is_some());
        let prov2 = provenance_value(&conn).unwrap();
        assert_eq!(prov2["imports"].as_array().unwrap().len(), 2);
        let lines = std::fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap().lines().count();
        assert_eq!(lines, 2);
        let bad = json!({"cards": [{"id": "bad", "type_line": "Instant"}], "decks": []});
        assert!(import_corpus(&mut conn, dir.path(), &bad.to_string(), "file:bad.json").is_err());
        let bad_ref = json!({
            "cards": [{"id": "x-cmd", "name": "X Commander", "type_line": "Legendary Creature — Wizard"}],
            "commanders": [{"id": "x-cmd-rec", "card_id": "x-cmd"}],
            "decks": [{"id": "x-deck", "name": "Bad", "commander": "x-commander", "saved_at": "2024-06-02", "cards": [{"name": "Missing Card", "qty": 1}]}]
        });
        assert!(import_corpus(&mut conn, dir.path(), &bad_ref.to_string(), "file:bad-ref.json").is_err());
    }

    #[test]
    fn p05_tabs_ui_schema_and_no_scraping() {
        let (db, _d) = temp_db();
        with_corpus(&db, |corpus| {
            let tabs = tabs_json("atraxa-praetors-voice");
            let keys: Vec<&str> = tabs["tabs"].as_array().unwrap().iter().map(|t| t["key"].as_str().unwrap()).collect();
            for key in ["cards", "decks", "tags", "budgets", "brackets", "savedates", "similar", "average-deck", "high-synergy"] {
                assert!(keys.contains(&key), "missing tab {key}");
            }
            assert_eq!(tabs["tabs"][0]["href"], "/commanders/atraxa-praetors-voice/cards");
            let html = String::from_utf8(CrateAssets::get("index.html").unwrap().data.to_vec()).unwrap();
            assert!(html.contains("<form"));
            assert!(html.contains("<label"));
            assert!(html.contains("EDHREC"));
            assert!(html.contains("Never scrapes or ingests EDHREC"));
            assert!(!html.contains("http://") && !html.contains("https://"));
            assert!(html.contains("id=\"commander-panel\""));
            assert!(html.contains("role=\"tabpanel\""));
            assert!(html.contains("id=\"route-section\""));
            assert!(html.contains("id=\"top-commanders\""));
            assert!(html.contains("id=\"nav-toggle\""));
            assert!(html.contains("href=\"/tags\""));
            assert!(html.contains("href=\"/provenance\""));
            let js = String::from_utf8(CrateAssets::get("app.js").unwrap().data.to_vec()).unwrap();
            assert!(js.contains("/commanders"));
            assert!(js.contains("average-deck"));
            assert!(js.contains("/top/cards"));
            assert!(js.contains("/autocomplete"));
            assert!(js.contains("/provenance"));
            assert!(js.contains("aria-selected"));
            assert!(js.contains("setTitle"));
            assert!(js.contains("ArrowRight"));
            assert!(js.contains("renderCardsPanel"));
            assert!(js.contains("renderDecksPanel"));
            assert!(!js.contains("JSON.stringify(data, null, 2)"), "panels must not dump raw JSON");
            let css = String::from_utf8(CrateAssets::get("style.css").unwrap().data.to_vec()).unwrap();
            assert!(css.contains(".bar-fill"));
            assert!(css.contains(".card-tile"));
            assert!(css.contains(".nav-toggle"));
            assert!(css.contains("[role=\"tabpanel\"]") || css.contains("#commander-panel"));
            assert!(NOTICE_TEXT.contains("never scrapes"));
            assert!(NOTICE_TEXT.contains("clean-room"));
            let page = commander_page(corpus, "atraxa-praetors-voice", None, None, None).unwrap();
            assert_eq!(page["object"], "edhrec_page");
            assert!(page["attribution"].as_str().unwrap().contains("never scrapes"));
            assert_eq!(page["fixture_sha256"], sha256_hex(FIXTURE_CORPUS.as_bytes()));
            // slug compatibility
            assert!(resolve_commander(corpus, "ATRAXA, PRAETORS' VOICE").is_some());
            assert!(resolve_commander(corpus, "atraxa-praetors-voice").is_some());
            assert!(resolve_card(corpus, "Kodama's Reach").is_some());
            assert!(resolve_card(corpus, "kodamas-reach").is_some());
            // date helper
            assert_eq!(new_card_cutoff(corpus), "2022-12-22");
        });
    }

    #[test]
    fn p05_stats_and_health_helpers() {
        let (db, _d) = temp_db();
        let conn = db.lock().unwrap();
        let corpus = load_corpus(&conn).unwrap();
        let stats = stats_value(&corpus, &conn).unwrap();
        assert_eq!(stats["cards"], 64);
        assert_eq!(stats["commanders"], 4);
        assert_eq!(stats["decks"], 16);
        assert_eq!(stats["budget_counts"]["expensive"], 4);
        let budgets = stats["budget_counts"].as_object().unwrap();
        let sum: i64 = budgets.values().map(|v| v.as_i64().unwrap()).sum();
        assert_eq!(sum, 16);
        let saved = savedate_counts(&corpus.decks.iter().collect::<Vec<_>>());
        assert_eq!(saved["2023-06"], 4);
    }
}
