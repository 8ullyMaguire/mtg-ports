//! Embedded phase compatibility fixtures, compact card/probe fixtures and
//! provenance seeding. No network is ever used to obtain data.

use anyhow::{anyhow, bail, Context, Result};
use port_core::{record_provenance, sha256_hex};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::Path;

pub const PHASE_SOURCE_PIN: &str = "7b2e7baa436d05a26ec6136357613f8d4aea9784";
pub const PHASE_VERSION: &str = "0.148.0";
pub const MANIFEST: &str = include_str!("../fixtures/manifest.json");
pub const CARD_EXPORT: &str = include_str!("../fixtures/card-export-fixture.json");
pub const COVERAGE_PROBE: &str = include_str!("../fixtures/coverage-probe-24.json");
pub const PROTOCOL_BASELINE: &str = include_str!("../fixtures/protocol-baseline.json");

const EMBEDDED: &[(&str, &[u8])] = &[
    (
        "adapter-contract/combat_damage_submissions.json",
        include_bytes!("../fixtures/adapter-contract/combat_damage_submissions.json"),
    ),
    (
        "adapter-contract/game_action.json",
        include_bytes!("../fixtures/adapter-contract/game_action.json"),
    ),
    (
        "adapter-contract/game_object.json",
        include_bytes!("../fixtures/adapter-contract/game_object.json"),
    ),
    (
        "adapter-contract/game_started.json",
        include_bytes!("../fixtures/adapter-contract/game_started.json"),
    ),
    (
        "adapter-contract/life_projection.json",
        include_bytes!("../fixtures/adapter-contract/life_projection.json"),
    ),
    (
        "adapter-contract/shortcut_allocation_submission.json",
        include_bytes!("../fixtures/adapter-contract/shortcut_allocation_submission.json"),
    ),
    (
        "adapter-contract/state_update.json",
        include_bytes!("../fixtures/adapter-contract/state_update.json"),
    ),
    (
        "adapter-contract/waiting_for.json",
        include_bytes!("../fixtures/adapter-contract/waiting_for.json"),
    ),
    (
        "adapter-contract/waiting_for_category_choice.json",
        include_bytes!("../fixtures/adapter-contract/waiting_for_category_choice.json"),
    ),
    (
        "adapter-contract/waiting_for_choose_dungeon.json",
        include_bytes!("../fixtures/adapter-contract/waiting_for_choose_dungeon.json"),
    ),
    (
        "adapter-contract/waiting_for_dig_choice.json",
        include_bytes!("../fixtures/adapter-contract/waiting_for_dig_choice.json"),
    ),
    (
        "adapter-contract/waiting_for_priority.json",
        include_bytes!("../fixtures/adapter-contract/waiting_for_priority.json"),
    ),
    (
        "card-export-fixture.json",
        include_bytes!("../fixtures/card-export-fixture.json"),
    ),
    (
        "coverage-probe-24.json",
        include_bytes!("../fixtures/coverage-probe-24.json"),
    ),
    (
        "draft-contract/fifo_legacy_admission.json",
        include_bytes!("../fixtures/draft-contract/fifo_legacy_admission.json"),
    ),
    (
        "protocol-baseline.json",
        include_bytes!("../fixtures/protocol-baseline.json"),
    ),
];

#[derive(Debug, Clone)]
pub struct FixtureInfo {
    pub path: String,
    pub bytes: usize,
    pub sha256: String,
}

pub fn embedded(path: &str) -> Option<&'static [u8]> {
    EMBEDDED.iter().find(|(p, _)| *p == path).map(|(_, b)| *b)
}

pub fn embedded_paths() -> Vec<&'static str> {
    EMBEDDED.iter().map(|(p, _)| *p).collect()
}

pub fn manifest_sha256() -> String {
    sha256_hex(MANIFEST.as_bytes())
}

pub fn manifest_value() -> Result<Value> {
    serde_json::from_str(MANIFEST).context("embedded fixture manifest is not JSON")
}

