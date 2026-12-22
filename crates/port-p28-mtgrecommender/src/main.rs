//! P28 — clean-room MtGRecommender parity port binary.

use anyhow::{anyhow, bail, Context, Result};
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use clap::{Args as ClapArgs, Parser as ClapParser, Subcommand};
use port_core::{health_payload, open_db, record_provenance, resolve_data_dir, sha256_hex};
use port_p28_mtgrecommender::{
    build_model, clusters_view, fixture_hashes, parse_card_list, parse_corpus, parse_model,
    run_evaluation, validate_model_for_corpus, validate_source, CardCount, Context as RecContext, Corpus,
    KMeansParams, Model, RecError, ATTRIBUTION, FIXTURE_CORPUS, FIXTURE_CORPUS_MINI,
    FIXTURE_SAMPLE_DECK, MIGRATION_SQL, PORT_ID, STATE_SCHEMA,
};
use rusqlite::{params, Connection, OptionalExtension};
use rust_embed::RustEmbed;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const ROUTE_COUNT: usize = 30;

type Db = Arc<Mutex<Connection>>;

#[derive(RustEmbed)]
#[folder = "assets/"]
struct OwnAssets;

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
    name = "port-p28-mtgrecommender",
    version,
    about = "Local clean-room MtGRecommender deck/card recommender port (CLI + HTTP + UI)"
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
struct RecommendArgs {
    #[arg(long)]
    deck: Option<String>,
    #[arg(long)]
    file: Option<PathBuf>,
    #[arg(long)]
    deck_id: Option<String>,
    #[arg(long)]
    commander: Option<String>,
    #[arg(long)]
    cards: Option<String>,
    #[arg(long, default_value_t = 10)]
    limit: usize,
}

#[derive(ClapArgs, Clone, Debug)]
struct TrainArgs {
    #[arg(long, default_value_t = 4)]
    clusters: usize,
    #[arg(long, default_value_t = 42)]
    seed: u64,
    #[arg(long, default_value_t = 100)]
    iterations: usize,
    #[arg(long)]
    name: Option<String>,
}

#[derive(Subcommand)]
enum Command {
    Serve {
        #[arg(long, default_value = "127.0.0.1:18128")]
        addr: String,
    },
    Status,
    SampleCorpus,
    Corpus,
    ImportCorpus {
        file: PathBuf,
        #[arg(long)]
        version: Option<String>,
        #[arg(long)]
        source: Option<String>,
    },
    ExportCorpus {
        #[arg(long)]
        out: Option<PathBuf>,
    },
    Corpora,
    CorpusSnapshot {
        id: i64,
    },
    Features,
    Clusters {
        #[arg(long, default_value_t = 4)]
        clusters: usize,
        #[arg(long, default_value_t = 42)]
        seed: u64,
        #[arg(long, default_value_t = 100)]
        iterations: usize,
    },
    Similar {
        #[arg(long)]
        card: String,
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
    Versatile {
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
    RecommendCards(RecommendArgs),
    RecommendDecks(RecommendArgs),
    Eval {
        #[arg(long, default_value_t = 4)]
        clusters: usize,
        #[arg(long, default_value_t = 42)]
        seed: u64,
        #[arg(long, default_value_t = 100)]
        iterations: usize,
        #[arg(long, default_value_t = 5)]
        k: usize,
    },
    Train(TrainArgs),
    Models,
    Model {
        id: Option<i64>,
    },
    ExportModel {
        #[arg(long)]
        out: Option<PathBuf>,
    },
    ImportModel {
        file: PathBuf,
        #[arg(long)]
        name: Option<String>,
    },
    Evaluations,
    Evaluation {
        id: i64,
    },
    Provenance,
    Export {
        file: PathBuf,
    },
    Import {
        file: PathBuf,
        #[arg(long)]
        source: Option<String>,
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

fn rec_err(e: RecError) -> anyhow::Error {
    anyhow!("{}: {}", e.code, e.message)
}

fn read_text(path: &Path) -> Result<String> {
    if path.as_os_str() == "-" {
        use std::io::Read;
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s)?;
        Ok(s)
    } else {
        fs::read_to_string(path).with_context(|| format!("read {}", path.display()))
    }
}

fn write_text(path: &Path, text: &str) -> Result<()> {
    if path.as_os_str() == "-" {
        print!("{text}");
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(path, text).with_context(|| format!("write {}", path.display()))
}

fn params(clusters: usize, seed: u64, iterations: usize) -> KMeansParams {
    KMeansParams {
        clusters,
        seed,
        iterations,
    }
}

// ---------------------------------------------------------------------------
// Storage
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct CorpusRow {
    id: i64,
    version: String,
    source: String,
    sha256: String,
    deck_count: i64,
    card_count: i64,
    raw_json: String,
    imported_at: String,
}

#[derive(Clone, Debug)]
struct ModelRow {
    id: i64,
    name: String,
    corpus_id: i64,
    corpus_version: String,
    corpus_sha256: String,
    clusters: i64,
    seed: i64,
    iterations: i64,
    artifact_json: String,
    sha256: String,
    created_at: String,
}

impl ModelRow {
    fn model(&self) -> Result<Model> {
        parse_model(&self.artifact_json).map_err(rec_err)
    }

    fn summary(&self, active_id: Option<i64>) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "corpus_id": self.corpus_id,
            "corpus_version": self.corpus_version,
            "corpus_sha256": self.corpus_sha256,
            "clusters": self.clusters,
            "seed": self.seed,
            "iterations": self.iterations,
            "sha256": self.sha256,
            "created_at": self.created_at,
            "active": active_id == Some(self.id)
        })
    }

    fn detail(&self) -> Result<Value> {
        let model = self.model()?;
        Ok(json!({
            "object": "model",
            "id": self.id,
            "name": self.name,
            "corpus_id": self.corpus_id,
            "corpus_version": self.corpus_version,
            "corpus_sha256": self.corpus_sha256,
            "clusters": self.clusters,
            "seed": self.seed,
            "iterations": self.iterations,
            "sha256": self.sha256,
            "created_at": self.created_at,
            "artifact": model
        }))
    }
}

fn corpus_row_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<CorpusRow> {
    Ok(CorpusRow {
        id: row.get(0)?,
        version: row.get(1)?,
        source: row.get(2)?,
        sha256: row.get(3)?,
        deck_count: row.get(4)?,
        card_count: row.get(5)?,
        raw_json: row.get(6)?,
        imported_at: row.get(7)?,
    })
}

fn active_corpus(conn: &Connection) -> Result<Option<CorpusRow>> {
    Ok(conn
        .query_row(
            "SELECT id, version, source, sha256, deck_count, card_count, raw_json, imported_at
             FROM corpora ORDER BY id DESC LIMIT 1",
            [],
            corpus_row_from_row,
        )
        .optional()?)
}

fn corpus_by_id(conn: &Connection, id: i64) -> Result<Option<CorpusRow>> {
    Ok(conn
        .query_row(
            "SELECT id, version, source, sha256, deck_count, card_count, raw_json, imported_at
             FROM corpora WHERE id = ?1",
            [id],
            corpus_row_from_row,
        )
        .optional()?)
}

fn active_corpus_required(conn: &Connection) -> Result<CorpusRow> {
    active_corpus(conn)?.ok_or_else(|| anyhow!("corpus_not_found: no active corpus"))
}

fn model_row_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ModelRow> {
    Ok(ModelRow {
        id: row.get(0)?,
        name: row.get(1)?,
        corpus_id: row.get(2)?,
        corpus_version: row.get(3)?,
        corpus_sha256: row.get(4)?,
        clusters: row.get(5)?,
        seed: row.get(6)?,
        iterations: row.get(7)?,
        artifact_json: row.get(8)?,
        sha256: row.get(9)?,
        created_at: row.get(10)?,
    })
}

fn model_by_id(conn: &Connection, id: i64) -> Result<Option<ModelRow>> {
    Ok(conn
        .query_row(
            "SELECT id, name, corpus_id, corpus_version, corpus_sha256, clusters, seed, iterations,
                    artifact_json, sha256, created_at
             FROM models WHERE id = ?1",
            [id],
            model_row_from_row,
        )
        .optional()?)
}

fn latest_compatible_model(conn: &Connection, corpus_sha: &str) -> Result<Option<ModelRow>> {
    Ok(conn
        .query_row(
            "SELECT id, name, corpus_id, corpus_version, corpus_sha256, clusters, seed, iterations,
                    artifact_json, sha256, created_at
             FROM models WHERE corpus_sha256 = ?1 ORDER BY id DESC LIMIT 1",
            [corpus_sha],
            model_row_from_row,
        )
        .optional()?)
}

fn insert_model_row(
    conn: &Connection,
    name: &str,
    corpus_row: &CorpusRow,
    corpus: &Corpus,
    p: KMeansParams,
) -> Result<ModelRow> {
    let model = build_model(corpus, &corpus_row.sha256, p).map_err(rec_err)?;
    let artifact_json = serde_json::to_string_pretty(&model)?;
    let sha = model.digest();
    conn.execute(
        "INSERT INTO models (name, corpus_id, corpus_version, corpus_sha256, clusters, seed, iterations,
                             artifact_json, sha256)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            name,
            corpus_row.id,
            corpus_row.version,
            corpus_row.sha256,
            p.clusters as i64,
            p.seed as i64,
            p.iterations as i64,
            artifact_json,
            sha
        ],
    )?;
    let id = conn.last_insert_rowid();
    model_by_id(conn, id)?.ok_or_else(|| anyhow!("internal_error: inserted model missing"))
}

