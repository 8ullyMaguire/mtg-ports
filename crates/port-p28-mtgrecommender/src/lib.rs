//! P28 — clean-room MtGRecommender parity core.
//!
//! Single-binary behavior port of the user-visible MTG deck/card recommender:
//! local deck corpus parsing and feature pipeline, deterministic K-means over
//! deck and card vectors, apparition-ratio card similarity, explainable card
//! and deck recommendations, offline model artefacts and an evaluation harness.
//!
//! No upstream notebook code or `processed_decks` data is copied. The embedded
//! corpus is a small hand-authored clean-room fixture; card names are public
//! game facts and every numeric result comes only from the committed fixture or
//! user-supplied corpora.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

pub const PORT_ID: &str = "p28-mtgrecommender";
pub const ATTRIBUTION: &str = "Clean-room behavior port of StrikingLoo/MtGRecommender (reference/behavior study only; no upstream code or processed_decks data copied).";
pub const CORPUS_SCHEMA: &str = "port-p28-mtgrecommender.corpus.v1";
pub const MODEL_SCHEMA: &str = "port-p28-mtgrecommender.model.v1";
pub const STATE_SCHEMA: &str = "port-p28-mtgrecommender.state.v1";
pub const FIXTURE_CORPUS: &str = include_str!("../fixtures/corpus.json");
pub const FIXTURE_CORPUS_MINI: &str = include_str!("../fixtures/corpus-mini.json");
pub const FIXTURE_SAMPLE_DECK: &str = include_str!("../fixtures/sample-deck.txt");
pub const MIGRATION_SQL: &str = include_str!("../migrations/0001_init.sql");

pub const SCORE_WEIGHTS_CARDS: [(&str, f64); 3] = [
    ("co_occurrence", 0.50),
    ("profile_similarity", 0.30),
    ("cluster_affinity", 0.20),
];
pub const SCORE_WEIGHTS_DECKS: [(&str, f64); 3] = [
    ("quantity_cosine", 0.55),
    ("seed_containment", 0.25),
    ("jaccard_overlap", 0.20),
];