pub fn verify_manifest() -> Result<Vec<FixtureInfo>> {
    let manifest = manifest_value()?;
    let entries = manifest
        .get("fixtures")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("fixture manifest has no fixtures array"))?;
    let mut listed = BTreeSet::new();
    let mut out = Vec::new();
    for entry in entries {
        let path = entry
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("manifest entry missing path"))?;
        listed.insert(path.to_string());
        let bytes = embedded(path).ok_or_else(|| anyhow!("manifest path {path} is not embedded"))?;
        let expected_bytes = entry.get("bytes").and_then(Value::as_u64).unwrap_or(u64::MAX);
        if bytes.len() as u64 != expected_bytes {
            bail!(
                "fixture {path} byte count mismatch: embedded {} manifest {expected_bytes}",
                bytes.len()
            );
        }
        let expected_sha = entry
            .get("sha256")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("manifest entry {path} missing sha256"))?;
        let actual = sha256_hex(bytes);
        if actual != expected_sha {
            bail!("fixture {path} sha256 mismatch: {actual} != {expected_sha}");
        }
        out.push(FixtureInfo {
            path: path.to_string(),
            bytes: bytes.len(),
            sha256: actual,
        });
    }
    for path in embedded_paths() {
        if !listed.contains(path) {
            bail!("embedded fixture {path} is missing from manifest");
        }
    }
    Ok(out)
}

pub fn fixture_list_json() -> Result<Value> {
    let infos = verify_manifest()?;
    Ok(json!({
        "phase_source_pin": PHASE_SOURCE_PIN,
        "phase_version": PHASE_VERSION,
        "manifest_sha256": manifest_sha256(),
        "count": infos.len(),
        "fixtures": infos.into_iter().map(|f| json!({
            "path": f.path, "bytes": f.bytes, "sha256": f.sha256
        })).collect::<Vec<_>>(),
    }))
}

pub fn protocol_versions() -> Result<Value> {
    let baseline: Value = serde_json::from_str(PROTOCOL_BASELINE)?;
    for key in ["full", "wire", "lobby", "draft", "directory", "minimumLobby"] {
        if baseline.get(key).and_then(Value::as_u64).is_none() {
            bail!("protocol baseline missing {key}");
        }
    }
    Ok(baseline)
}

pub fn probe_fixture() -> Result<Value> {
    serde_json::from_str(COVERAGE_PROBE).context("coverage probe fixture is not JSON")
}

pub fn probe_entries() -> Result<Vec<Value>> {
    let fixture = probe_fixture()?;
    fixture
        .get("cards")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(|| anyhow!("coverage probe fixture has no cards array"))
}

pub fn probe_card(name: &str) -> Result<Option<Value>> {
    let key = name.to_lowercase();
    Ok(probe_entries()?
        .into_iter()
        .find(|entry| {
            entry
                .get("card_name")
                .and_then(Value::as_str)
                .map(|n| n.to_lowercase() == key)
                .unwrap_or(false)
        }))
}

pub fn validate_card_export_bytes(bytes: &[u8]) -> Result<Vec<(String, Value)>> {
    let value: Value = serde_json::from_slice(bytes).context("card export is not valid JSON")?;
    let map = value
        .as_object()
        .ok_or_else(|| anyhow!("card export must be a JSON object keyed by card name"))?;
    if map.is_empty() {
        bail!("card export contains 0 cards");
    }
    let mut cards = Vec::with_capacity(map.len());
    for (key, face) in map {
        let obj = face
            .as_object()
            .ok_or_else(|| anyhow!("card {key} is not an object"))?;
        let name = obj
            .get("name")
            .and_then(Value::as_str)
            .filter(|name| !name.trim().is_empty())
            .ok_or_else(|| anyhow!("card {key} missing name"))?;
        if !obj.get("card_type").is_some_and(Value::is_object) {
            bail!("card {key} ({name}) missing card_type object");
        }
        if !obj.get("mana_cost").is_some_and(Value::is_object) {
            bail!("card {key} ({name}) missing mana_cost object");
        }
        cards.push((key.clone(), face.clone()));
    }
    Ok(cards)
}

pub fn card_export_cards() -> Result<Vec<(String, Value)>> {
    validate_card_export_bytes(CARD_EXPORT.as_bytes())
}