fn default_params_for_corpus(corpus: &Corpus) -> KMeansParams {
    let default = KMeansParams::default();
    let clusters = default
        .clusters
        .min(corpus.decks.len())
        .min(corpus.vocab().len())
        .max(1);
    KMeansParams {
        clusters,
        ..default
    }
}

fn ensure_default_model(conn: &Connection, data_dir: &Path) -> Result<ModelRow> {
    let corpus_row = active_corpus_required(conn)?;
    if let Some(row) = latest_compatible_model(conn, &corpus_row.sha256)? {
        return Ok(row);
    }
    let corpus = parse_corpus(&corpus_row.raw_json).map_err(rec_err)?;
    let row = insert_model_row(
        conn,
        "default",
        &corpus_row,
        &corpus,
        default_params_for_corpus(&corpus),
    )?;
    record_provenance(
        data_dir,
        &format!("derived:model:{}", corpus_row.version),
        &row.sha256,
        row.artifact_json.len(),
    )?;
    Ok(row)
}

fn insert_corpus_row(
    conn: &Connection,
    corpus: &Corpus,
    raw: &str,
    version: &str,
    source: &str,
) -> Result<CorpusRow> {
    let sha = sha256_hex(raw.as_bytes());
    let vocab_count = corpus.vocab().len() as i64;
    conn.execute(
        "INSERT INTO corpora (version, source, sha256, deck_count, card_count, raw_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            version,
            source,
            sha,
            corpus.decks.len() as i64,
            vocab_count,
            raw
        ],
    )?;
    let id = conn.last_insert_rowid();
    corpus_by_id(conn, id)?.ok_or_else(|| anyhow!("internal_error: inserted corpus missing"))
}

fn seed_if_empty(conn: &Connection, data_dir: &Path) -> Result<()> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM corpora", [], |r| r.get(0))?;
    if count == 0 {
        let corpus = parse_corpus(FIXTURE_CORPUS).map_err(rec_err)?;
        let row = insert_corpus_row(
            conn,
            &corpus,
            FIXTURE_CORPUS,
            &corpus.version,
            "embedded:fixtures/corpus.json",
        )?;
        record_provenance(
            data_dir,
            "embedded:fixtures/corpus.json",
            &row.sha256,
            FIXTURE_CORPUS.len(),
        )?;
    }
    ensure_default_model(conn, data_dir)?;
    Ok(())
}

fn import_corpus_text(
    conn: &Connection,
    data_dir: &Path,
    raw: &str,
    version: Option<String>,
    source: &str,
) -> Result<Value> {
    validate_source(source).map_err(rec_err)?;
    let corpus = parse_corpus(raw).map_err(rec_err)?;
    let version = version.unwrap_or_else(|| corpus.version.clone());
    // Validate that a default model can be trained before replacing the active corpus.
    let _ = build_model(
        &corpus,
        &sha256_hex(raw.as_bytes()),
        default_params_for_corpus(&corpus),
    )
    .map_err(rec_err)?;
    let row = insert_corpus_row(conn, &corpus, raw, &version, source)?;
    record_provenance(data_dir, source, &row.sha256, raw.len())?;
    let model_row = ensure_default_model(conn, data_dir)?;
    Ok(json!({
        "object": "corpus_snapshot",
        "corpus_id": row.id,
        "version": row.version,
        "source": row.source,
        "decks": row.deck_count,
        "cards": row.card_count,
        "bytes": raw.len(),
        "sha256": row.sha256,
        "active": true,
        "model_id": model_row.id,
        "model_sha256": model_row.sha256
    }))
}

fn corpora_value(conn: &Connection) -> Result<Value> {
    let active_id = active_corpus(conn)?.map(|c| c.id);
    let mut stmt = conn.prepare(
        "SELECT id, version, source, sha256, deck_count, card_count, imported_at
         FROM corpora ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(json!({
            "id": row.get::<_, i64>(0)?,
            "version": row.get::<_, String>(1)?,
            "source": row.get::<_, String>(2)?,
            "sha256": row.get::<_, String>(3)?,
            "deck_count": row.get::<_, i64>(4)?,
            "card_count": row.get::<_, i64>(5)?,
            "imported_at": row.get::<_, String>(6)?,
        }))
    })?;
    let mut corpora = Vec::new();
    for row in rows {
        let mut v = row?;
        v["active"] = json!(active_id == v["id"].as_i64());
        corpora.push(v);
    }
    Ok(json!({"count": corpora.len(), "active_id": active_id, "corpora": corpora}))
}

