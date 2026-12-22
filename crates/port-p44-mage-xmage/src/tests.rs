use crate::*;
use serde_json::json;

fn oracle_doc(cases: Value) -> String {
    json!({"schema": ORACLE_SCHEMA, "name": "selftest-oracle", "cases": cases}).to_string()
}

fn engine_doc(cases: Value) -> String {
    json!({"schema": ENGINE_SCHEMA, "name": "selftest-engine", "cases": cases}).to_string()
}

#[test]
fn parses_valid_oracle_and_engine_documents() {
    let o = parse_snapshot(
        &oracle_doc(json!([
            {"id": "t1", "surface": "rules_text", "expected": "alpha -> beta", "notes": "unit"},
            {"id": "i1", "surface": "card_interaction", "expected": {"phase": "declared", "count": 1}}
        ])),
        SnapshotKind::Oracle,
    )
    .unwrap();
    assert_eq!(o.name, "selftest-oracle");
    assert_eq!(o.cases.len(), 2);
    assert_eq!(o.cases[0].id, "t1");
    assert_eq!(o.cases[0].value, json!("alpha -> beta"));
    assert_eq!(o.cases[0].notes.as_deref(), Some("unit"));
    assert_eq!(o.cases[1].surface, "card_interaction");

    let e = parse_snapshot(
        &engine_doc(json!([
            {"id": "b1", "surface": "rules_behavior", "actual": [1, 2, 3]}
        ])),
        SnapshotKind::Engine,
    )
    .unwrap();
    assert_eq!(e.kind, SnapshotKind::Engine);
    assert_eq!(e.cases[0].value, json!([1, 2, 3]));
}

#[test]
fn rejects_bad_documents() {
    let cases = [
        "not json".to_string(),
        json!({"schema": "wrong", "name": "x", "cases": [{"id": "a", "surface": "rules_text", "expected": "x"}]}).to_string(),
        json!({"schema": ORACLE_SCHEMA, "name": "x", "cases": []}).to_string(),
        json!({"schema": ORACLE_SCHEMA, "name": "x", "cases": [{"id": "a", "surface": "not_a_surface", "expected": "x"}]}).to_string(),
        json!({"schema": ORACLE_SCHEMA, "name": "x", "cases": [{"id": "a", "surface": "rules_text"}]}).to_string(),
        json!({"schema": ORACLE_SCHEMA, "name": "x", "cases": [
            {"id": "dup", "surface": "rules_text", "expected": "x"},
            {"id": "dup", "surface": "rules_text", "expected": "y"}
        ]}).to_string(),
        json!({"schema": ORACLE_SCHEMA, "name": "x", "cases": [{"id": "", "surface": "rules_text", "expected": "x"}]}).to_string(),
    ];
    for raw in cases {
        let err = parse_snapshot(&raw, SnapshotKind::Oracle).unwrap_err();
        assert!(err.starts_with("bad_snapshot:"), "unexpected error: {err}");
    }
    // Engine documents require "actual", not "expected".
    let err = parse_snapshot(
        &json!({"schema": ENGINE_SCHEMA, "name": "x", "cases": [{"id": "a", "surface": "rules_text", "expected": "x"}]}).to_string(),
        SnapshotKind::Engine,
    )
    .unwrap_err();
    assert!(err.contains("missing actual"), "{err}");
    // Oracle documents require "expected", not "actual".
    let err = parse_snapshot(
        &json!({"schema": ORACLE_SCHEMA, "name": "x", "cases": [{"id": "a", "surface": "rules_text", "actual": "x"}]}).to_string(),
        SnapshotKind::Oracle,
    )
    .unwrap_err();
    assert!(err.contains("missing expected"), "{err}");
}

#[test]
fn compares_matches_mismatches_missing_and_extra() {
    let oracle = parse_snapshot(
        &oracle_doc(json!([
            {"id": "match", "surface": "rules_text", "expected": "same"},
            {"id": "mismatch", "surface": "card_interaction", "expected": {"nested": {"count": 1}, "list": [1, 2]}},
            {"id": "missing", "surface": "rules_behavior", "expected": {"step": "x"}}
        ])),
        SnapshotKind::Oracle,
    )
    .unwrap();
    let engine = parse_snapshot(
        &engine_doc(json!([
            {"id": "match", "surface": "rules_text", "actual": "same"},
            {"id": "mismatch", "surface": "card_interaction", "actual": {"nested": {"count": 2}, "list": [1, 2, 3]}},
            {"id": "extra", "surface": "rules_text", "actual": "extra"}
        ])),
        SnapshotKind::Engine,
    )
    .unwrap();
    let report = compare_snapshots(&oracle, &engine, None).unwrap();
    assert_eq!(report.verdict, "divergent");
    assert_eq!(report.counts.total, 4);
    assert_eq!(report.counts.match_count, 1);
    assert_eq!(report.counts.mismatch_count, 1);
    assert_eq!(report.counts.missing_engine_count, 1);
    assert_eq!(report.counts.extra_engine_count, 1);
    let by_id: std::collections::BTreeMap<&str, &CaseResult> =
        report.cases.iter().map(|c| (c.id.as_str(), c)).collect();
    assert_eq!(by_id["match"].status, "match");
    assert_eq!(by_id["mismatch"].status, "mismatch");
    assert_eq!(by_id["missing"].status, "missing_engine");
    assert_eq!(by_id["extra"].status, "extra_engine");
    let diff = &by_id["mismatch"].diff;
    assert!(diff.iter().any(|d| d.contains(".nested.count")), "{diff:?}");
    assert!(diff.iter().any(|d| d.contains("array length 2")), "{diff:?}");
    assert_eq!(by_id["missing"].actual, None);
    assert_eq!(by_id["extra"].expected, None);
    assert_eq!(by_id["match"].expected, Some(json!("same")));
}