pub fn card_by_name(name: &str) -> Result<Option<Value>> {
    let key = name.to_lowercase();
    Ok(card_export_cards()?
        .into_iter()
        .find(|(k, face)| {
            k.to_lowercase() == key
                || face
                    .get("name")
                    .and_then(Value::as_str)
                    .map(|n| n.to_lowercase() == key)
                    .unwrap_or(false)
        })
        .map(|(k, face)| {
            let mut obj = face;
            if let Some(map) = obj.as_object_mut() {
                map.insert("fixture_key".into(), json!(k));
            }
            obj
        }))
}

pub fn import_cards_bytes(
    conn: &Connection,
    bytes: &[u8],
    source: &str,
) -> Result<(usize, String, Vec<(String, Value)>)> {
    let cards = validate_card_export_bytes(bytes)?;
    let sha = sha256_hex(bytes);
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO card_snapshots(source, sha256, bytes, card_count, meta_json)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            source,
            sha,
            bytes.len() as i64,
            cards.len() as i64,
            json!({"source": source, "phase_source_pin": PHASE_SOURCE_PIN}).to_string()
        ],
    )?;
    for (key, face) in &cards {
        let name = face
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(key.as_str());
        tx.execute(
            "INSERT INTO cards(name_key, name, data_json, source, snapshot_sha256)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(name_key) DO UPDATE SET
               name=excluded.name, data_json=excluded.data_json,
               source=excluded.source, snapshot_sha256=excluded.snapshot_sha256",
            params![
                key.to_lowercase(),
                name,
                face.to_string(),
                source,
                sha
            ],
        )?;
    }
    tx.commit()?;
    Ok((cards.len(), sha, cards))
}

pub fn seed_embedded(conn: &Connection, data_dir: &Path) -> Result<()> {
    let seeded: Option<String> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'fixtures_seeded'",
            [],
            |row| row.get(0),
        )
        .ok();
    if seeded.as_deref() == Some("1") {
        return Ok(());
    }
    let infos = verify_manifest()?;
    let cards = card_export_cards()?;
    let export_sha = sha256_hex(CARD_EXPORT.as_bytes());
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO card_snapshots(source, sha256, bytes, card_count, meta_json)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            "embedded:card-export-fixture.json",
            export_sha,
            CARD_EXPORT.len() as i64,
            cards.len() as i64,
            json!({"phase_source_pin": PHASE_SOURCE_PIN, "embedded": true}).to_string()
        ],
    )?;
    for (key, face) in &cards {
        let name = face
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(key.as_str());
        tx.execute(
            "INSERT OR REPLACE INTO cards(name_key, name, data_json, source, snapshot_sha256)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                key.to_lowercase(),
                name,
                face.to_string(),
                "embedded:card-export-fixture.json",
                export_sha
            ],
        )?;
    }
    let probe = probe_fixture()?;
    for entry in probe
        .get("cards")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("probe fixture missing cards"))?
    {
        let name = entry
            .get("card_name")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("probe entry missing card_name"))?;
        let supported = entry.get("supported").and_then(Value::as_bool).unwrap_or(false);
        let gaps = entry.get("gap_count").and_then(Value::as_u64).unwrap_or(0);
        let set_code = entry.get("set_code").and_then(Value::as_str).unwrap_or("");
        tx.execute(
            "INSERT OR REPLACE INTO probe_cards(card_name, set_code, supported, gap_count, entry_json)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![name, set_code, supported as i64, gaps as i64, entry.to_string()],
        )?;
    }
    tx.execute(
        "INSERT OR REPLACE INTO meta(key, value) VALUES ('fixtures_seeded', '1')",
        [],
    )?;
    tx.commit()?;
    for info in &infos {
        record_provenance(data_dir, &format!("embedded:{}", info.path), &info.sha256, info.bytes)?;
    }
    Ok(())
}

