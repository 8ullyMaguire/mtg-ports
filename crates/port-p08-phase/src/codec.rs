//! Lightweight phase state-codec parity: exact JSON state bytes, SHA-256 state
//! hashes, revisioned FULL frames and integrity-checked DELTA frames.
//!
//! A `WireState` retains the exact JSON text (only outer whitespace discarded).
//! Delta operations are named `set`/`delete` operations on JSON paths; a delta
//! is chosen only when its complete JSON frame is strictly smaller than FULL.
//! Applying a DELTA requires the matching base revision and base SHA-256 and
//! verifies the reconstructed result hash.

use anyhow::{bail, Context, Result};
use port_core::sha256_hex;
use serde_json::{json, Value};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WireState {
    bytes: Vec<u8>,
    revision: Option<u64>,
}

impl WireState {
    pub fn from_value(value: &Value) -> Self {
        Self {
            bytes: serde_json::to_vec(value).expect("serializable JSON value"),
            revision: None,
        }
    }

    pub fn from_text(text: &str) -> Result<Self> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            bail!("empty state");
        }
        serde_json::from_str::<Value>(trimmed).context("state is not valid JSON")?;
        Ok(Self {
            bytes: trimmed.as_bytes().to_vec(),
            revision: None,
        })
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self> {
        let text = String::from_utf8(bytes).context("state bytes are not UTF-8")?;
        Self::from_text(&text)
    }

    pub fn with_revision(mut self, revision: u64) -> Self {
        self.revision = Some(revision);
        self
    }

    pub fn revision(&self) -> Option<u64> {
        self.revision
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn value(&self) -> Result<Value> {
        serde_json::from_slice(&self.bytes).context("retained state is not JSON")
    }

    pub fn state_hash(&self) -> String {
        sha256_hex(&self.bytes)
    }
}

pub fn state_hash_bytes(bytes: &[u8]) -> String {
    sha256_hex(bytes)
}

pub fn state_hash_value(value: &Value) -> String {
    sha256_hex(&serde_json::to_vec(value).expect("serializable JSON value"))
}

fn path_from_segments(segments: &[Value]) -> Vec<Value> {
    segments.to_vec()
}

fn diff_value(
    old: &Value,
    new: &Value,
    path: &mut Vec<Value>,
    ops: &mut Vec<Value>,
) {
    match (old, new) {
        (Value::Object(a), Value::Object(b)) => {
            let mut keys = BTreeSet::new();
            keys.extend(a.keys().cloned());
            keys.extend(b.keys().cloned());
            for key in keys {
                path.push(Value::String(key.clone()));
                match (a.get(&key), b.get(&key)) {
                    (Some(old_v), Some(new_v)) => diff_value(old_v, new_v, path, ops),
                    (Some(_), None) => ops.push(json!({
                        "op": "delete",
                        "path": path_from_segments(path),
                    })),
                    (None, Some(new_v)) => ops.push(json!({
                        "op": "set",
                        "path": path_from_segments(path),
                        "value": new_v,
                    })),
                    (None, None) => {}
                }
                path.pop();
            }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (index, (old_v, new_v)) in a.iter().zip(b.iter()).enumerate() {
                path.push(Value::Number(index.into()));
                diff_value(old_v, new_v, path, ops);
                path.pop();
            }
        }
        (a, b) if a == b => {}
        (_, b) => ops.push(json!({
            "op": "set",
            "path": path_from_segments(path),
            "value": b,
        })),
    }
}