fn corpus_value(conn: &Connection) -> Result<Value> {
    let row = active_corpus_required(conn)?;
    let corpus: Value = serde_json::from_str(&row.raw_json)?;
    Ok(json!({
        "object": "corpus",
        "id": row.id,
        "version": row.version,
        "source": row.source,
        "sha256": row.sha256,
        "deck_count": row.deck_count,
        "card_count": row.card_count,
        "imported_at": row.imported_at,
        "corpus": corpus
    }))
}

fn corpus_snapshot_value(conn: &Connection, id: i64) -> Result<Value> {
    let row = corpus_by_id(conn, id)?
        .ok_or_else(|| anyhow!("corpus_not_found: no corpus {id}"))?;
    let active_id = active_corpus(conn)?.map(|c| c.id);
    Ok(json!({
        "id": row.id,
        "version": row.version,
        "source": row.source,
        "sha256": row.sha256,
        "deck_count": row.deck_count,
        "card_count": row.card_count,
        "raw_bytes": row.raw_json.len(),
        "imported_at": row.imported_at,
        "active": active_id == Some(row.id)
    }))
}

fn models_value(conn: &Connection) -> Result<Value> {
    let active_model_id = active_corpus(conn)?
        .and_then(|c| latest_compatible_model(conn, &c.sha256).ok().flatten())
        .map(|m| m.id);
    let mut stmt = conn.prepare(
        "SELECT id, name, corpus_id, corpus_version, corpus_sha256, clusters, seed, iterations,
                artifact_json, sha256, created_at
         FROM models ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], model_row_from_row)?;
    let mut models = Vec::new();
    for row in rows {
        models.push(row?.summary(active_model_id));
    }
    Ok(json!({"count": models.len(), "active_id": active_model_id, "models": models}))
}

fn parse_params_from_value(doc: &Value) -> Result<KMeansParams> {
    let default = KMeansParams::default();
    let clusters = doc
        .get("clusters")
        .and_then(|v| v.as_u64())
        .map(|v| v as usize)
        .unwrap_or(default.clusters);
    let seed = doc
        .get("seed")
        .and_then(|v| v.as_u64())
        .unwrap_or(default.seed);
    let iterations = doc
        .get("iterations")
        .and_then(|v| v.as_u64())
        .map(|v| v as usize)
        .unwrap_or(default.iterations);
    Ok(params(clusters, seed, iterations))
}

fn with_context_data_dir<T>(
    conn: &Connection,
    data_dir: &Path,
    f: impl FnOnce(&RecContext<'_>) -> Result<T>,
) -> Result<T> {
    let corpus_row = active_corpus_required(conn)?;
    let model_row = ensure_default_model(conn, data_dir)?;
    let corpus = parse_corpus(&corpus_row.raw_json).map_err(rec_err)?;
    let model = model_row.model()?;
    let ctx = RecContext::new(&corpus, &model, &corpus_row.sha256).map_err(rec_err)?;
    f(&ctx)
}

fn insert_evaluation(
    conn: &Connection,
    corpus_row: &CorpusRow,
    p: KMeansParams,
    result: &Value,
) -> Result<(i64, String)> {
    let result_json = serde_json::to_string_pretty(result)?;
    let canonical = serde_json::to_string(result)?;
    let sha = sha256_hex(canonical.as_bytes());
    let params_json = serde_json::to_string(&p)?;
    conn.execute(
        "INSERT INTO evaluations (corpus_id, corpus_version, corpus_sha256, params_json, result_json, sha256)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            corpus_row.id,
            corpus_row.version,
            corpus_row.sha256,
            params_json,
            result_json,
            sha
        ],
    )?;
    let id = conn.last_insert_rowid();
    let created_at: String = conn.query_row(
        "SELECT created_at FROM evaluations WHERE id = ?1",
        [id],
        |r| r.get(0),
    )?;
    Ok((id, created_at))
}

fn evaluations_value(conn: &Connection) -> Result<Value> {
    let mut stmt = conn.prepare(
        "SELECT id, corpus_id, corpus_version, corpus_sha256, params_json, result_json, sha256, created_at
         FROM evaluations ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, String>(5)?,
            row.get::<_, String>(6)?,
            row.get::<_, String>(7)?,
        ))
    })?;
    let mut evaluations = Vec::new();
    for row in rows {
        let (id, corpus_id, corpus_version, corpus_sha256, params_json, result_json, sha256, created_at) = row?;
        let metrics = serde_json::from_str::<Value>(&result_json).ok();
        evaluations.push(json!({
            "id": id,
            "corpus_id": corpus_id,
            "corpus_version": corpus_version,
            "corpus_sha256": corpus_sha256,
            "params": serde_json::from_str::<Value>(&params_json).unwrap_or(Value::Null),
            "sha256": sha256,
            "created_at": created_at,
            "card_hit_rate_at_k": metrics.as_ref().and_then(|m| m.pointer("/card_leave_one_out/hit_rate_at_k").cloned()).unwrap_or(Value::Null),
            "deck_top1_accuracy": metrics.as_ref().and_then(|m| m.pointer("/deck_holdout/top1_accuracy").cloned()).unwrap_or(Value::Null)
        }));
    }
    Ok(json!({"count": evaluations.len(), "evaluations": evaluations}))
}

fn evaluation_value(conn: &Connection, id: i64) -> Result<Value> {
    let row = conn
        .query_row(
            "SELECT id, corpus_id, corpus_version, corpus_sha256, params_json, result_json, sha256, created_at
             FROM evaluations WHERE id = ?1",
            [id],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| anyhow!("evaluation_not_found: no evaluation {id}"))?;
    let result: Value = serde_json::from_str(&row.5)?;
    Ok(json!({
        "id": row.0,
        "corpus_id": row.1,
        "corpus_version": row.2,
        "corpus_sha256": row.3,
        "params": serde_json::from_str::<Value>(&row.4).unwrap_or(Value::Null),
        "sha256": row.6,
        "created_at": row.7,
        "evaluation": result
    }))
}

fn export_state(conn: &Connection) -> Result<Value> {
    let active = active_corpus_required(conn)?;
    let corpora = corpora_value(conn)?;
    let models = models_value(conn)?;
    let evaluations = evaluations_value(conn)?;
    Ok(json!({
        "schema": STATE_SCHEMA,
        "port": PORT_ID,
        "active_corpus": {
            "id": active.id,
            "version": active.version,
            "source": active.source,
            "sha256": active.sha256,
            "deck_count": active.deck_count,
            "card_count": active.card_count,
            "raw_json": active.raw_json
        },
        "corpora": corpora["corpora"],
        "models": models["models"],
        "evaluations": evaluations["evaluations"]
    }))
}