#[test]
fn compare_reports_parity_and_filters_surface() {
    let oracle = parse_snapshot(
        &oracle_doc(json!([
            {"id": "t1", "surface": "rules_text", "expected": "same"},
            {"id": "i1", "surface": "card_interaction", "expected": {"ok": true}}
        ])),
        SnapshotKind::Oracle,
    )
    .unwrap();
    let engine = parse_snapshot(
        &engine_doc(json!([
            {"id": "i1", "surface": "card_interaction", "actual": {"ok": true}},
            {"id": "t1", "surface": "rules_text", "actual": "same"}
        ])),
        SnapshotKind::Engine,
    )
    .unwrap();
    let report = compare_snapshots(&oracle, &engine, None).unwrap();
    assert_eq!(report.verdict, "parity");
    assert_eq!(report.counts.total, 2);
    assert_eq!(report.counts.match_count, 2);
    assert!(report.cases.iter().all(|c| c.status == "match"));

    let only_text = compare_snapshots(&oracle, &engine, Some("rules_text")).unwrap();
    assert_eq!(only_text.verdict, "parity");
    assert_eq!(only_text.counts.total, 1);
    assert_eq!(only_text.cases[0].id, "t1");

    let err = compare_snapshots(&oracle, &engine, Some("bogus")).unwrap_err();
    assert!(err.starts_with("bad_query:"), "{err}");

    let empty_oracle = parse_snapshot(
        &oracle_doc(json!([
            {"id": "t1", "surface": "rules_text", "expected": "same"}
        ])),
        SnapshotKind::Oracle,
    )
    .unwrap();
    let empty_engine = parse_snapshot(
        &engine_doc(json!([
            {"id": "i1", "surface": "card_interaction", "actual": "x"}
        ])),
        SnapshotKind::Engine,
    )
    .unwrap();
    let err = compare_snapshots(&empty_oracle, &empty_engine, Some("rules_behavior")).unwrap_err();
    assert!(err.starts_with("bad_query:"), "{err}");
}

#[test]
fn canonical_json_ignores_key_order_and_diff_arrays() {
    assert_eq!(
        canonical_json(&json!({"b": 1, "a": 2})),
        canonical_json(&json!({"a": 2, "b": 1}))
    );
    assert!(diff_values(&json!({"a": [1, 2]}), &json!({"a": [1, 2]})).is_empty());
    let path_diff = diff_values(&json!({"a": [{"x": 1}]}), &json!({"a": [{"x": 2}]}));
    assert!(path_diff.iter().any(|d| d.starts_with(".a[0].x")), "{path_diff:?}");
    let key_diff = diff_values(&json!({"a": 1}), &json!({"b": 1}));
    assert_eq!(key_diff.len(), 2, "{key_diff:?}");
}

#[test]
fn kind_contract_methods_are_distinct() {
    assert_eq!(SnapshotKind::Oracle.schema(), ORACLE_SCHEMA);
    assert_eq!(SnapshotKind::Engine.schema(), ENGINE_SCHEMA);
    assert_eq!(SnapshotKind::Oracle.value_key(), "expected");
    assert_eq!(SnapshotKind::Engine.value_key(), "actual");
    assert_ne!(SnapshotKind::Oracle.table(), SnapshotKind::Engine.table());
    assert_eq!(SnapshotKind::Oracle.object_name(), "oracle_snapshot");
    assert_eq!(SnapshotKind::Engine.object_name(), "engine_snapshot");
}

#[test]
fn embedded_contract_fixture_names_blocked_rows() {
    let doc: Value = serde_json::from_str(FIXTURE_CONTRACTS).unwrap();
    assert_eq!(doc["schema"], "p44-harness-contracts-v1");
    assert_eq!(doc["reference_only"], true);
    let surfaces: Vec<&str> = doc["surfaces"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(surfaces, SURFACES.to_vec());
    let blocked: Vec<&str> = doc["blocked_inputs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["row"].as_str().unwrap())
        .collect();
    assert_eq!(blocked, vec!["P44-03", "P44-05"]);
    let hashes = fixture_hashes();
    assert_eq!(hashes.len(), 2);
    let oracle_schema = doc["documents"]["oracle"]["schema"].as_str().unwrap();
    let engine_schema = doc["documents"]["engine"]["schema"].as_str().unwrap();
    assert_eq!(oracle_schema, ORACLE_SCHEMA);
    assert_eq!(engine_schema, ENGINE_SCHEMA);
    assert_eq!(hashes[0].1, port_core::sha256_hex(FIXTURE_CONTRACTS.as_bytes()));
}
