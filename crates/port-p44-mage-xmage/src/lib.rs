//! P44 — clean-room Mage/XMage reference-oracle harness core.
//!
//! Upstream `magefree/mage` (XMage) is a reference/test oracle only in the
//! mtg-platform roadmap. This crate ships a local-first harness that validates,
//! stores, hashes and compares user-supplied oracle and engine snapshots. It
//! never embeds, scrapes or invents card/rule data.

use port_core::sha256_hex;
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub const PORT_ID: &str = "p44-mage-xmage";
pub const ATTRIBUTION: &str = "Clean-room reference/test-oracle harness for magefree/mage (XMage, MIT); no upstream code or data copied";
pub const MIGRATION_SQL: &str = include_str!("../migrations/0001_init.sql");
pub const FIXTURE_CONTRACTS: &str = include_str!("../fixtures/contracts.json");
pub const ORACLE_SCHEMA: &str = "p44-oracle-snapshot-v1";
pub const ENGINE_SCHEMA: &str = "p44-engine-snapshot-v1";
pub const SURFACES: [&str; 3] = ["card_interaction", "rules_text", "rules_behavior"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapshotKind {
    Oracle,
    Engine,
}

impl SnapshotKind {
    pub fn schema(self) -> &'static str {
        match self {
            SnapshotKind::Oracle => ORACLE_SCHEMA,
            SnapshotKind::Engine => ENGINE_SCHEMA,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SnapshotKind::Oracle => "oracle",
            SnapshotKind::Engine => "engine",
        }
    }

    pub fn object_name(self) -> &'static str {
        match self {
            SnapshotKind::Oracle => "oracle_snapshot",
            SnapshotKind::Engine => "engine_snapshot",
        }
    }

    pub fn value_key(self) -> &'static str {
        match self {
            SnapshotKind::Oracle => "expected",
            SnapshotKind::Engine => "actual",
        }
    }

    pub fn table(self) -> &'static str {
        match self {
            SnapshotKind::Oracle => "oracle_snapshots",
            SnapshotKind::Engine => "engine_snapshots",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Case {
    pub id: String,
    pub surface: String,
    pub value: Value,
    pub notes: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub kind: SnapshotKind,
    pub name: String,
    pub cases: Vec<Case>,
}

pub fn canonical_json(value: &Value) -> String {
    serde_json::to_string(&sorted_json(value)).unwrap_or_else(|_| "null".to_string())
}

fn sorted_json(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let mut out = serde_json::Map::new();
            for k in keys {
                out.insert(k.clone(), sorted_json(&map[k]));
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(sorted_json).collect()),
        other => other.clone(),
    }
}

pub fn parse_snapshot(raw: &str, kind: SnapshotKind) -> Result<Snapshot, String> {
    let doc: Value =
        serde_json::from_str(raw).map_err(|e| format!("bad_snapshot: invalid JSON: {e}"))?;
    let obj = doc
        .as_object()
        .ok_or_else(|| "bad_snapshot: document must be a JSON object".to_string())?;
    let schema = obj
        .get("schema")
        .and_then(Value::as_str)
        .ok_or_else(|| "bad_snapshot: missing string schema".to_string())?;
    if schema != kind.schema() {
        return Err(format!(
            "bad_snapshot: schema must be {}, got {schema}",
            kind.schema()
        ));
    }
    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "bad_snapshot: missing non-empty string name".to_string())?;
    let raw_cases = obj
        .get("cases")
        .and_then(Value::as_array)
        .ok_or_else(|| "bad_snapshot: missing array cases".to_string())?;
    if raw_cases.is_empty() {
        return Err("bad_snapshot: cases must be a non-empty array".to_string());
    }
    let mut cases = Vec::with_capacity(raw_cases.len());
    let mut seen = BTreeSet::new();
    for (idx, item) in raw_cases.iter().enumerate() {
        let case = item
            .as_object()
            .ok_or_else(|| format!("bad_snapshot: case[{idx}] must be an object"))?;
        let id = case
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("bad_snapshot: case[{idx}] missing non-empty string id"))?
            .to_string();
        if seen.contains(&id) {
            return Err(format!("bad_snapshot: duplicate case id {id}"));
        }
        seen.insert(id.clone());
        let surface = case
            .get("surface")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("bad_snapshot: case {id} missing non-empty string surface"))?;
        if !SURFACES.contains(&surface) {
            return Err(format!("bad_snapshot: case {id} has unknown surface {surface}"));
        }
        let value = case
            .get(kind.value_key())
            .cloned()
            .ok_or_else(|| format!("bad_snapshot: case {id} missing {}", kind.value_key()))?;
        let notes = case
            .get("notes")
            .and_then(Value::as_str)
            .map(ToString::to_string);
        cases.push(Case {
            id,
            surface: surface.to_string(),
            value,
            notes,
        });
    }
    Ok(Snapshot {
        kind,
        name: name.to_string(),
        cases,
    })
}

pub fn diff_values(expected: &Value, actual: &Value) -> Vec<String> {
    let mut diffs = Vec::new();
    diff_at("", expected, actual, &mut diffs);
    diffs.sort();
    diffs.dedup();
    diffs
}