fn import_state(conn: &Connection, data_dir: &Path, doc: &Value, source: &str) -> Result<Value> {
    let active = doc
        .get("active_corpus")
        .ok_or_else(|| anyhow!("bad_request: state document missing active_corpus"))?;
    let raw = match active.get("raw_json") {
        Some(Value::String(s)) => s.clone(),
        Some(other) => serde_json::to_string(other)?,
        None => bail!("bad_request: state document missing active_corpus.raw_json"),
    };
    let version = active
        .get("version")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let summary = import_corpus_text(conn, data_dir, &raw, version, source)?;
    Ok(json!({
        "object": "state_import",
        "imported": true,
        "kind": "state-corpus",
        "version": summary["version"],
        "decks": summary["decks"],
        "cards": summary["cards"],
        "sha256": summary["sha256"],
        "corpus_id": summary["corpus_id"],
        "model_id": summary["model_id"],
        "source": source
    }))
}

fn import_any(conn: &Connection, data_dir: &Path, raw: &str, source: &str) -> Result<Value> {
    let trimmed = raw.trim();
    if trimmed.starts_with('{') {
        if let Ok(doc) = serde_json::from_str::<Value>(trimmed) {
            if doc.get("schema").and_then(|v| v.as_str()) == Some(STATE_SCHEMA) {
                return import_state(conn, data_dir, &doc, source);
            }
        }
    }
    import_corpus_text(conn, data_dir, raw, None, source)
}

fn provenance_entries(data_dir: &Path) -> Result<Vec<Value>> {
    let path = data_dir.join("provenance.jsonl");
    let mut entries = Vec::new();
    if path.exists() {
        let raw = fs::read_to_string(&path)?;
        for line in raw.lines().filter(|l| !l.trim().is_empty()) {
            if let Ok(v) = serde_json::from_str::<Value>(line) {
                entries.push(v);
            }
        }
    }
    Ok(entries)
}

fn provenance_value(data_dir: &Path) -> Result<Value> {
    let entries = provenance_entries(data_dir)?;
    Ok(json!({"count": entries.len(), "entries": entries}))
}

fn status_value(conn: &Connection, data_dir: &Path) -> Result<Value> {
    let corpus_row = active_corpus_required(conn)?;
    let model_row = ensure_default_model(conn, data_dir)?;
    let count = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0);
    let hashes: Vec<Value> = fixture_hashes()
        .iter()
        .map(|(name, sha, bytes)| json!({"name": name, "sha256": sha, "bytes": bytes}))
        .collect();
    let active_model = json!({
        "id": model_row.id,
        "name": model_row.name,
        "sha256": model_row.sha256,
        "clusters": model_row.clusters,
        "seed": model_row.seed,
        "iterations": model_row.iterations,
        "corpus_version": model_row.corpus_version,
        "corpus_sha256": model_row.corpus_sha256
    });
    let active_corpus_json = json!({
        "id": corpus_row.id,
        "version": corpus_row.version,
        "source": corpus_row.source,
        "sha256": corpus_row.sha256,
        "deck_count": corpus_row.deck_count,
        "card_count": corpus_row.card_count,
        "imported_at": corpus_row.imported_at
    });
    Ok(json!({
        "port": PORT_ID,
        "version": port_core::VERSION,
        "runtime": "rust-single-binary",
        "single_binary": true,
        "python_runtime": false,
        "numpy_required": false,
        "network": "disabled",
        "scraping": "refused",
        "local_corpus_only": true,
        "decks": corpus_row.deck_count,
        "cards": corpus_row.card_count,
        "corpora": count("SELECT COUNT(*) FROM corpora"),
        "models": count("SELECT COUNT(*) FROM models"),
        "evaluations": count("SELECT COUNT(*) FROM evaluations"),
        "active_corpus": active_corpus_json,
        "active_model": active_model,
        "routes": ROUTE_COUNT,
        "score_weights": {
            "cards": {"co_occurrence": 0.50, "profile_similarity": 0.30, "cluster_affinity": 0.20},
            "decks": {"quantity_cosine": 0.55, "seed_containment": 0.25, "jaccard_overlap": 0.20}
        },
        "attribution": ATTRIBUTION,
        "fixture_hashes": hashes,
        "ui_assets": OwnAssets::iter().count(),
        "shared_ui_assets": port_ui::asset_count()
    }))
}

// ---------------------------------------------------------------------------
// Seed resolution shared by CLI and HTTP
// ---------------------------------------------------------------------------

fn seed_counts_from_deck(ctx: &RecContext<'_>, deck_id: &str) -> Result<(Vec<CardCount>, String)> {
    let deck = ctx
        .corpus
        .decks
        .iter()
        .find(|d| d.id == deck_id)
        .ok_or_else(|| anyhow!("deck_not_found: no deck {deck_id}"))?;
    let map: BTreeMap<String, u32> = deck.card_map();
    let seeds = map
        .into_iter()
        .map(|(name, qty)| CardCount { name, qty })
        .collect();
    Ok((seeds, deck.id.clone()))
}

fn resolve_cli_seeds(
    args: &RecommendArgs,
    ctx: &RecContext<'_>,
) -> Result<(Vec<CardCount>, Option<String>, String)> {
    let provided = [
        args.deck.is_some(),
        args.file.is_some(),
        args.deck_id.is_some(),
        args.commander.is_some(),
        args.cards.is_some(),
    ]
    .iter()
    .filter(|b| **b)
    .count();
    if provided == 0 {
        bail!("bad_query: provide --deck, --file, --deck-id, --commander or --cards");
    }
    if provided > 1 {
        bail!("bad_query: provide exactly one seed source");
    }
    if let Some(id) = &args.deck_id {
        let (seeds, deck_id) = seed_counts_from_deck(ctx, id)?;
        return Ok((seeds, Some(deck_id), "deck_id".to_string()));
    }
    if let Some(cmd) = &args.commander {
        return Ok((
            vec![CardCount {
                name: cmd.trim().to_string(),
                qty: 1,
            }],
            None,
            "commander".to_string(),
        ));
    }
    let (raw, source) = if let Some(text) = &args.deck {
        let text = if text == "-" { read_text(Path::new("-"))? } else { text.clone() };
        (text, "deck")
    } else if let Some(path) = &args.file {
        (read_text(path)?, "file")
    } else {
        (args.cards.clone().unwrap_or_default(), "cards")
    };
    let seeds = parse_card_list(&raw).map_err(rec_err)?;
    Ok((seeds, None, source.to_string()))
}