fn apply_ops(base: &Value, ops: &[Value]) -> Result<Value> {
    let mut result = base.clone();
    for op in ops {
        let kind = op
            .get("op")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow::anyhow!("delta operation missing op"))?;
        let path = op
            .get("path")
            .and_then(Value::as_array)
            .ok_or_else(|| anyhow::anyhow!("delta operation missing path"))?;
        if path.is_empty() {
            if kind == "set" {
                result = op
                    .get("value")
                    .cloned()
                    .ok_or_else(|| anyhow::anyhow!("set operation missing value"))?;
                continue;
            }
            bail!("cannot delete root state");
        }
        if !matches!(kind, "set" | "delete") {
            bail!("unknown delta operation {kind}");
        }
        let (last, parents) = path.split_last().unwrap();
        let mut cursor = &mut result;
        for seg in parents {
            cursor = step_mut(cursor, seg)?;
        }
        match (cursor, last) {
            (Value::Object(map), Value::String(key)) => {
                if kind == "set" {
                    let value = op
                        .get("value")
                        .cloned()
                        .ok_or_else(|| anyhow::anyhow!("set operation missing value"))?;
                    map.insert(key.clone(), value);
                } else {
                    map.remove(key);
                }
            }
            (Value::Array(items), Value::Number(number)) => {
                let index = number
                    .as_u64()
                    .ok_or_else(|| anyhow::anyhow!("array index must be unsigned"))?
                    as usize;
                if kind == "set" {
                    let slot = items
                        .get_mut(index)
                        .ok_or_else(|| anyhow::anyhow!("set index {index} out of range"))?;
                    *slot = op
                        .get("value")
                        .cloned()
                        .ok_or_else(|| anyhow::anyhow!("set operation missing value"))?;
                } else if index < items.len() {
                    items.remove(index);
                } else {
                    bail!("delete index {index} out of range");
                }
            }
            _ => bail!("delta path segment does not match container"),
        }
    }
    Ok(result)
}

fn step_mut<'a>(cursor: &'a mut Value, seg: &Value) -> Result<&'a mut Value> {
    match (cursor, seg) {
        (Value::Object(map), Value::String(key)) => map
            .get_mut(key)
            .ok_or_else(|| anyhow::anyhow!("path key {key} missing")),
        (Value::Array(items), Value::Number(number)) => {
            let index = number
                .as_u64()
                .ok_or_else(|| anyhow::anyhow!("array index must be unsigned"))?
                as usize;
            items
                .get_mut(index)
                .ok_or_else(|| anyhow::anyhow!("path index {index} out of range"))
        }
        _ => bail!("delta path segment does not match container"),
    }
}

/// Build a FULL or DELTA frame. `base` is `(state, revision)`; DELTA is used
/// only when a base is supplied and the complete delta frame is strictly
/// smaller than the complete FULL frame.
pub fn make_frame(
    base: Option<(&WireState, u64)>,
    next: &WireState,
    revision: u64,
    force: Option<&str>,
) -> Result<Value> {
    let next_value = next.value()?;
    let next_hash = next.state_hash();
    let full = json!({
        "kind": "Full",
        "revision": revision,
        "state_hash": next_hash,
        "state": next_value,
    });
    let Some((base_state, base_revision)) = base else {
        return Ok(full);
    };
    if force == Some("full") {
        return Ok(full);
    }
    let base_value = base_state.value()?;
    let mut ops = Vec::new();
    let mut path = Vec::new();
    diff_value(&base_value, &next_value, &mut path, &mut ops);
    let delta = json!({
        "kind": "Delta",
        "base_revision": base_revision,
        "revision": revision,
        "base_hash": base_state.state_hash(),
        "result_hash": next_hash,
        "patch": { "ops": ops },
    });
    let delta_len = serde_json::to_vec(&delta)?.len();
    let full_len = serde_json::to_vec(&full)?.len();
    if force == Some("delta") || delta_len < full_len {
        Ok(delta)
    } else {
        Ok(full)
    }
}