fn diff_at(path: &str, expected: &Value, actual: &Value, out: &mut Vec<String>) {
    if expected == actual {
        return;
    }
    match (expected, actual) {
        (Value::Object(e), Value::Object(a)) => {
            let mut keys: BTreeSet<&str> = BTreeSet::new();
            keys.extend(e.keys().map(String::as_str));
            keys.extend(a.keys().map(String::as_str));
            for key in keys {
                let child = if path.is_empty() {
                    format!(".{key}")
                } else {
                    format!("{path}.{key}")
                };
                match (e.get(key), a.get(key)) {
                    (Some(ev), Some(av)) => diff_at(&child, ev, av, out),
                    (Some(ev), None) => {
                        out.push(format!("{child}: expected {}, actual missing", canonical_json(ev)))
                    }
                    (None, Some(av)) => {
                        out.push(format!("{child}: expected missing, actual {}", canonical_json(av)))
                    }
                    (None, None) => {}
                }
            }
        }
        (Value::Array(e), Value::Array(a)) => {
            if e.len() != a.len() {
                out.push(format!(
                    "{path}: expected array length {}, actual {}",
                    e.len(),
                    a.len()
                ));
            }
            for i in 0..e.len().min(a.len()) {
                let child = format!("{path}[{i}]");
                diff_at(&child, &e[i], &a[i], out);
            }
        }
        _ => out.push(format!(
            "{path}: expected {}, actual {}",
            canonical_json(expected),
            canonical_json(actual)
        )),
    }
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Counts {
    pub total: usize,
    pub match_count: usize,
    pub mismatch_count: usize,
    pub missing_engine_count: usize,
    pub extra_engine_count: usize,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct CaseResult {
    pub status: String,
    pub id: String,
    pub surface: String,
    pub diff: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actual: Option<Value>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct ComparisonReport {
    pub verdict: String,
    pub counts: Counts,
    pub cases: Vec<CaseResult>,
}

pub fn compare_snapshots(
    oracle: &Snapshot,
    engine: &Snapshot,
    surface: Option<&str>,
) -> Result<ComparisonReport, String> {
    if oracle.kind != SnapshotKind::Oracle || engine.kind != SnapshotKind::Engine {
        return Err("internal: snapshots have the wrong kinds".to_string());
    }
    if let Some(s) = surface {
        if !SURFACES.contains(&s) {
            return Err(format!("bad_query: unknown surface {s}"));
        }
    }
    let keep = |surface_name: &str| match surface {
        Some(s) => s == surface_name,
        None => true,
    };
    let mut o_map: BTreeMap<(String, String), &Case> = BTreeMap::new();
    for case in &oracle.cases {
        if keep(&case.surface) {
            o_map.insert((case.surface.clone(), case.id.clone()), case);
        }
    }
    let mut e_map: BTreeMap<(String, String), &Case> = BTreeMap::new();
    for case in &engine.cases {
        if keep(&case.surface) {
            e_map.insert((case.surface.clone(), case.id.clone()), case);
        }
    }
    if o_map.is_empty() && e_map.is_empty() {
        return Err("bad_query: no cases match the requested comparison".to_string());
    }
    let mut cases = Vec::new();
    let mut counts = Counts {
        total: 0,
        match_count: 0,
        mismatch_count: 0,
        missing_engine_count: 0,
        extra_engine_count: 0,
    };

    for (key, oc) in &o_map {
        match e_map.get(key) {
            Some(ec) => {
                if oc.value == ec.value {
                    counts.match_count += 1;
                    cases.push(CaseResult {
                        status: "match".to_string(),
                        id: oc.id.clone(),
                        surface: oc.surface.clone(),
                        diff: Vec::new(),
                        expected: Some(oc.value.clone()),
                        actual: Some(ec.value.clone()),
                    });
                } else {
                    counts.mismatch_count += 1;
                    cases.push(CaseResult {
                        status: "mismatch".to_string(),
                        id: oc.id.clone(),
                        surface: oc.surface.clone(),
                        diff: diff_values(&oc.value, &ec.value),
                        expected: Some(oc.value.clone()),
                        actual: Some(ec.value.clone()),
                    });
                }
            }
            None => {
                counts.missing_engine_count += 1;
                cases.push(CaseResult {
                    status: "missing_engine".to_string(),
                    id: oc.id.clone(),
                    surface: oc.surface.clone(),
                    diff: vec![format!(
                        "missing engine case {}.{}",
                        oc.surface, oc.id
                    )],
                    expected: Some(oc.value.clone()),
                    actual: None,
                });
            }
        }
    }
    for (key, ec) in &e_map {
        if !o_map.contains_key(key) {
            counts.extra_engine_count += 1;
            cases.push(CaseResult {
                status: "extra_engine".to_string(),
                id: ec.id.clone(),
                surface: ec.surface.clone(),
                diff: vec![format!("extra engine case {}.{}", ec.surface, ec.id)],
                expected: None,
                actual: Some(ec.value.clone()),
            });
        }
    }
    counts.total = counts.match_count
        + counts.mismatch_count
        + counts.missing_engine_count
        + counts.extra_engine_count;
    let verdict = if counts.mismatch_count == 0
        && counts.missing_engine_count == 0
        && counts.extra_engine_count == 0
    {
        "parity"
    } else {
        "divergent"
    };
    Ok(ComparisonReport {
        verdict: verdict.to_string(),
        counts,
        cases,
    })
}

pub fn fixture_hashes() -> Vec<(&'static str, String, usize)> {
    vec![
        (
            "fixtures/contracts.json",
            sha256_hex(FIXTURE_CONTRACTS.as_bytes()),
            FIXTURE_CONTRACTS.len(),
        ),
        (
            "migrations/0001_init.sql",
            sha256_hex(MIGRATION_SQL.as_bytes()),
            MIGRATION_SQL.len(),
        ),
    ]
}

#[cfg(test)]
mod tests;