fn resolve_http_seeds(
    body: &str,
    ctx: &RecContext<'_>,
) -> Result<(Vec<CardCount>, Option<String>, String, usize)> {
    let doc: Value = if body.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(body)
            .map_err(|e| anyhow!("bad_request: invalid JSON body: {e}"))?
    };
    if !doc.is_object() {
        bail!("bad_request: request body must be a JSON object");
    }
    let deck = doc.get("deck").and_then(|v| v.as_str());
    let deck_id = doc.get("deck_id").and_then(|v| v.as_str());
    let commander = doc.get("commander").and_then(|v| v.as_str());
    let cards_text = match doc.get("cards") {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Array(arr)) => {
            let mut lines = Vec::new();
            for v in arr {
                let s = v
                    .as_str()
                    .ok_or_else(|| anyhow!("bad_request: cards array must contain strings"))?;
                lines.push(s.to_string());
            }
            Some(lines.join("\n"))
        }
        Some(Value::Null) | None => None,
        _ => bail!("bad_request: cards must be a string or array of strings"),
    };
    let provided = [deck.is_some(), deck_id.is_some(), commander.is_some(), cards_text.is_some()]
        .iter()
        .filter(|b| **b)
        .count();
    if provided == 0 {
        bail!("bad_query: provide deck, deck_id, commander or cards");
    }
    if provided > 1 {
        bail!("bad_query: provide exactly one seed source");
    }
    let limit = match doc.get("limit") {
        None | Some(Value::Null) => 10usize,
        Some(v) => v
            .as_u64()
            .map(|n| n as usize)
            .ok_or_else(|| anyhow!("bad_query: limit must be a positive integer"))?,
    };
    if limit == 0 {
        bail!("bad_query: limit must be at least 1");
    }
    if let Some(id) = deck_id {
        let (seeds, deck_id) = seed_counts_from_deck(ctx, id)?;
        return Ok((seeds, Some(deck_id), "deck_id".to_string(), limit));
    }
    if let Some(cmd) = commander {
        return Ok((
            vec![CardCount {
                name: cmd.trim().to_string(),
                qty: 1,
            }],
            None,
            "commander".to_string(),
            limit,
        ));
    }
    if let Some(text) = cards_text {
        let seeds = parse_card_list(&text).map_err(rec_err)?;
        return Ok((seeds, None, "cards".to_string(), limit));
    }
    let seeds = parse_card_list(deck.unwrap_or("")).map_err(rec_err)?;
    Ok((seeds, None, "deck".to_string(), limit))
}

// ---------------------------------------------------------------------------
// CLI dispatch
// ---------------------------------------------------------------------------

fn run() -> Result<()> {
    let cli = Cli::parse();
    let data_dir = resolve_data_dir(PORT_ID, cli.data_dir.as_deref())?;
    let conn = open_db(&data_dir, &[("0001_init", MIGRATION_SQL)])?;
    seed_if_empty(&conn, &data_dir)?;

    let mut global_import: Option<Value> = None;
    if let Some(path) = &cli.import {
        let raw = read_text(path)?;
        let source = format!("file:{}", path.display());
        let summary = import_any(&conn, &data_dir, &raw, &source)?;
        global_import = Some(summary.clone());
        eprintln!("imported {}", path.display());
    }
    let mut global_export: Option<Value> = None;
    if let Some(path) = &cli.export {
        let doc = export_state(&conn)?;
        let text = serde_json::to_string_pretty(&doc)?;
        write_text(path, &text)?;
        global_export = Some(json!({
            "exported": true,
            "file": path.display().to_string(),
            "bytes": text.len(),
            "sha256": sha256_hex(text.as_bytes())
        }));
        eprintln!("exported state to {}", path.display());
    }

    let command = cli.command;
    if command.is_none() {
        if let Some(v) = global_import {
            print_json(&v);
            return Ok(());
        }
        if let Some(v) = global_export {
            print_json(&v);
            return Ok(());
        }
        print_json(&status_value(&conn, &data_dir)?);
        return Ok(());
    }

    match command.unwrap() {
        Command::Serve { addr } => {
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(serve(addr, conn, data_dir))?;
            Ok(())
        }
        Command::Status => {
            print_json(&status_value(&conn, &data_dir)?);
            Ok(())
        }
        Command::SampleCorpus => {
            print!("{FIXTURE_CORPUS}");
            Ok(())
        }
        Command::Corpus => {
            let row = active_corpus_required(&conn)?;
            let doc: Value = serde_json::from_str(&row.raw_json)?;
            print_json(&doc);
            Ok(())
        }
        Command::ImportCorpus {
            file,
            version,
            source,
        } => {
            let raw = read_text(&file)?;
            let source = source.unwrap_or_else(|| format!("file:{}", file.display()));
            let summary = import_corpus_text(&conn, &data_dir, &raw, version, &source)?;
            print_json(&summary);
            Ok(())
        }
        Command::ExportCorpus { out } => match out {
            Some(path) => {
                let row = active_corpus_required(&conn)?;
                write_text(&path, &row.raw_json)?;
                print_json(&json!({
                    "exported": true,
                    "file": path.display().to_string(),
                    "bytes": row.raw_json.len(),
                    "sha256": sha256_hex(row.raw_json.as_bytes()),
                    "version": row.version
                }));
                Ok(())
            }
            None => {
                let row = active_corpus_required(&conn)?;
                print!("{}", row.raw_json);
                Ok(())
            }
        },
        Command::Corpora => {
            print_json(&corpora_value(&conn)?);
            Ok(())
        }
        Command::CorpusSnapshot { id } => {
            print_json(&corpus_snapshot_value(&conn, id)?);
            Ok(())
        }
        Command::Features => {
            let corpus_row = active_corpus_required(&conn)?;
            let model_row = ensure_default_model(&conn, &data_dir)?;
            let corpus = parse_corpus(&corpus_row.raw_json).map_err(rec_err)?;
            let model = model_row.model()?;
            let ctx = RecContext::new(&corpus, &model, &corpus_row.sha256).map_err(rec_err)?;
            print_json(&ctx.features());
            Ok(())
        }
        Command::Clusters {
            clusters,
            seed,
            iterations,
        } => {
            let corpus_row = active_corpus_required(&conn)?;
            let corpus = parse_corpus(&corpus_row.raw_json).map_err(rec_err)?;
            let model = build_model(
                &corpus,
                &corpus_row.sha256,
                params(clusters, seed, iterations),
            )
            .map_err(rec_err)?;
            print_json(&clusters_view(&corpus, &model));
            Ok(())
        }
        Command::Similar { card, limit } => {
            let out = with_context_data_dir(&conn, &data_dir, |ctx| {
                ctx.similar(&card, limit).map_err(rec_err)
            })?;
            print_json(&out);
            Ok(())
        }
        Command::Versatile { limit } => {
            let out = with_context_data_dir(&conn, &data_dir, |ctx| {
                ctx.versatile(limit).map_err(rec_err)
            })?;
            print_json(&out);
            Ok(())
        }
        Command::RecommendCards(args) => {
            let out = with_context_data_dir(&conn, &data_dir, |ctx| {
                let (seeds, _, source) = resolve_cli_seeds(&args, ctx)?;
                ctx.recommend_cards(&seeds, &source, args.limit)
                    .map_err(rec_err)
            })?;
            print_json(&out);
            Ok(())
        }
        Command::RecommendDecks(args) => {
            let out = with_context_data_dir(&conn, &data_dir, |ctx| {
                let (seeds, exclude, source) = resolve_cli_seeds(&args, ctx)?;
                ctx.recommend_decks(&seeds, exclude.as_deref(), &source, args.limit)
                    .map_err(rec_err)
            })?;
            print_json(&out);
            Ok(())
        }
        Command::Eval {
            clusters,
            seed,
            iterations,
            k,
        } => {
            let corpus_row = active_corpus_required(&conn)?;
            let corpus = parse_corpus(&corpus_row.raw_json).map_err(rec_err)?;
            let p = params(clusters, seed, iterations);
            let model = build_model(&corpus, &corpus_row.sha256, p).map_err(rec_err)?;
            let result = run_evaluation(&corpus, &model, &corpus_row.sha256, k).map_err(rec_err)?;
            let (id, created_at) = insert_evaluation(&conn, &corpus_row, p, &result)?;
            let mut out = result;
            out["evaluation_id"] = json!(id);
            out["created_at"] = json!(created_at);
            print_json(&out);
            Ok(())
        }
        Command::Train(args) => {
            let corpus_row = active_corpus_required(&conn)?;
            let corpus = parse_corpus(&corpus_row.raw_json).map_err(rec_err)?;
            let p = params(args.clusters, args.seed, args.iterations);
            let name = args.name.unwrap_or_else(|| "trained".to_string());
            let row = insert_model_row(&conn, &name, &corpus_row, &corpus, p)?;
            record_provenance(
                &data_dir,
                &format!("derived:model:{}", corpus_row.version),
                &row.sha256,
                row.artifact_json.len(),
            )?;
            print_json(&row.detail()?);
            Ok(())
        }
        Command::Models => {
            print_json(&models_value(&conn)?);
            Ok(())
        }
        Command::Model { id } => {
            let row = match id {
                Some(id) => model_by_id(&conn, id)?
                    .ok_or_else(|| anyhow!("model_not_found: no model {id}"))?,
                None => ensure_default_model(&conn, &data_dir)?,
            };
            print_json(&row.detail()?);
            Ok(())
        }
        Command::ExportModel { out } => {
            let row = ensure_default_model(&conn, &data_dir)?;
            match out {
                Some(path) => {
                    write_text(&path, &row.artifact_json)?;
                    print_json(&json!({
                        "exported": true,
                        "file": path.display().to_string(),
                        "bytes": row.artifact_json.len(),
                        "sha256": sha256_hex(row.artifact_json.as_bytes()),
                        "model_sha256": row.sha256,
                        "model_id": row.id
                    }));
                }
                None => print!("{}", row.artifact_json),
            }
            Ok(())
        }
        Command::ImportModel { file, name } => {
            let raw = read_text(&file)?;
            let summary = import_model_text(&conn, &data_dir, &raw, name)?;
            print_json(&summary);
            Ok(())
        }
        Command::Evaluations => {
            print_json(&evaluations_value(&conn)?);
            Ok(())
        }
        Command::Evaluation { id } => {
            print_json(&evaluation_value(&conn, id)?);
            Ok(())
        }
        Command::Provenance => {
            print_json(&provenance_value(&data_dir)?);
            Ok(())
        }
        Command::Export { file } => {
            let doc = export_state(&conn)?;
            let text = serde_json::to_string_pretty(&doc)?;
            write_text(&file, &text)?;
            print_json(&json!({
                "exported": true,
                "file": file.display().to_string(),
                "bytes": text.len(),
                "sha256": sha256_hex(text.as_bytes())
            }));
            Ok(())
        }
        Command::Import { file, source } => {
            let raw = read_text(&file)?;
            let src = source.unwrap_or_else(|| format!("cli:import:{}", file.display()));
            print_json(&import_any(&conn, &data_dir, &raw, &src)?);
            Ok(())
        }
    }
}