/// Apply a FULL or DELTA frame to a base JSON value.
pub fn apply_frame(base: &Value, base_revision: u64, frame: &Value) -> Result<(Value, u64, String)> {
    let kind = frame
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("frame missing kind"))?;
    match kind {
        "Full" => {
            let revision = frame
                .get("revision")
                .and_then(Value::as_u64)
                .ok_or_else(|| anyhow::anyhow!("FULL frame missing revision"))?;
            let state = frame
                .get("state")
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("FULL frame missing state"))?;
            let hash = frame
                .get("state_hash")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow::anyhow!("FULL frame missing state_hash"))?
                .to_string();
            let actual = state_hash_value(&state);
            if actual != hash {
                bail!("FULL frame hash mismatch");
            }
            Ok((state, revision, actual))
        }
        "Delta" => {
            let frame_base_revision = frame
                .get("base_revision")
                .and_then(Value::as_u64)
                .ok_or_else(|| anyhow::anyhow!("DELTA frame missing base_revision"))?;
            if frame_base_revision != base_revision {
                bail!("DELTA base revision mismatch");
            }
            let base_hash = frame
                .get("base_hash")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow::anyhow!("DELTA frame missing base_hash"))?;
            let actual_base_hash = state_hash_value(base);
            if actual_base_hash != base_hash {
                bail!("DELTA base hash mismatch");
            }
            let revision = frame
                .get("revision")
                .and_then(Value::as_u64)
                .ok_or_else(|| anyhow::anyhow!("DELTA frame missing revision"))?;
            let ops = frame
                .get("patch")
                .and_then(|patch| patch.get("ops"))
                .and_then(Value::as_array)
                .ok_or_else(|| anyhow::anyhow!("DELTA frame missing patch.ops"))?;
            let result = apply_ops(base, ops)?;
            let result_hash = state_hash_value(&result);
            let expected = frame
                .get("result_hash")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow::anyhow!("DELTA frame missing result_hash"))?;
            if result_hash != expected {
                bail!("DELTA result hash mismatch");
            }
            Ok((result, revision, result_hash))
        }
        other => bail!("unknown frame kind {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_state() -> Value {
        json!({
            "turn_number": 1,
            "active_player": 0,
            "players": [
                {"id": 0, "life": 20, "hand": [1, 2], "library": [3, 4]},
                {"id": 1, "life": 20, "hand": [5], "library": [6]}
            ],
            "objects": {"1": {"name": "Lightning Bolt", "zone": "Hand"}},
            "waiting_for": {"type": "Priority", "data": {"player": 0}}
        })
    }

    #[test]
    fn state_hash_tracks_exact_bytes_not_revision_metadata() {
        let text = " { \"a\" : 1 } ";
        let state = WireState::from_text(text).unwrap().with_revision(7);
        assert_eq!(state.bytes(), b"{ \"a\" : 1 }");
        assert_eq!(state.state_hash(), sha256_hex(b"{ \"a\" : 1 }"));
        let same = WireState::from_text("{ \"a\" : 1 }").unwrap().with_revision(9);
        assert_eq!(state.state_hash(), same.state_hash());
        let reformatted = WireState::from_text("{\"a\":1}").unwrap();
        assert_ne!(state.state_hash(), reformatted.state_hash());
    }

    #[test]
    fn delta_is_smaller_and_reconstructs_exact_result_hash() {
        let mut base_value = base_state();
        base_value["padding"] = json!("x".repeat(512));
        let mut next_value = base_value.clone();
        next_value["players"][1]["life"] = json!(17);
        next_value["objects"]["1"]["zone"] = json!("Graveyard");
        next_value["waiting_for"]["data"]["player"] = json!(1);
        let base = WireState::from_value(&base_value).with_revision(1);
        let next = WireState::from_value(&next_value).with_revision(2);
        let frame = make_frame(Some((&base, 1)), &next, 2, None).unwrap();
        assert_eq!(frame["kind"], "Delta");
        assert_eq!(frame["base_revision"], 1);
        assert_eq!(frame["result_hash"], next.state_hash());
        let (result, revision, result_hash) = apply_frame(&base_value, 1, &frame).unwrap();
        assert_eq!(revision, 2);
        assert_eq!(result, next_value);
        assert_eq!(result_hash, next.state_hash());
    }

    #[test]
    fn delta_rejects_stale_base_and_tampered_result() {
        let base_value = base_state();
        let mut next_value = base_value.clone();
        next_value["players"][0]["life"] = json!(18);
        let base = WireState::from_value(&base_value).with_revision(3);
        let next = WireState::from_value(&next_value).with_revision(4);
        let mut frame = make_frame(Some((&base, 3)), &next, 4, Some("delta")).unwrap();
        assert!(apply_frame(&base_value, 2, &frame).is_err());
        frame["result_hash"] = json!("00".repeat(32));
        assert!(apply_frame(&base_value, 3, &frame).is_err());
    }

    #[test]
    fn full_is_chosen_when_delta_is_not_strictly_smaller() {
        let base_value = base_state();
        let next_value = json!({"turn_number": 2});
        let base = WireState::from_value(&base_value).with_revision(1);
        let next = WireState::from_value(&next_value).with_revision(2);
        let frame = make_frame(Some((&base, 1)), &next, 2, None).unwrap();
        assert_eq!(frame["kind"], "Full");
        let (result, revision, hash) = apply_frame(&base_value, 1, &frame).unwrap();
        assert_eq!(revision, 2);
        assert_eq!(result, next_value);
        assert_eq!(hash, next.state_hash());
    }
}