pub fn probe_summary(entries: &[Value]) -> Value {
    let total = entries.len();
    let supported = entries
        .iter()
        .filter(|e| e.get("supported").and_then(Value::as_bool).unwrap_or(false))
        .count();
    let with_gaps = entries
        .iter()
        .filter(|e| e.get("gap_count").and_then(Value::as_u64).unwrap_or(0) > 0)
        .count();
    json!({
        "total": total,
        "supported": supported,
        "unsupported": total - supported,
        "with_gaps": with_gaps,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn embedded_fixtures_match_manifest_and_phase_protocol_baseline() {
        let infos = verify_manifest().unwrap();
        assert_eq!(infos.len(), 16);
        let versions = protocol_versions().unwrap();
        assert_eq!(versions["full"], 159);
        assert_eq!(versions["lobby"], 16);
        assert_eq!(versions["minimumLobby"], 2);
        let started: Value =
            serde_json::from_slice(embedded("adapter-contract/game_started.json").unwrap()).unwrap();
        assert_eq!(started["type"], "GameStarted");
        assert_eq!(started["data"]["state"]["turn_number"], 1);
        let action: Value =
            serde_json::from_slice(embedded("adapter-contract/game_action.json").unwrap()).unwrap();
        assert_eq!(action["type"], "ChooseLegend");
        let draft: Value = serde_json::from_slice(
            embedded("draft-contract/fifo_legacy_admission.json").unwrap(),
        )
        .unwrap();
        assert!(draft.is_object() || draft.is_array());
        assert_eq!(manifest_sha256().len(), 64);
    }

    #[test]
    fn card_export_and_probe_fixture_are_real_pinned_data() {
        let cards = card_export_cards().unwrap();
        assert_eq!(cards.len(), 3);
        let bolt = card_by_name("lightning bolt").unwrap().unwrap();
        assert_eq!(bolt["name"], "Lightning Bolt");
        assert_eq!(bolt["oracle_text"], "Lightning Bolt deals 3 damage to any target.");
        assert!(card_by_name("Mountain").unwrap().is_none());

        let entries = probe_entries().unwrap();
        assert_eq!(entries.len(), 24);
        let summary = probe_summary(&entries);
        assert_eq!(summary["total"], 24);
        assert_eq!(summary["supported"], 23);
        assert_eq!(summary["unsupported"], 1);
        let ajani = probe_card("Ajani Goldmane").unwrap().unwrap();
        assert_eq!(ajani["supported"], false);
        assert_eq!(ajani["gap_count"], 1);
        let bears = probe_card("grizzly bears").unwrap().unwrap();
        assert_eq!(bears["supported"], true);
        let fixture = probe_fixture().unwrap();
        assert_eq!(fixture["metadata"]["card_data_hash"], "12cfd6b9ff07182c");
        assert_eq!(fixture["metadata"]["total_cards"], 36409);
    }

    #[test]
    fn seed_embedded_records_provenance_and_import_upserts_cards() {
        let dir = tempdir().unwrap();
        let conn = port_core::open_db(dir.path(), &[("0001_init", include_str!("../migrations/0001_init.sql"))]).unwrap();
        seed_embedded(&conn, dir.path()).unwrap();
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM cards", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 3);
        let probe_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM probe_cards", [], |r| r.get(0))
            .unwrap();
        assert_eq!(probe_count, 24);
        let provenance = std::fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap();
        assert!(provenance.contains("card-export-fixture.json"));
        assert!(provenance.contains("coverage-probe-24.json"));
        // Second seed is idempotent (no duplicate provenance).
        seed_embedded(&conn, dir.path()).unwrap();
        let again = std::fs::read_to_string(dir.path().join("provenance.jsonl")).unwrap();
        assert_eq!(provenance.lines().count(), again.lines().count());

        let (n, sha, _) = import_cards_bytes(&conn, CARD_EXPORT.as_bytes(), "test-import").unwrap();
        assert_eq!(n, 3);
        assert_eq!(sha.len(), 64);
        let snapshots: i64 = conn
            .query_row("SELECT COUNT(*) FROM card_snapshots", [], |r| r.get(0))
            .unwrap();
        assert_eq!(snapshots, 2);
        assert!(validate_card_export_bytes(b"{\"x\":{\"name\":\"X\"}}").is_err());
        assert!(validate_card_export_bytes(b"{\"x\":{\"name\":\"X\",\"mana_cost\":{}}}").is_err());
        assert!(validate_card_export_bytes(b"[]").is_err());
    }
}