fn import_model_text(
    conn: &Connection,
    data_dir: &Path,
    raw: &str,
    name: Option<String>,
) -> Result<Value> {
    let model = parse_model(raw).map_err(rec_err)?;
    let corpus_row = active_corpus_required(conn)?;
    validate_model_for_corpus(&model, &parse_corpus(&corpus_row.raw_json).map_err(rec_err)?, &corpus_row.sha256)
        .map_err(rec_err)?;
    let artifact_json = serde_json::to_string_pretty(&model)?;
    let sha = model.digest();
    let name = name.unwrap_or_else(|| "imported".to_string());
    conn.execute(
        "INSERT INTO models (name, corpus_id, corpus_version, corpus_sha256, clusters, seed, iterations,
                             artifact_json, sha256)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            name,
            corpus_row.id,
            corpus_row.version,
            corpus_row.sha256,
            model.params.clusters as i64,
            model.params.seed as i64,
            model.params.iterations as i64,
            artifact_json,
            sha
        ],
    )?;
    let id = conn.last_insert_rowid();
    record_provenance(
        data_dir,
        &format!("imported:model:{name}"),
        &sha,
        artifact_json.len(),
    )?;
    Ok(json!({
        "object": "model_import",
        "imported": true,
        "model_id": id,
        "name": name,
        "corpus_version": corpus_row.version,
        "corpus_sha256": corpus_row.sha256,
        "clusters": model.params.clusters,
        "seed": model.params.seed,
        "iterations": model.params.iterations,
        "sha256": sha,
        "bytes": artifact_json.len(),
        "active": true
    }))
}

// ---------------------------------------------------------------------------
// HTTP
// ---------------------------------------------------------------------------

fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(http_healthz))
        .route("/api/status", get(http_status))
        .route("/api/corpus", get(http_corpus))
        .route("/api/corpora", get(http_corpora))
        .route("/api/corpora/{id}", get(http_corpus_snapshot))
        .route("/api/import-corpus", post(http_import_corpus))
        .route("/api/export-corpus", get(http_export_corpus))
        .route("/api/features", get(http_features))
        .route("/api/clusters", get(http_clusters_get).post(http_clusters_post))
        .route("/api/similar", get(http_similar))
        .route("/api/versatile", get(http_versatile))
        .route("/api/recommend-cards", post(http_recommend_cards))
        .route("/api/recommend-decks", post(http_recommend_decks))
        .route("/api/eval", post(http_eval))
        .route("/api/evaluations", get(http_evaluations))
        .route("/api/evaluations/{id}", get(http_evaluation))
        .route("/api/model", get(http_model))
        .route("/api/models", get(http_models))
        .route("/api/models/{id}", get(http_model_by_id))
        .route("/api/train", post(http_train))
        .route("/api/export-model", get(http_export_model))
        .route("/api/import-model", post(http_import_model))
        .route("/api/provenance", get(http_provenance))
        .route("/api/export", get(http_export))
        .route("/api/import", post(http_import))
        .route("/api/sample-corpus", get(http_sample_corpus))
        .route("/static/{*path}", get(http_static))
        .route("/assets/{*path}", get(http_shared_asset))
        .route("/about", get(http_ui_root))
        .route("/", get(http_ui_root))
        .fallback(http_fallback)
        .with_state(state)
}

