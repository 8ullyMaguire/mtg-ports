//! phase wire envelope: `[0x00][raw UTF-8 JSON]` or `[0x01][gzip JSON]`.
//!
//! Kept aligned with phase's `crates/phase-server/src/wire.rs` constants:
//! 256-byte compression threshold and gzip level 3. Text frames remain the
//! fallback when no binary envelope was negotiated.

use anyhow::{bail, Context, Result};
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use std::io::{Read, Write};

pub const FORMAT_RAW: u8 = 0x00;
pub const FORMAT_GZIP: u8 = 0x01;
pub const COMPRESSION_THRESHOLD: usize = 256;
pub const COMPRESSION_LEVEL: u32 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WireFrame {
    Text(String),
    Binary(Vec<u8>),
}

pub fn encode_envelope(json: &str) -> Vec<u8> {
    let bytes = json.as_bytes();
    if bytes.len() < COMPRESSION_THRESHOLD {
        let mut out = Vec::with_capacity(bytes.len() + 1);
        out.push(FORMAT_RAW);
        out.extend_from_slice(bytes);
        return out;
    }
    let mut encoder = GzEncoder::new(vec![FORMAT_GZIP], Compression::new(COMPRESSION_LEVEL));
    encoder
        .write_all(bytes)
        .expect("writing to an in-memory gzip encoder cannot fail");
    encoder
        .finish()
        .expect("finishing an in-memory gzip encoder cannot fail")
}

pub fn decode_envelope(bytes: &[u8], max_json_bytes: usize) -> Result<String> {
    let (&format, payload) = bytes
        .split_first()
        .ok_or_else(|| anyhow::anyhow!("empty binary envelope"))?;
    let decoded = match format {
        FORMAT_RAW => {
            if payload.len() > max_json_bytes {
                bail!("payload exceeds {max_json_bytes} bytes");
            }
            payload.to_vec()
        }
        FORMAT_GZIP => {
            let mut decoder = GzDecoder::new(payload);
            let mut limited = (&mut decoder).take((max_json_bytes as u64) + 1);
            let mut out = Vec::new();
            limited
                .read_to_end(&mut out)
                .context("gzip envelope is not valid gzip")?;
            if out.len() > max_json_bytes {
                bail!("decoded payload exceeds {max_json_bytes} bytes");
            }
            out
        }
        other => bail!("unknown wire format version: 0x{other:02x}"),
    };
    String::from_utf8(decoded).context("wire envelope is not UTF-8 JSON")
}

pub fn encode_json_message(json: &str, use_envelope: bool) -> WireFrame {
    if !use_envelope {
        return WireFrame::Text(json.to_string());
    }
    WireFrame::Binary(encode_envelope(json))
}

pub fn decode_json_message(frame: &WireFrame, max_json_bytes: usize) -> Result<String> {
    match frame {
        WireFrame::Text(text) => {
            if text.len() > max_json_bytes {
                bail!("text frame exceeds {max_json_bytes} bytes");
            }
            Ok(text.clone())
        }
        WireFrame::Binary(bytes) => decode_envelope(bytes, max_json_bytes),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelope_roundtrips_small_raw_and_large_gzip() {
        let small = r#"{"type":"Pong","data":{"timestamp":7}}"#;
        let raw = encode_envelope(small);
        assert_eq!(raw[0], FORMAT_RAW);
        assert_eq!(raw.len(), small.len() + 1);
        assert_eq!(decode_envelope(&raw, 4096).unwrap(), small);

        let large = format!(
            r#"{{"type":"StateUpdate","data":{{"note":"{}"}}}}"#,
            "x".repeat(COMPRESSION_THRESHOLD * 2)
        );
        let gzip = encode_envelope(&large);
        assert_eq!(gzip[0], FORMAT_GZIP);
        assert_eq!(decode_envelope(&gzip, 4096).unwrap(), large);
        assert!(gzip.len() < large.len());
    }

    #[test]
    fn envelope_rejects_unknown_format_empty_and_oversized() {
        assert!(decode_envelope(&[], 1024).is_err());
        assert!(decode_envelope(&[0x7f, b'{', b'}'], 1024).is_err());
        let raw = encode_envelope("{\"a\":1}");
        assert!(decode_envelope(&raw, 4).is_err());
        let gzip = encode_envelope(&"y".repeat(COMPRESSION_THRESHOLD * 4));
        assert!(decode_envelope(&gzip, 16).is_err());
    }

    #[test]
    fn text_fallback_is_preserved_when_envelope_not_negotiated() {
        let json = r#"{"type":"ServerHello","data":{"protocol_version":159}}"#;
        let frame = encode_json_message(json, false);
        assert_eq!(frame, WireFrame::Text(json.to_string()));
        assert_eq!(decode_json_message(&frame, 4096).unwrap(), json);
        let binary = encode_json_message(json, true);
        assert!(matches!(binary, WireFrame::Binary(_)));
        assert_eq!(decode_json_message(&binary, 4096).unwrap(), json);
    }
}