pub fn fixture_hashes() -> Vec<(String, String, usize)> {
    [
        ("fixtures/corpus.json", FIXTURE_CORPUS),
        ("fixtures/corpus-mini.json", FIXTURE_CORPUS_MINI),
        ("fixtures/sample-deck.txt", FIXTURE_SAMPLE_DECK),
        ("migrations/0001_init.sql", MIGRATION_SQL),
    ]
    .iter()
    .map(|(name, text)| {
        (
            name.to_string(),
            port_core::sha256_hex(text.as_bytes()),
            text.len(),
        )
    })
    .collect()
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecError {
    pub code: &'static str,
    pub message: String,
}

impl RecError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for RecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for RecError {}

pub type Result<T> = std::result::Result<T, RecError>;

// ---------------------------------------------------------------------------
// Corpus schema, parsing and decklists
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct CorpusProvenance {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub upstream_copied: bool,
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CardCount {
    pub name: String,
    pub qty: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Deck {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub archetype: Option<String>,
    #[serde(default)]
    pub commander: Option<String>,
    pub cards: Vec<CardCount>,
}

impl Deck {
    /// Card quantity map including the commander as at least one copy.
    pub fn card_map(&self) -> BTreeMap<String, u32> {
        let mut map = BTreeMap::new();
        for cc in &self.cards {
            *map.entry(cc.name.clone()).or_insert(0) += cc.qty;
        }
        if let Some(cmd) = &self.commander {
            let name = cmd.trim();
            if !name.is_empty() {
                map.entry(name.to_string()).or_insert(1);
            }
        }
        map
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Corpus {
    pub schema: String,
    pub version: String,
    #[serde(default)]
    pub provenance: CorpusProvenance,
    pub decks: Vec<Deck>,
}

impl Corpus {
    pub fn vocab(&self) -> Vec<String> {
        let mut names = BTreeSet::new();
        for deck in &self.decks {
            names.extend(deck.card_map().into_keys());
        }
        names.into_iter().collect()
    }

    pub fn card_maps(&self) -> Vec<BTreeMap<String, u32>> {
        self.decks.iter().map(Deck::card_map).collect()
    }
}

pub fn parse_corpus(raw: &str) -> Result<Corpus> {
    let corpus: Corpus = serde_json::from_str(raw)
        .map_err(|e| RecError::new("bad_corpus", format!("invalid corpus JSON: {e}")))?;
    validate_corpus(&corpus)?;
    Ok(corpus)
}

pub fn validate_corpus(corpus: &Corpus) -> Result<()> {
    if corpus.schema != CORPUS_SCHEMA {
        return Err(RecError::new(
            "bad_corpus",
            format!("expected schema {CORPUS_SCHEMA}, got {}", corpus.schema),
        ));
    }
    if corpus.version.trim().is_empty() {
        return Err(RecError::new("bad_corpus", "corpus version is required"));
    }
    if corpus.decks.is_empty() {
        return Err(RecError::new("bad_corpus", "corpus has no decks"));
    }
    let mut ids = BTreeSet::new();
    for deck in &corpus.decks {
        let id = deck.id.trim();
        if id.is_empty() {
            return Err(RecError::new("bad_corpus", "deck id is required"));
        }
        if !ids.insert(id.to_string()) {
            return Err(RecError::new(
                "bad_corpus",
                format!("duplicate deck id: {id}"),
            ));
        }
        if deck.name.trim().is_empty() {
            return Err(RecError::new(
                "bad_corpus",
                format!("deck {id} has an empty name"),
            ));
        }
        if let Some(cmd) = &deck.commander {
            if cmd.trim().is_empty() {
                return Err(RecError::new(
                    "bad_corpus",
                    format!("deck {id} has an empty commander"),
                ));
            }
        }
        if deck.cards.is_empty() {
            return Err(RecError::new(
                "bad_corpus",
                format!("deck {id} has no cards"),
            ));
        }
        let mut seen = BTreeSet::new();
        for cc in &deck.cards {
            let name = cc.name.trim();
            if name.is_empty() {
                return Err(RecError::new(
                    "bad_corpus",
                    format!("deck {id} has an empty card name"),
                ));
            }
            if cc.qty == 0 {
                return Err(RecError::new(
                    "bad_corpus",
                    format!("deck {id} card {name} has qty 0"),
                ));
            }
            if !seen.insert(name.to_string()) {
                return Err(RecError::new(
                    "bad_corpus",
                    format!("deck {id} lists {name} more than once"),
                ));
            }
        }
    }
    Ok(())
}

/// User-supplied corpus/import sources must be local; network URLs are refused.
pub fn validate_source(source: &str) -> Result<()> {
    let s = source.trim().to_ascii_lowercase();
    if s.starts_with("http://") || s.starts_with("https://") || s.starts_with("ftp://") {
        return Err(RecError::new(
            "bad_query",
            "network sources are refused; supply a local file (scraping and network imports are disabled)",
        ));
    }
    Ok(())
}

/// Parse decklist / card-list text: supports `4 Name`, `2x Name`, `Name 1`,
/// plain `Name`, blank lines, `#`/`//` comments, and Deck/Commander/Sideboard
/// section headers. Quantities are merged by card name.
pub fn parse_card_list(text: &str) -> Result<Vec<CardCount>> {
    let mut merged: BTreeMap<String, u32> = BTreeMap::new();
    for (idx, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
            continue;
        }
        let lower = line.trim_end_matches(':').to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "deck" | "main" | "maindeck" | "commander" | "sideboard" | "maybeboard"
        ) {
            continue;
        }
        let cleaned = line.split(" #").next().unwrap_or(line).trim();
        let tokens: Vec<&str> = cleaned.split_whitespace().collect();
        if tokens.is_empty() {
            continue;
        }
        let (qty, name) = if tokens.len() >= 2 {
            let first = tokens[0];
            if let Some(prefix) = first
                .strip_suffix('x')
                .or_else(|| first.strip_suffix('X'))
            {
                if let Ok(q) = prefix.parse::<u32>() {
                    (q, tokens[1..].join(" "))
                } else if let Ok(q) = first.parse::<u32>() {
                    (q, tokens[1..].join(" "))
                } else if let Ok(q) = tokens[tokens.len() - 1].parse::<u32>() {
                    (q, tokens[..tokens.len() - 1].join(" "))
                } else {
                    (1, cleaned.to_string())
                }
            } else if let Ok(q) = first.parse::<u32>() {
                (q, tokens[1..].join(" "))
            } else if let Ok(q) = tokens[tokens.len() - 1].parse::<u32>() {
                (q, tokens[..tokens.len() - 1].join(" "))
            } else {
                (1, cleaned.to_string())
            }
        } else if let Ok(q) = tokens[0].parse::<u32>() {
            (q, String::new())
        } else {
            (1, cleaned.to_string())
        };
        if qty == 0 {
            return Err(RecError::new(
                "bad_query",
                format!("line {}: quantity must be at least 1", idx + 1),
            ));
        }
        if name.trim().is_empty() {
            return Err(RecError::new(
                "bad_query",
                format!("line {}: card name is missing", idx + 1),
            ));
        }
        *merged.entry(name.trim().to_string()).or_insert(0) += qty;
    }
    Ok(merged
        .into_iter()
        .map(|(name, qty)| CardCount { name, qty })
        .collect())
}

// ---------------------------------------------------------------------------
// Deterministic K-means
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct KMeansParams {
    pub clusters: usize,
    pub seed: u64,
    pub iterations: usize,
}

impl Default for KMeansParams {
    fn default() -> Self {
        Self {
            clusters: 4,
            seed: 42,
            iterations: 100,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DeckAssignment {
    pub deck_id: String,
    pub cluster: usize,
    pub distance: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CardAssignment {
    pub card: String,
    pub cluster: usize,
    pub distance: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DeckKMeans {
    pub centroids: Vec<Vec<f64>>,
    pub assignments: Vec<DeckAssignment>,
    pub sizes: Vec<usize>,
    pub inertia: f64,
    pub iterations_run: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CardKMeans {
    pub centroids: Vec<Vec<f64>>,
    pub assignments: Vec<CardAssignment>,
    pub sizes: Vec<usize>,
    pub inertia: f64,
    pub iterations_run: usize,
}

#[derive(Debug, Clone)]
struct KMeansResult {
    centroids: Vec<Vec<f64>>,
    assignments: Vec<usize>,
    distances: Vec<f64>,
    sizes: Vec<usize>,
    inertia: f64,
    iterations_run: usize,
}

struct Lcg(u64);

impl Lcg {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0
    }
}

fn sq_dist(a: &[f64], b: &[f64]) -> f64 {
    a.iter()
        .zip(b.iter())
        .map(|(x, y)| {
            let d = x - y;
            d * d
        })
        .sum()
}

fn nearest_centroid(point: &[f64], centroids: &[Vec<f64>]) -> (usize, f64) {
    let mut best = 0usize;
    let mut best_d = f64::INFINITY;
    for (idx, c) in centroids.iter().enumerate() {
        let d = sq_dist(point, c);
        if d < best_d {
            best_d = d;
            best = idx;
        }
    }
    (best, best_d)
}

fn kmeans(
    points: &[Vec<f64>],
    k: usize,
    seed: u64,
    max_iter: usize,
) -> Result<KMeansResult> {
    if points.is_empty() {
        return Err(RecError::new("bad_query", "cannot cluster an empty point set"));
    }
    if k == 0 || k > points.len() {
        return Err(RecError::new(
            "bad_query",
            format!("clusters must be between 1 and {}", points.len()),
        ));
    }
    if max_iter == 0 {
        return Err(RecError::new(
            "bad_query",
            "iterations must be at least 1",
        ));
    }
    let dim = points[0].len();
    if dim == 0 {
        return Err(RecError::new("bad_query", "feature vectors are empty"));
    }
    for p in points {
        if p.len() != dim || p.iter().any(|v| !v.is_finite()) {
            return Err(RecError::new(
                "bad_query",
                "feature vectors have inconsistent or non-finite values",
            ));
        }
    }

    let mut rng = Lcg::new(seed);
    let n = points.len();
    let mut centroids: Vec<Vec<f64>> = Vec::with_capacity(k);
    let mut chosen = vec![false; n];
    let first = (rng.next() % n as u64) as usize;
    centroids.push(points[first].clone());
    chosen[first] = true;
    for _ in 1..k {
        let mut min_d: Vec<f64> = points
            .iter()
            .map(|p| {
                centroids
                    .iter()
                    .map(|c| sq_dist(p, c))
                    .fold(f64::INFINITY, f64::min)
            })
            .collect();
        let total: f64 = min_d.iter().sum();
        let pick = if total <= 0.0 {
            (0..n).find(|&i| !chosen[i]).unwrap_or(0)
        } else {
            let threshold = (rng.next() % 1_000_000) as f64 / 1_000_000.0 * total;
            let mut acc = 0.0;
            let mut chosen_idx = n - 1;
            for (i, d) in min_d.iter_mut().enumerate() {
                acc += *d;
                if acc >= threshold {
                    chosen_idx = i;
                    break;
                }
            }
            chosen_idx
        };
        centroids.push(points[pick].clone());
        chosen[pick] = true;
    }

    let mut assignments = vec![usize::MAX; n];
    let mut iterations_run = 0usize;
    for it in 0..max_iter {
        iterations_run = it + 1;
        let mut changed = false;
        for (i, p) in points.iter().enumerate() {
            let (idx, _) = nearest_centroid(p, &centroids);
            if assignments[i] != idx {
                assignments[i] = idx;
                changed = true;
            }
        }
        let mut sums = vec![vec![0.0f64; dim]; k];
        let mut counts = vec![0usize; k];
        for (i, p) in points.iter().enumerate() {
            let c = assignments[i];
            counts[c] += 1;
            for (j, v) in p.iter().enumerate() {
                sums[c][j] += *v;
            }
        }
        let mut next_centroids = vec![vec![0.0f64; dim]; k];
        for c in 0..k {
            if counts[c] > 0 {
                for j in 0..dim {
                    next_centroids[c][j] = sums[c][j] / counts[c] as f64;
                }
            } else {
                // Keep the assignment deterministic: move an empty centroid to
                // the currently worst-fitting point.
                let mut worst_idx = 0usize;
                let mut worst_d = -1.0f64;
                for (i, p) in points.iter().enumerate() {
                    let (_, d) = nearest_centroid(p, &centroids);
                    if d > worst_d {
                        worst_d = d;
                        worst_idx = i;
                    }
                }
                next_centroids[c] = points[worst_idx].clone();
            }
        }
        let mut max_move = 0.0f64;
        for c in 0..k {
            let m = sq_dist(&centroids[c], &next_centroids[c]).sqrt();
            if m > max_move {
                max_move = m;
            }
        }
        centroids = next_centroids;
        if !changed || max_move < 1e-12 {
            break;
        }
    }

    let mut distances = vec![0.0f64; n];
    let mut sizes = vec![0usize; k];
    let mut inertia = 0.0f64;
    for (i, p) in points.iter().enumerate() {
        let (idx, d2) = nearest_centroid(p, &centroids);
        assignments[i] = idx;
        sizes[idx] += 1;
        distances[i] = d2.sqrt();
        inertia += d2;
    }
    Ok(KMeansResult {
        centroids,
        assignments,
        distances,
        sizes,
        inertia,
        iterations_run,
    })
}

// ---------------------------------------------------------------------------
// Offline model artefact
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Model {
    pub schema: String,
    pub port: String,
    pub corpus_version: String,
    pub corpus_sha256: String,
    pub params: KMeansParams,
    pub vocab: Vec<String>,
    pub card_profiles: BTreeMap<String, Vec<f64>>,
    pub deck_kmeans: DeckKMeans,
    pub card_kmeans: CardKMeans,
}

impl Model {
    pub fn digest(&self) -> String {
        let text = serde_json::to_string(self).unwrap_or_default();
        port_core::sha256_hex(text.as_bytes())
    }
}

pub fn build_model(corpus: &Corpus, corpus_sha256: &str, params: KMeansParams) -> Result<Model> {
    let vocab = corpus.vocab();
    if params.iterations == 0 {
        return Err(RecError::new(
            "bad_query",
            "iterations must be at least 1",
        ));
    }
    if params.clusters == 0 || params.clusters > corpus.decks.len() {
        return Err(RecError::new(
            "bad_query",
            format!(
                "clusters must be between 1 and {} (deck count)",
                corpus.decks.len()
            ),
        ));
    }
    if params.clusters > vocab.len() {
        return Err(RecError::new(
            "bad_query",
            format!(
                "clusters must be between 1 and {} (card count)",
                vocab.len()
            ),
        ));
    }
    let maps = corpus.card_maps();
    let index: BTreeMap<&str, usize> = vocab
        .iter()
        .enumerate()
        .map(|(i, name)| (name.as_str(), i))
        .collect();
    let deck_vectors: Vec<Vec<f64>> = maps
        .iter()
        .map(|map| {
            let mut v = vec![0.0f64; vocab.len()];
            for (name, qty) in map {
                v[index[name.as_str()]] = *qty as f64;
            }
            v
        })
        .collect();
    let deck_res = kmeans(
        &deck_vectors,
        params.clusters,
        params.seed,
        params.iterations,
    )?;

    let mut card_profiles: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for (ci, card) in vocab.iter().enumerate() {
        let mut counts = vec![0usize; params.clusters];
        for (di, map) in maps.iter().enumerate() {
            if map.contains_key(card) {
                counts[deck_res.assignments[di]] += 1;
            }
        }
        let total: usize = counts.iter().sum();
        let profile = if total == 0 {
            vec![0.0; params.clusters]
        } else {
            counts.iter().map(|c| *c as f64 / total as f64).collect()
        };
        let _ = ci;
        card_profiles.insert(card.clone(), profile);
    }

    let card_vectors: Vec<Vec<f64>> = vocab
        .iter()
        .map(|card| {
            maps.iter()
                .map(|m| if m.contains_key(card) { 1.0 } else { 0.0 })
                .collect()
        })
        .collect();
    let card_res = kmeans(
        &card_vectors,
        params.clusters,
        params.seed.wrapping_add(0x9e3779b97f4a7c15),
        params.iterations,
    )?;

    let deck_assignments = corpus
        .decks
        .iter()
        .enumerate()
        .map(|(i, d)| DeckAssignment {
            deck_id: d.id.clone(),
            cluster: deck_res.assignments[i],
            distance: deck_res.distances[i],
        })
        .collect();
    let card_assignments = vocab
        .iter()
        .enumerate()
        .map(|(i, c)| CardAssignment {
            card: c.clone(),
            cluster: card_res.assignments[i],
            distance: card_res.distances[i],
        })
        .collect();

    let model = Model {
        schema: MODEL_SCHEMA.to_string(),
        port: PORT_ID.to_string(),
        corpus_version: corpus.version.clone(),
        corpus_sha256: corpus_sha256.to_string(),
        params,
        vocab,
        card_profiles,
        deck_kmeans: DeckKMeans {
            centroids: deck_res.centroids,
            assignments: deck_assignments,
            sizes: deck_res.sizes,
            inertia: deck_res.inertia,
            iterations_run: deck_res.iterations_run,
        },
        card_kmeans: CardKMeans {
            centroids: card_res.centroids,
            assignments: card_assignments,
            sizes: card_res.sizes,
            inertia: card_res.inertia,
            iterations_run: card_res.iterations_run,
        },
    };
    validate_model_structure(&model)?;
    Ok(model)
}

pub fn validate_model_structure(model: &Model) -> Result<()> {
    if model.schema != MODEL_SCHEMA {
        return Err(RecError::new(
            "bad_model",
            format!("expected schema {MODEL_SCHEMA}, got {}", model.schema),
        ));
    }
    if model.port != PORT_ID {
        return Err(RecError::new(
            "bad_model",
            format!("expected port {PORT_ID}, got {}", model.port),
        ));
    }
    if model.corpus_sha256.trim().is_empty() || model.corpus_version.trim().is_empty() {
        return Err(RecError::new(
            "bad_model",
            "model is missing corpus version or sha256",
        ));
    }
    let k = model.params.clusters;
    if k == 0 || model.params.iterations == 0 {
        return Err(RecError::new(
            "bad_model",
            "model has invalid clusters/iterations",
        ));
    }
    if model.vocab.is_empty() || model.vocab.windows(2).any(|w| w[0] >= w[1]) {
        return Err(RecError::new(
            "bad_model",
            "model vocab must be non-empty and strictly sorted",
        ));
    }
    if model.card_profiles.len() != model.vocab.len() {
        return Err(RecError::new(
            "bad_model",
            "card_profiles must cover every vocab card",
        ));
    }
    for (card, profile) in &model.card_profiles {
        if !model.vocab.binary_search(card).is_ok()
            || profile.len() != k
            || profile.iter().any(|v| !v.is_finite() || *v < 0.0)
        {
            return Err(RecError::new(
                "bad_model",
                format!("invalid card profile for {card}"),
            ));
        }
    }
    if model.deck_kmeans.sizes.len() != k
        || model.deck_kmeans.centroids.len() != k
        || model.card_kmeans.sizes.len() != k
        || model.card_kmeans.centroids.len() != k
    {
        return Err(RecError::new(
            "bad_model",
            "centroid/size count does not match params.clusters",
        ));
    }
    if model
        .deck_kmeans
        .assignments
        .iter()
        .any(|a| a.cluster >= k)
        || model
            .card_kmeans
            .assignments
            .iter()
            .any(|a| a.cluster >= k)
    {
        return Err(RecError::new(
            "bad_model",
            "assignment cluster is out of range",
        ));
    }
    if model.deck_kmeans.sizes.iter().sum::<usize>() != model.deck_kmeans.assignments.len()
        || model.card_kmeans.sizes.iter().sum::<usize>() != model.card_kmeans.assignments.len()
    {
        return Err(RecError::new(
            "bad_model",
            "cluster sizes do not sum to assignment counts",
        ));
    }
    Ok(())
}

pub fn parse_model(raw: &str) -> Result<Model> {
    let model: Model = serde_json::from_str(raw)
        .map_err(|e| RecError::new("bad_model", format!("invalid model JSON: {e}")))?;
    validate_model_structure(&model)?;
    Ok(model)
}

pub fn validate_model_for_corpus(model: &Model, corpus: &Corpus, corpus_sha256: &str) -> Result<()> {
    validate_model_structure(model)?;
    if model.corpus_sha256 != corpus_sha256 {
        return Err(RecError::new(
            "model_mismatch",
            format!(
                "model corpus sha256 {} does not match active corpus {}",
                model.corpus_sha256, corpus_sha256
            ),
        ));
    }
    if model.vocab != corpus.vocab() {
        return Err(RecError::new(
            "model_mismatch",
            "model vocabulary does not match active corpus",
        ));
    }
    Ok(())
}

pub fn clusters_view(corpus: &Corpus, model: &Model) -> Value {
    let maps = corpus.card_maps();
    let mut deck_cluster_members: Vec<Vec<usize>> = vec![Vec::new(); model.params.clusters];
    for (di, a) in model.deck_kmeans.assignments.iter().enumerate() {
        if a.cluster < model.params.clusters && di < corpus.decks.len() {
            deck_cluster_members[a.cluster].push(di);
        }
    }
    let mut deck_clusters = Vec::new();
    for (c, members) in deck_cluster_members.iter().enumerate() {
        let mut totals: BTreeMap<String, (u64, usize)> = BTreeMap::new();
        for &di in members {
            for (name, qty) in &maps[di] {
                let entry = totals.entry(name.clone()).or_insert((0, 0));
                entry.0 += *qty as u64;
                entry.1 += 1;
            }
        }
        let mut top: Vec<(String, u64, usize)> = totals
            .into_iter()
            .map(|(name, (qty, decks))| (name, qty, decks))
            .collect();
        top.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        top.truncate(12);
        let top_cards: Vec<Value> = top
            .into_iter()
            .map(|(name, total_qty, decks)| {
                json!({"name": name, "total_qty": total_qty, "decks_present": decks})
            })
            .collect();
        let inertia: f64 = members
            .iter()
            .map(|&di| {
                model
                    .deck_kmeans
                    .assignments
                    .get(di)
                    .map(|a| a.distance * a.distance)
                    .unwrap_or(0.0)
            })
            .sum();
        deck_clusters.push(json!({
            "cluster": c,
            "size": members.len(),
            "inertia": inertia,
            "deck_ids": members.iter().map(|&di| corpus.decks[di].id.clone()).collect::<Vec<_>>(),
            "top_cards": top_cards
        }));
    }
    let mut card_members: Vec<Vec<String>> = vec![Vec::new(); model.params.clusters];
    for a in &model.card_kmeans.assignments {
        if a.cluster < model.params.clusters {
            card_members[a.cluster].push(a.card.clone());
        }
    }
    let card_clusters: Vec<Value> = card_members
        .iter()
        .enumerate()
        .map(|(c, cards)| json!({"cluster": c, "size": cards.len(), "cards": cards}))
        .collect();

    json!({
        "object": "clusters",
        "corpus_version": model.corpus_version,
        "corpus_sha256": model.corpus_sha256,
        "params": model.params,
        "model_sha256": model.digest(),
        "vocab_size": model.vocab.len(),
        "deck_count": corpus.decks.len(),
        "deck_inertia": model.deck_kmeans.inertia,
        "card_inertia": model.card_kmeans.inertia,
        "deck_iterations_run": model.deck_kmeans.iterations_run,
        "card_iterations_run": model.card_kmeans.iterations_run,
        "deck_clusters": deck_clusters,
        "deck_assignments": model.deck_kmeans.assignments,
        "card_clusters": card_clusters,
        "card_assignments": model.card_kmeans.assignments,
        "attribution": ATTRIBUTION
    })
}

// ---------------------------------------------------------------------------
// Recommender context: co-occurrence, features, similarity, recommendations
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct CardStat {
    pub name: String,
    pub decks_present: usize,
    pub total_copies: u64,
    pub co_decks: BTreeMap<String, usize>,
}

pub struct Context<'a> {
    pub corpus: &'a Corpus,
    pub model: &'a Model,
    pub corpus_sha256: String,
    pub vocab: Vec<String>,
    pub vocab_lower: BTreeMap<String, String>,
    pub deck_maps: Vec<BTreeMap<String, u32>>,
    pub stats: BTreeMap<String, CardStat>,
    pub deck_cluster: BTreeMap<String, usize>,
}

impl<'a> Context<'a> {
    pub fn new(corpus: &'a Corpus, model: &'a Model, corpus_sha256: &str) -> Result<Self> {
        validate_model_for_corpus(model, corpus, corpus_sha256)?;
        let vocab = corpus.vocab();
        let vocab_lower: BTreeMap<String, String> = vocab
            .iter()
            .map(|n| (n.to_lowercase(), n.clone()))
            .collect();
        let deck_maps = corpus.card_maps();
        let n = corpus.decks.len();
        let mut stats: BTreeMap<String, CardStat> = vocab
            .iter()
            .map(|name| {
                (
                    name.clone(),
                    CardStat {
                        name: name.clone(),
                        decks_present: 0,
                        total_copies: 0,
                        co_decks: BTreeMap::new(),
                    },
                )
            })
            .collect();
        for map in &deck_maps {
            let names: Vec<&String> = map.keys().collect();
            for name in &names {
                if let Some(st) = stats.get_mut(*name) {
                    st.decks_present += 1;
                    st.total_copies += *map.get(*name).unwrap_or(&0) as u64;
                }
            }
            for i in 0..names.len() {
                for j in (i + 1)..names.len() {
                    let a = names[i].clone();
                    let b = names[j].clone();
                    if let Some(sa) = stats.get_mut(&a) {
                        *sa.co_decks.entry(b.clone()).or_insert(0) += 1;
                    }
                    if let Some(sb) = stats.get_mut(&b) {
                        *sb.co_decks.entry(a.clone()).or_insert(0) += 1;
                    }
                }
            }
        }
        let _ = n;
        let deck_cluster = model
            .deck_kmeans
            .assignments
            .iter()
            .map(|a| (a.deck_id.clone(), a.cluster))
            .collect();
        Ok(Self {
            corpus,
            model,
            corpus_sha256: corpus_sha256.to_string(),
            vocab,
            vocab_lower,
            deck_maps,
            stats,
            deck_cluster,
        })
    }

    pub fn deck_count(&self) -> usize {
        self.corpus.decks.len()
    }

    pub fn resolve_card(&self, name: &str) -> Result<String> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(RecError::new("bad_query", "card name is required"));
        }
        if let Some(v) = self.stats.get(trimmed) {
            return Ok(v.name.clone());
        }
        if let Some(actual) = self.vocab_lower.get(&trimmed.to_lowercase()) {
            return Ok(actual.clone());
        }
        Err(RecError::new(
            "card_not_found",
            format!("unknown card: {trimmed}"),
        ))
    }

    pub fn co_decks(&self, a: &str, b: &str) -> usize {
        self.stats
            .get(a)
            .and_then(|s| s.co_decks.get(b))
            .copied()
            .unwrap_or(0)
    }

    pub fn jaccard(&self, a: &str, b: &str) -> f64 {
        if a == b {
            return 1.0;
        }
        let (Some(sa), Some(sb)) = (self.stats.get(a), self.stats.get(b)) else {
            return 0.0;
        };
        let co = sa.co_decks.get(b).copied().unwrap_or(0) as f64;
        let union = (sa.decks_present + sb.decks_present) as f64 - co;
        if union <= 0.0 {
            0.0
        } else {
            co / union
        }
    }

    pub fn lift(&self, a: &str, b: &str) -> f64 {
        let (Some(sa), Some(sb)) = (self.stats.get(a), self.stats.get(b)) else {
            return 0.0;
        };
        if sa.decks_present == 0 || sb.decks_present == 0 {
            return 0.0;
        }
        let co = sa.co_decks.get(b).copied().unwrap_or(0) as f64;
        let n = self.deck_count() as f64;
        co * n / (sa.decks_present as f64 * sb.decks_present as f64)
    }

    pub fn profile(&self, card: &str) -> &[f64] {
        self.model
            .card_profiles
            .get(card)
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }

    pub fn profile_cosine(&self, a: &str, b: &str) -> f64 {
        let pa = self.profile(a);
        let pb = self.profile(b);
        if pa.is_empty() || pb.is_empty() {
            return 0.0;
        }
        let dot: f64 = pa.iter().zip(pb).map(|(x, y)| x * y).sum();
        let na: f64 = pa.iter().map(|x| x * x).sum::<f64>().sqrt();
        let nb: f64 = pb.iter().map(|x| x * x).sum::<f64>().sqrt();
        if na <= 0.0 || nb <= 0.0 {
            0.0
        } else {
            dot / (na * nb)
        }
    }

    pub fn resolve_seeds(&self, raw: &[CardCount]) -> (BTreeMap<String, u32>, Vec<String>) {
        let mut seeds: BTreeMap<String, u32> = BTreeMap::new();
        let mut ignored = Vec::new();
        for cc in raw {
            let trimmed = cc.name.trim();
            if trimmed.is_empty() {
                continue;
            }
            match self.resolve_card(trimmed) {
                Ok(actual) => {
                    *seeds.entry(actual).or_insert(0) += cc.qty.max(1);
                }
                Err(_) => ignored.push(trimmed.to_string()),
            }
        }
        (seeds, ignored)
    }

    fn seed_cluster(&self, seeds: &BTreeMap<String, u32>) -> (usize, f64) {
        let k = self.model.params.clusters;
        let mut scores = vec![0.0f64; k];
        let mut total_qty = 0.0f64;
        for (name, qty) in seeds {
            let q = *qty as f64;
            total_qty += q;
            let p = self.profile(name);
            for (c, v) in p.iter().enumerate().take(k) {
                scores[c] += v * q;
            }
        }
        if total_qty > 0.0 {
            for s in &mut scores {
                *s /= total_qty;
            }
        }
        let mut best = 0usize;
        let mut best_val = f64::NEG_INFINITY;
        for (c, v) in scores.iter().enumerate() {
            if *v > best_val {
                best_val = *v;
                best = c;
            }
        }
        (best, best_val.max(0.0))
    }

    /// Row 1: card co-occurrence / feature pipeline.
    pub fn features(&self) -> Value {
        let maps = &self.deck_maps;
        let index: BTreeMap<&str, usize> = self
            .vocab
            .iter()
            .enumerate()
            .map(|(i, n)| (n.as_str(), i))
            .collect();
        let deck_vectors: Vec<Value> = self
            .corpus
            .decks
            .iter()
            .enumerate()
            .map(|(di, d)| {
                let mut values = vec![0u32; self.vocab.len()];
                for (name, qty) in &maps[di] {
                    values[index[name.as_str()]] = *qty;
                }
                json!({"deck_id": d.id, "name": d.name, "values": values})
            })
            .collect();

        let mut pairs = Vec::new();
        for (i, a) in self.vocab.iter().enumerate() {
            for b in self.vocab.iter().skip(i + 1) {
                let co = self.co_decks(a, b);
                if co > 0 {
                    pairs.push((a.clone(), b.clone(), co, self.jaccard(a, b), self.lift(a, b)));
                }
            }
        }
        pairs.sort_by(|x, y| {
            y.2.cmp(&x.2)
                .then_with(|| y.3.total_cmp(&x.3))
                .then_with(|| y.4.total_cmp(&x.4))
                .then_with(|| x.0.cmp(&y.0))
                .then_with(|| x.1.cmp(&y.1))
        });
        let cooccurrence_top: Vec<Value> = pairs
            .iter()
            .take(20)
            .map(|(a, b, co, j, l)| {
                json!({"a": a, "b": b, "co_decks": co, "jaccard": *j, "lift": *l})
            })
            .collect();

        let card_features: Vec<Value> = self
            .vocab
            .iter()
            .map(|card| {
                let st = &self.stats[card];
                let mut co: Vec<(String, usize, f64, f64)> = st
                    .co_decks
                    .iter()
                    .filter(|(_, &c)| c > 0)
                    .map(|(other, &c)| (other.clone(), c, self.jaccard(card, other), self.lift(card, other)))
                    .collect();
                co.sort_by(|x, y| {
                    y.1.cmp(&x.1)
                        .then_with(|| y.2.total_cmp(&x.2))
                        .then_with(|| x.0.cmp(&y.0))
                });
                let top: Vec<Value> = co
                    .into_iter()
                    .take(5)
                    .map(|(other, c, j, l)| {
                        json!({"card": other, "co_decks": c, "jaccard": j, "lift": l})
                    })
                    .collect();
                json!({
                    "card": card,
                    "decks_present": st.decks_present,
                    "total_copies": st.total_copies,
                    "cluster_distribution": self.profile(card),
                    "top_cooccurrence": top
                })
            })
            .collect();

        let total_copies: u64 = self.stats.values().map(|s| s.total_copies).sum();
        json!({
            "object": "features",
            "corpus_version": self.corpus.version,
            "corpus_sha256": self.corpus_sha256,
            "deck_count": self.corpus.decks.len(),
            "card_count": self.vocab.len(),
            "total_copies": total_copies,
            "feature_dim": self.vocab.len(),
            "cluster_feature_dim": self.model.params.clusters,
            "vocab": self.vocab,
            "deck_vectors": deck_vectors,
            "card_features": card_features,
            "cooccurrence_top": cooccurrence_top,
            "attribution": ATTRIBUTION
        })
    }

    /// Row 6: apparition-ratio card similarity (M33 local corpus surface).
    pub fn similar(&self, card: &str, limit: usize) -> Result<Value> {
        let actual = self.resolve_card(card)?;
        if limit == 0 {
            return Err(RecError::new(
                "bad_query",
                "limit must be at least 1",
            ));
        }
        let this_profile = self.profile(&actual);
        let mut rows: Vec<(String, f64, usize, f64)> = Vec::new();
        for other in &self.vocab {
            if other == &actual {
                continue;
            }
            let p = self.profile(other);
            let dist = this_profile
                .iter()
                .zip(p.iter())
                .map(|(x, y)| {
                    let d = x - y;
                    d * d
                })
                .sum::<f64>()
                .sqrt();
            rows.push((other.clone(), dist, self.co_decks(&actual, other), self.jaccard(&actual, other)));
        }
        rows.sort_by(|x, y| {
            x.1.total_cmp(&y.1)
                .then_with(|| y.2.cmp(&x.2))
                .then_with(|| y.3.total_cmp(&x.3))
                .then_with(|| x.0.cmp(&y.0))
        });
        let st = &self.stats[&actual];
        let similar: Vec<Value> = rows
            .iter()
            .take(limit)
            .enumerate()
            .map(|(i, (name, dist, co, jacc))| {
                json!({
                    "rank": i + 1,
                    "card": name,
                    "distance": *dist,
                    "similarity": 1.0 / (1.0 + *dist),
                    "co_decks": *co,
                    "jaccard": *jacc,
                    "decks_present": self.stats[name].decks_present,
                    "cluster_distribution": self.profile(name)
                })
            })
            .collect();
        Ok(json!({
            "object": "card_similarity",
            "corpus_version": self.corpus.version,
            "corpus_sha256": self.corpus_sha256,
            "card": actual,
            "metric": "euclidean_apparition_ratio",
            "decks_present": st.decks_present,
            "cluster_distribution": this_profile,
            "similar": similar,
            "count": similar.len(),
            "attribution": ATTRIBUTION
        }))
    }

    pub fn versatile(&self, limit: usize) -> Result<Value> {
        if limit == 0 {
            return Err(RecError::new("bad_query", "limit must be at least 1"));
        }
        let mut rows: Vec<(String, usize, f64)> = self
            .vocab
            .iter()
            .map(|card| {
                let p = self.profile(card);
                let present = p.iter().filter(|x| **x > 0.0).count();
                let mean = if p.is_empty() {
                    0.0
                } else {
                    p.iter().sum::<f64>() / p.len() as f64
                };
                let var = if p.is_empty() {
                    0.0
                } else {
                    p.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / p.len() as f64
                };
                (card.clone(), present, var)
            })
            .collect();
        rows.sort_by(|x, y| {
            y.1.cmp(&x.1)
                .then_with(|| y.2.total_cmp(&x.2))
                .then_with(|| x.0.cmp(&y.0))
        });
        let versatile: Vec<Value> = rows
            .iter()
            .take(limit)
            .enumerate()
            .map(|(i, (card, present, var))| {
                json!({
                    "rank": i + 1,
                    "card": card,
                    "clusters_present": present,
                    "variance": var,
                    "decks_present": self.stats[card].decks_present,
                    "cluster_distribution": self.profile(card)
                })
            })
            .collect();
        Ok(json!({
            "object": "versatile_cards",
            "metric": "cluster_spread",
            "corpus_version": self.corpus.version,
            "corpus_sha256": self.corpus_sha256,
            "count": versatile.len(),
            "versatile": versatile,
            "attribution": ATTRIBUTION
        }))
    }

    /// Row 3: explainable card recommendations from a deck, card list or commander.
    pub fn recommend_cards(
        &self,
        raw_seeds: &[CardCount],
        source: &str,
        limit: usize,
    ) -> Result<Value> {
        if limit == 0 {
            return Err(RecError::new("bad_query", "limit must be at least 1"));
        }
        let (seeds, ignored) = self.resolve_seeds(raw_seeds);
        if seeds.is_empty() {
            return Err(RecError::new(
                "bad_query",
                "no known seed cards for recommendation",
            ));
        }
        let (seed_cluster, seed_affinity) = self.seed_cluster(&seeds);
        let seed_names: Vec<String> = seeds.keys().cloned().collect();
        let seed_count = seed_names.len() as f64;
        let mut candidates: Vec<(String, f64, f64, f64, f64, Value)> = Vec::new();
        for card in &self.vocab {
            if seeds.contains_key(card) {
                continue;
            }
            let mut sum_j = 0.0f64;
            let mut top_j_seed = seed_names[0].clone();
            let mut top_j = -1.0f64;
            let mut top_co = 0usize;
            let mut best_sim = -1.0f64;
            let mut top_sim_seed = seed_names[0].clone();
            for s in &seed_names {
                let j = self.jaccard(s, card);
                sum_j += j;
                let co = self.co_decks(s, card);
                if j > top_j || (j == top_j && s < &top_j_seed) {
                    top_j = j;
                    top_j_seed = s.clone();
                    top_co = co;
                }
                let sim = self.profile_cosine(s, card);
                if sim > best_sim || (sim == best_sim && s < &top_sim_seed) {
                    best_sim = sim;
                    top_sim_seed = s.clone();
                }
            }
            let cooc_score = sum_j / seed_count;
            let profile_sim = best_sim.max(0.0);
            let aff = self
                .profile(card)
                .get(seed_cluster)
                .copied()
                .unwrap_or(0.0);
            let score = SCORE_WEIGHTS_CARDS[0].1 * cooc_score
                + SCORE_WEIGHTS_CARDS[1].1 * profile_sim
                + SCORE_WEIGHTS_CARDS[2].1 * aff;
            if score <= 1e-12 {
                continue;
            }
            let reasons = json!([
                {
                    "type": "co_occurrence",
                    "value": cooc_score,
                    "weight": SCORE_WEIGHTS_CARDS[0].1,
                    "contribution": SCORE_WEIGHTS_CARDS[0].1 * cooc_score,
                    "with": top_j_seed,
                    "co_decks": top_co,
                    "jaccard": top_j.max(0.0)
                },
                {
                    "type": "profile_similarity",
                    "value": profile_sim,
                    "weight": SCORE_WEIGHTS_CARDS[1].1,
                    "contribution": SCORE_WEIGHTS_CARDS[1].1 * profile_sim,
                    "with": top_sim_seed,
                    "cosine": profile_sim
                },
                {
                    "type": "cluster_affinity",
                    "value": aff,
                    "weight": SCORE_WEIGHTS_CARDS[2].1,
                    "contribution": SCORE_WEIGHTS_CARDS[2].1 * aff,
                    "cluster": seed_cluster
                }
            ]);
            candidates.push((
                card.clone(),
                score,
                cooc_score,
                profile_sim,
                aff,
                reasons,
            ));
        }
        candidates.sort_by(|x, y| {
            y.1.total_cmp(&x.1)
                .then_with(|| y.2.total_cmp(&x.2))
                .then_with(|| x.0.cmp(&y.0))
        });
        let recommendations: Vec<Value> = candidates
            .iter()
            .take(limit)
            .enumerate()
            .map(|(i, (card, score, cooc, prof, aff, reasons))| {
                json!({
                    "rank": i + 1,
                    "card": card,
                    "score": score,
                    "components": {
                        "co_occurrence": cooc,
                        "profile_similarity": prof,
                        "cluster_affinity": aff
                    },
                    "decks_present": self.stats[card].decks_present,
                    "cluster_distribution": self.profile(card),
                    "reasons": reasons
                })
            })
            .collect();
        let seed_list: Vec<Value> = seeds
            .iter()
            .map(|(name, qty)| json!({"name": name, "qty": qty}))
            .collect();
        Ok(json!({
            "object": "card_recommendations",
            "corpus_version": self.corpus.version,
            "corpus_sha256": self.corpus_sha256,
            "source": source,
            "seeds": seed_list,
            "ignored_seed_cards": ignored,
            "seed_cluster": seed_cluster,
            "seed_cluster_affinity": seed_affinity,
            "score_weights": {
                "co_occurrence": SCORE_WEIGHTS_CARDS[0].1,
                "profile_similarity": SCORE_WEIGHTS_CARDS[1].1,
                "cluster_affinity": SCORE_WEIGHTS_CARDS[2].1
            },
            "limit": limit,
            "count": recommendations.len(),
            "recommendations": recommendations,
            "attribution": ATTRIBUTION
        }))
    }

    /// Row 4: explainable corpus deck recommendations for a partial deck / card list.
    pub fn recommend_decks(
        &self,
        raw_seeds: &[CardCount],
        exclude_deck_id: Option<&str>,
        source: &str,
        limit: usize,
    ) -> Result<Value> {
        if limit == 0 {
            return Err(RecError::new("bad_query", "limit must be at least 1"));
        }
        let (seeds, ignored) = self.resolve_seeds(raw_seeds);
        if seeds.is_empty() {
            return Err(RecError::new(
                "bad_query",
                "no known seed cards for deck recommendation",
            ));
        }
        let user_norm: f64 = seeds.values().map(|q| (*q as f64).powi(2)).sum::<f64>().sqrt();
        let mut rows: Vec<(String, f64, usize, Value)> = Vec::new();
        for (di, deck) in self.corpus.decks.iter().enumerate() {
            if exclude_deck_id == Some(deck.id.as_str()) {
                continue;
            }
            let map = &self.deck_maps[di];
            let mut shared: Vec<(String, u32, u32)> = Vec::new();
            let mut dot = 0.0f64;
            for (name, uq) in &seeds {
                if let Some(dq) = map.get(name) {
                    shared.push((name.clone(), *uq, *dq));
                    dot += *uq as f64 * *dq as f64;
                }
            }
            if shared.is_empty() {
                continue;
            }
            let deck_norm: f64 = map.values().map(|q| (*q as f64).powi(2)).sum::<f64>().sqrt();
            let cosine = if user_norm > 0.0 && deck_norm > 0.0 {
                dot / (user_norm * deck_norm)
            } else {
                0.0
            };
            let shared_count = shared.len();
            let union_count = seeds.len() + map.len() - shared_count;
            let jaccard = if union_count > 0 {
                shared_count as f64 / union_count as f64
            } else {
                0.0
            };
            let containment = shared_count as f64 / seeds.len() as f64;
            let score = SCORE_WEIGHTS_DECKS[0].1 * cosine
                + SCORE_WEIGHTS_DECKS[1].1 * containment
                + SCORE_WEIGHTS_DECKS[2].1 * jaccard;
            if score <= 1e-12 {
                continue;
            }
            shared.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            let shared_cards: Vec<Value> = shared
                .iter()
                .take(12)
                .map(|(name, uq, dq)| json!({"name": name, "user_qty": uq, "deck_qty": dq}))
                .collect();
            let mut missing: Vec<String> = seeds
                .keys()
                .filter(|name| !map.contains_key(*name))
                .cloned()
                .collect();
            missing.sort();
            let mut suggested: Vec<(String, u32)> = map
                .iter()
                .filter(|(name, _)| !seeds.contains_key(*name))
                .map(|(name, q)| (name.clone(), *q))
                .collect();
            suggested.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            let suggested_cards: Vec<Value> = suggested
                .iter()
                .take(5)
                .map(|(name, qty)| json!({"name": name, "qty": qty}))
                .collect();
            let cluster = self.deck_cluster.get(&deck.id).copied();
            let reasons = json!([
                {
                    "type": "quantity_cosine",
                    "value": cosine,
                    "weight": SCORE_WEIGHTS_DECKS[0].1,
                    "contribution": SCORE_WEIGHTS_DECKS[0].1 * cosine
                },
                {
                    "type": "seed_containment",
                    "value": containment,
                    "weight": SCORE_WEIGHTS_DECKS[1].1,
                    "contribution": SCORE_WEIGHTS_DECKS[1].1 * containment,
                    "shared_count": shared_count,
                    "seed_count": seeds.len()
                },
                {
                    "type": "jaccard_overlap",
                    "value": jaccard,
                    "weight": SCORE_WEIGHTS_DECKS[2].1,
                    "contribution": SCORE_WEIGHTS_DECKS[2].1 * jaccard,
                    "shared_count": shared_count,
                    "union_count": union_count
                }
            ]);
            rows.push((
                deck.id.clone(),
                score,
                shared_count,
                json!({
                    "deck_id": deck.id,
                    "name": deck.name,
                    "archetype": deck.archetype,
                    "commander": deck.commander,
                    "cluster": cluster,
                    "score": score,
                    "cosine": cosine,
                    "containment": containment,
                    "jaccard": jaccard,
                    "shared_count": shared_count,
                    "union_count": union_count,
                    "shared_cards": shared_cards,
                    "missing_user_cards": missing,
                    "suggested_cards": suggested_cards,
                    "reasons": reasons
                }),
            ));
        }
        rows.sort_by(|a, b| {
            b.1.total_cmp(&a.1)
                .then_with(|| b.2.cmp(&a.2))
                .then_with(|| a.0.cmp(&b.0))
        });
        let recommendations: Vec<Value> = rows
            .into_iter()
            .take(limit)
            .enumerate()
            .map(|(i, (_, _, _, mut row))| {
                row["rank"] = json!(i + 1);
                row
            })
            .collect();
        let seed_list: Vec<Value> = seeds
            .iter()
            .map(|(name, qty)| json!({"name": name, "qty": qty}))
            .collect();
        Ok(json!({
            "object": "deck_recommendations",
            "corpus_version": self.corpus.version,
            "corpus_sha256": self.corpus_sha256,
            "source": source,
            "seeds": seed_list,
            "ignored_seed_cards": ignored,
            "exclude_deck_id": exclude_deck_id,
            "score_weights": {
                "quantity_cosine": SCORE_WEIGHTS_DECKS[0].1,
                "seed_containment": SCORE_WEIGHTS_DECKS[1].1,
                "jaccard_overlap": SCORE_WEIGHTS_DECKS[2].1
            },
            "limit": limit,
            "count": recommendations.len(),
            "recommendations": recommendations,
            "attribution": ATTRIBUTION
        }))
    }
}

// ---------------------------------------------------------------------------
// Row 8: evaluation / benchmark harness
// ---------------------------------------------------------------------------

pub fn run_evaluation(
    corpus: &Corpus,
    model: &Model,
    corpus_sha256: &str,
    k: usize,
) -> Result<Value> {
    if k == 0 {
        return Err(RecError::new("bad_query", "k must be at least 1"));
    }
    let ctx = Context::new(corpus, model, corpus_sha256)?;
    let maps = &ctx.deck_maps;

    // Leave-one-card-out card recommendation benchmark.
    let mut card_cases = 0usize;
    let mut card_hits = 0usize;
    let mut card_top1 = 0usize;
    let mut card_rr = 0.0f64;
    let mut card_samples: Vec<Value> = Vec::new();
    for (di, deck) in corpus.decks.iter().enumerate() {
        let names: Vec<String> = maps[di].keys().cloned().collect();
        for hidden in &names {
            let seed: Vec<CardCount> = names
                .iter()
                .filter(|n| *n != hidden)
                .map(|n| CardCount {
                    name: n.clone(),
                    qty: *maps[di].get(n).unwrap_or(&1),
                })
                .collect();
            if seed.is_empty() {
                continue;
            }
            let rec = ctx.recommend_cards(&seed, "evaluation_leave_one_out", k)?;
            let ranked = rec
                .get("recommendations")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let pos = ranked
                .iter()
                .position(|r| r.get("card").and_then(|v| v.as_str()) == Some(hidden.as_str()))
                .map(|i| i + 1);
            card_cases += 1;
            if let Some(rank) = pos {
                if rank <= k {
                    card_hits += 1;
                    card_rr += 1.0 / rank as f64;
                    if rank == 1 {
                        card_top1 += 1;
                    }
                    if card_samples.len() < 12 {
                        card_samples.push(json!({
                            "deck_id": deck.id,
                            "hidden": hidden,
                            "rank": rank,
                            "hit": true
                        }));
                    }
                    continue;
                }
            }
            if card_samples.len() < 12 {
                card_samples.push(json!({
                    "deck_id": deck.id,
                    "hidden": hidden,
                    "rank": Value::Null,
                    "hit": false
                }));
            }
        }
    }

    // Held-out-half deck recommendation benchmark.
    let mut deck_cases = 0usize;
    let mut deck_top1 = 0usize;
    let mut deck_top3 = 0usize;
    let mut deck_rr = 0.0f64;
    let mut deck_samples: Vec<Value> = Vec::new();
    for (di, deck) in corpus.decks.iter().enumerate() {
        let names: Vec<String> = maps[di].keys().cloned().collect();
        let take = (names.len() / 2).max(1);
        let seed: Vec<CardCount> = names
            .iter()
            .take(take)
            .map(|n| CardCount {
                name: n.clone(),
                qty: *maps[di].get(n).unwrap_or(&1),
            })
            .collect();
        let rec = ctx.recommend_decks(&seed, None, "evaluation_holdout", corpus.decks.len())?;
        let ranked = rec
            .get("recommendations")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let pos = ranked
            .iter()
            .position(|r| r.get("deck_id").and_then(|v| v.as_str()) == Some(deck.id.as_str()))
            .map(|i| i + 1);
        deck_cases += 1;
        if let Some(rank) = pos {
            deck_rr += 1.0 / rank as f64;
            if rank == 1 {
                deck_top1 += 1;
            }
            if rank <= 3 {
                deck_top3 += 1;
            }
            if deck_samples.len() < 12 {
                deck_samples.push(json!({
                    "deck_id": deck.id,
                    "seed_cards": take,
                    "rank": rank
                }));
            }
        } else if deck_samples.len() < 12 {
            deck_samples.push(json!({
                "deck_id": deck.id,
                "seed_cards": take,
                "rank": Value::Null
            }));
        }
    }

    // Determinism check: rebuild the model with the same parameters.
    let rebuilt = build_model(corpus, corpus_sha256, model.params)?;
    let deterministic = rebuilt.digest() == model.digest();
    let card_hit_rate = if card_cases > 0 {
        card_hits as f64 / card_cases as f64
    } else {
        0.0
    };
    let card_mrr = if card_cases > 0 {
        card_rr / card_cases as f64
    } else {
        0.0
    };
    let deck_top1_accuracy = if deck_cases > 0 {
        deck_top1 as f64 / deck_cases as f64
    } else {
        0.0
    };
    let deck_mrr = if deck_cases > 0 {
        deck_rr / deck_cases as f64
    } else {
        0.0
    };
    let deck_top3_accuracy = if deck_cases > 0 {
        deck_top3 as f64 / deck_cases as f64
    } else {
        0.0
    };
    Ok(json!({
        "object": "evaluation",
        "corpus_version": corpus.version,
        "corpus_sha256": corpus_sha256,
        "params": model.params,
        "model_sha256": model.digest(),
        "card_leave_one_out": {
            "cases": card_cases,
            "k": k,
            "hits": card_hits,
            "hit_rate_at_k": card_hit_rate,
            "top1_rate": if card_cases > 0 { card_top1 as f64 / card_cases as f64 } else { 0.0 },
            "mrr": card_mrr,
            "sample_cases": card_samples
        },
        "deck_holdout": {
            "cases": deck_cases,
            "top1_accuracy": deck_top1_accuracy,
            "top3_accuracy": deck_top3_accuracy,
            "mrr": deck_mrr,
            "sample_cases": deck_samples
        },
        "clustering": {
            "clusters": model.params.clusters,
            "deck_inertia": model.deck_kmeans.inertia,
            "card_inertia": model.card_kmeans.inertia,
            "deck_cluster_sizes": model.deck_kmeans.sizes,
            "card_cluster_sizes": model.card_kmeans.sizes,
            "deterministic_rebuild": deterministic
        },
        "score_weights": {
            "cards": {"co_occurrence": SCORE_WEIGHTS_CARDS[0].1, "profile_similarity": SCORE_WEIGHTS_CARDS[1].1, "cluster_affinity": SCORE_WEIGHTS_CARDS[2].1},
            "decks": {"quantity_cosine": SCORE_WEIGHTS_DECKS[0].1, "seed_containment": SCORE_WEIGHTS_DECKS[1].1, "jaccard_overlap": SCORE_WEIGHTS_DECKS[2].1}
        },
        "attribution": ATTRIBUTION
    }))
}

/// Normalize seed input from parsed card counts + a commander, merging names.
pub fn merge_seed_lists(parts: &[Vec<CardCount>]) -> Vec<CardCount> {
    let mut merged: BTreeMap<String, u32> = BTreeMap::new();
    for part in parts {
        for cc in part {
            *merged.entry(cc.name.clone()).or_insert(0) += cc.qty;
        }
    }
    merged
        .into_iter()
        .map(|(name, qty)| CardCount { name, qty })
        .collect()
}

#[cfg(test)]
mod tests;