async fn serve(addr: String, conn: Connection, data_dir: PathBuf) -> Result<()> {
    let state = AppState {
        db: Arc::new(Mutex::new(conn)),
        data_dir: Arc::new(data_dir),
    };
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .with_context(|| format!("bind {addr}"))?;
    eprintln!("port-p28-mtgrecommender listening on http://{addr}");
    axum::serve(listener, build_router(state)).await?;
    Ok(())
}

fn error_json(code: u16, error: &str, detail: &str) -> Value {
    json!({"error": error, "code": code, "detail": detail})
}

fn json_status(status: StatusCode, body: Value) -> Response {
    (status, Json(body)).into_response()
}

fn error_response(err: anyhow::Error) -> Response {
    let msg = format!("{err:#}");
    let code = msg.split(':').next().unwrap_or("error").trim().to_string();
    let status = match code.as_str() {
        "bad_request" | "bad_query" | "bad_corpus" | "bad_model" | "model_mismatch" => {
            StatusCode::BAD_REQUEST
        }
        c if c.ends_with("_not_found") || c == "not_found" => StatusCode::NOT_FOUND,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    json_status(status, error_json(status.as_u16(), &code, &msg))
}

fn api_response(result: Result<Value>) -> Response {
    match result {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err(e) => error_response(e),
    }
}

fn parse_body(body: &str) -> Result<Value> {
    serde_json::from_str::<Value>(body).map_err(|e| anyhow!("bad_request: invalid JSON body: {e}"))
}

async fn http_healthz(State(state): State<AppState>) -> Json<Value> {
    let guard = state.db.lock().ok();
    let (decks, cards, corpora, models, evaluations) = match guard {
        Some(conn) => {
            let active = active_corpus(&conn).ok().flatten();
            (
                active.as_ref().map(|c| c.deck_count).unwrap_or(0),
                active.as_ref().map(|c| c.card_count).unwrap_or(0),
                conn.query_row("SELECT COUNT(*) FROM corpora", [], |r| r.get::<_, i64>(0)).unwrap_or(0),
                conn.query_row("SELECT COUNT(*) FROM models", [], |r| r.get::<_, i64>(0)).unwrap_or(0),
                conn.query_row("SELECT COUNT(*) FROM evaluations", [], |r| r.get::<_, i64>(0)).unwrap_or(0),
            )
        }
        None => (0, 0, 0, 0, 0),
    };
    let hashes: Vec<Value> = fixture_hashes()
        .iter()
        .map(|(name, sha, bytes)| json!({"name": name, "sha256": sha, "bytes": bytes}))
        .collect();
    Json(health_payload(
        PORT_ID,
        json!({
            "decks": decks,
            "cards": cards,
            "corpora": corpora,
            "models": models,
            "evaluations": evaluations,
            "routes": ROUTE_COUNT,
            "ui_assets": OwnAssets::iter().count(),
            "shared_ui_assets": port_ui::asset_count(),
            "fixture_hashes": hashes
        }),
    ))
}

async fn http_status(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        status_value(&conn, &state.data_dir)
    })())
}

async fn http_corpus(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        corpus_value(&conn)
    })())
}

async fn http_corpora(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        corpora_value(&conn)
    })())
}

async fn http_corpus_snapshot(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        corpus_snapshot_value(&conn, id)
    })())
}

async fn http_import_corpus(State(state): State<AppState>, body: String) -> Response {
    let result: Result<Value> = (|| {
        let trimmed = body.trim();
        let parsed: Option<Value> = if trimmed.starts_with('{') {
            serde_json::from_str::<Value>(trimmed).ok()
        } else {
            None
        };
        let (raw, version, source) = if let Some(doc) = &parsed {
            if let Some(Value::String(raw)) = doc.get("raw").cloned() {
                (
                    raw,
                    doc.get("version").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    doc.get("source")
                        .and_then(|v| v.as_str())
                        .unwrap_or("http:import-corpus")
                        .to_string(),
                )
            } else {
                (
                    body.clone(),
                    doc.get("version").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    doc.get("source")
                        .and_then(|v| v.as_str())
                        .unwrap_or("http:import-corpus")
                        .to_string(),
                )
            }
        } else {
            bail!("bad_request: import-corpus requires a JSON corpus document");
        };
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        import_corpus_text(&conn, &state.data_dir, &raw, version, &source)
    })();
    api_response(result)
}

async fn http_export_corpus(State(state): State<AppState>) -> Response {
    let res: Result<String> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let row = active_corpus_required(&conn)?;
        Ok(row.raw_json)
    })();
    match res {
        Ok(raw) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
            raw,
        )
            .into_response(),
        Err(e) => error_response(e),
    }
}

async fn http_features(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        with_context_data_dir(&conn, &state.data_dir, |ctx| Ok(ctx.features()))
    })())
}

async fn http_clusters_get(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let corpus_row = active_corpus_required(&conn)?;
        let model_row = ensure_default_model(&conn, &state.data_dir)?;
        let corpus = parse_corpus(&corpus_row.raw_json).map_err(rec_err)?;
        let model = model_row.model()?;
        Ok(clusters_view(&corpus, &model))
    })())
}

async fn http_clusters_post(State(state): State<AppState>, body: String) -> Response {
    let result: Result<Value> = (|| {
        let doc: Value = if body.trim().is_empty() {
            json!({})
        } else {
            parse_body(&body)?
        };
        let p = parse_params_from_value(&doc)?;
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let corpus_row = active_corpus_required(&conn)?;
        let corpus = parse_corpus(&corpus_row.raw_json).map_err(rec_err)?;
        let model = build_model(&corpus, &corpus_row.sha256, p).map_err(rec_err)?;
        Ok(clusters_view(&corpus, &model))
    })();
    api_response(result)
}

async fn http_similar(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response((|| {
        let card = query
            .get("card")
            .ok_or_else(|| anyhow!("bad_query: card query parameter is required"))?;
        let limit = match query.get("limit") {
            Some(l) => l
                .parse::<usize>()
                .map_err(|_| anyhow!("bad_query: limit must be a positive integer"))?,
            None => 10,
        };
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        with_context_data_dir(&conn, &state.data_dir, |ctx| {
            ctx.similar(card, limit).map_err(rec_err)
        })
    })())
}

async fn http_versatile(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    api_response((|| {
        let limit = match query.get("limit") {
            Some(l) => l
                .parse::<usize>()
                .map_err(|_| anyhow!("bad_query: limit must be a positive integer"))?,
            None => 10,
        };
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        with_context_data_dir(&conn, &state.data_dir, |ctx| {
            ctx.versatile(limit).map_err(rec_err)
        })
    })())
}

async fn http_recommend_cards(State(state): State<AppState>, body: String) -> Response {
    let result: Result<Value> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        with_context_data_dir(&conn, &state.data_dir, |ctx| {
            let (seeds, _, source, limit) = resolve_http_seeds(&body, ctx)?;
            ctx.recommend_cards(&seeds, &source, limit)
                .map_err(rec_err)
        })
    })();
    api_response(result)
}

async fn http_recommend_decks(State(state): State<AppState>, body: String) -> Response {
    let result: Result<Value> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        with_context_data_dir(&conn, &state.data_dir, |ctx| {
            let (seeds, exclude, source, limit) = resolve_http_seeds(&body, ctx)?;
            ctx.recommend_decks(&seeds, exclude.as_deref(), &source, limit)
                .map_err(rec_err)
        })
    })();
    api_response(result)
}

async fn http_eval(State(state): State<AppState>, body: String) -> Response {
    let result: Result<Value> = (|| {
        let doc: Value = if body.trim().is_empty() {
            json!({})
        } else {
            parse_body(&body)?
        };
        let p = parse_params_from_value(&doc)?;
        let k = match doc.get("k") {
            None | Some(Value::Null) => 5usize,
            Some(v) => v
                .as_u64()
                .map(|n| n as usize)
                .ok_or_else(|| anyhow!("bad_query: k must be a positive integer"))?,
        };
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let corpus_row = active_corpus_required(&conn)?;
        let corpus = parse_corpus(&corpus_row.raw_json).map_err(rec_err)?;
        let model = build_model(&corpus, &corpus_row.sha256, p).map_err(rec_err)?;
        let eval = run_evaluation(&corpus, &model, &corpus_row.sha256, k).map_err(rec_err)?;
        let (id, created_at) = insert_evaluation(&conn, &corpus_row, p, &eval)?;
        let mut out = eval;
        out["evaluation_id"] = json!(id);
        out["created_at"] = json!(created_at);
        Ok(out)
    })();
    api_response(result)
}

async fn http_evaluations(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        evaluations_value(&conn)
    })())
}

async fn http_evaluation(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        evaluation_value(&conn, id)
    })())
}

async fn http_model(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let row = ensure_default_model(&conn, &state.data_dir)?;
        row.detail()
    })())
}

async fn http_models(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        models_value(&conn)
    })())
}

async fn http_model_by_id(State(state): State<AppState>, AxPath(id): AxPath<i64>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let row = model_by_id(&conn, id)?
            .ok_or_else(|| anyhow!("model_not_found: no model {id}"))?;
        row.detail()
    })())
}

async fn http_train(State(state): State<AppState>, body: String) -> Response {
    let result: Result<Value> = (|| {
        let doc: Value = if body.trim().is_empty() {
            json!({})
        } else {
            parse_body(&body)?
        };
        let p = parse_params_from_value(&doc)?;
        let name = doc
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("trained")
            .to_string();
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let corpus_row = active_corpus_required(&conn)?;
        let corpus = parse_corpus(&corpus_row.raw_json).map_err(rec_err)?;
        let row = insert_model_row(&conn, &name, &corpus_row, &corpus, p)?;
        record_provenance(
            &state.data_dir,
            &format!("derived:model:{}", corpus_row.version),
            &row.sha256,
            row.artifact_json.len(),
        )?;
        row.detail()
    })();
    api_response(result)
}

async fn http_export_model(State(state): State<AppState>) -> Response {
    let res: Result<String> = (|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        let row = ensure_default_model(&conn, &state.data_dir)?;
        Ok(row.artifact_json)
    })();
    match res {
        Ok(raw) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
            raw,
        )
            .into_response(),
        Err(e) => error_response(e),
    }
}

async fn http_import_model(State(state): State<AppState>, body: String) -> Response {
    let result: Result<Value> = (|| {
        let doc = parse_body(&body)?;
        let (raw, name) = if let Some(Value::String(s)) = doc.get("raw") {
            (
                s.clone(),
                doc.get("name").and_then(|v| v.as_str()).map(|s| s.to_string()),
            )
        } else {
            (
                body.clone(),
                doc.get("name").and_then(|v| v.as_str()).map(|s| s.to_string()),
            )
        };
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        import_model_text(&conn, &state.data_dir, &raw, name)
    })();
    api_response(result)
}

async fn http_provenance(State(state): State<AppState>) -> Response {
    api_response(provenance_value(&state.data_dir))
}

async fn http_export(State(state): State<AppState>) -> Response {
    api_response((|| {
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        export_state(&conn)
    })())
}

async fn http_import(State(state): State<AppState>, body: String) -> Response {
    let result: Result<Value> = (|| {
        let doc = parse_body(&body)?;
        if doc.get("schema").and_then(|v| v.as_str()) != Some(STATE_SCHEMA) {
            bail!("bad_request: expected {STATE_SCHEMA} document");
        }
        let conn = state.db.lock().map_err(|_| anyhow!("lock_poisoned"))?;
        import_state(&conn, &state.data_dir, &doc, "http:import")
    })();
    api_response(result)
}

async fn http_sample_corpus(State(_state): State<AppState>) -> Json<Value> {
    Json(json!({
        "corpus_file": "corpus.json",
        "corpus": serde_json::from_str::<Value>(FIXTURE_CORPUS).unwrap_or(Value::Null),
        "mini_file": "corpus-mini.json",
        "mini": serde_json::from_str::<Value>(FIXTURE_CORPUS_MINI).unwrap_or(Value::Null),
        "sample_deck": FIXTURE_SAMPLE_DECK
    }))
}

fn mime_for(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "application/javascript; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

async fn http_static(AxPath(path): AxPath<String>) -> Response {
    let clean = path.trim_start_matches('/');
    match OwnAssets::get(clean) {
        Some(asset) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, mime_for(clean))],
            asset.data.into_owned(),
        )
            .into_response(),
        None => json_status(
            StatusCode::NOT_FOUND,
            error_json(404, "not_found", &format!("static asset not found: {clean}")),
        ),
    }
}

async fn http_shared_asset(AxPath(path): AxPath<String>) -> Response {
    match port_ui::get(&path) {
        Some((mime, bytes)) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, mime.as_str())],
            bytes,
        )
            .into_response(),
        None => json_status(
            StatusCode::NOT_FOUND,
            error_json(404, "not_found", &format!("shared asset not found: {path}")),
        ),
    }
}

async fn http_ui_root() -> Response {
    match OwnAssets::get("index.html") {
        Some(asset) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
            asset.data.into_owned(),
        )
            .into_response(),
        None => json_status(
            StatusCode::INTERNAL_SERVER_ERROR,
            error_json(500, "internal_error", "embedded UI index missing"),
        ),
    }
}

async fn http_fallback() -> Response {
    json_status(
        StatusCode::NOT_FOUND,
        error_json(404, "not_found", "no such route"),
    )
}
