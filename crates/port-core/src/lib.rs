//! Shared lightweight runtime for mtg-ports binaries.
//!
//! Single binary ports share data-directory handling, SQLite pragmas + embedded
//! migrations, provenance hashing and the `/healthz` payload shape.

use anyhow::{Context, Result};
use rusqlite::Connection;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Resolve `--data-dir`, the environment override, or the default per-port path.
pub fn resolve_data_dir(port_id: &str, cli_data_dir: Option<&Path>) -> Result<PathBuf> {
    let dir = if let Some(path) = cli_data_dir {
        path.to_path_buf()
    } else if let Ok(env_dir) = std::env::var("MTG_PORTS_DATA_DIR") {
        PathBuf::from(env_dir).join(port_id)
    } else {
        let home = std::env::var_os("HOME").context("HOME is not set")?;
        PathBuf::from(home)
            .join(".local/share/mtg-ports")
            .join(port_id)
    };
    fs::create_dir_all(&dir).with_context(|| format!("create data dir {}", dir.display()))?;
    let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
    Ok(dir)
}

pub fn db_path(data_dir: &Path) -> PathBuf {
    data_dir.join("port.sqlite3")
}

/// Open SQLite with WAL, foreign keys, busy timeout, restrictive modes and
/// idempotent embedded migrations. Each migration is applied once and tracked
/// in `schema_migrations`.
pub fn open_db(data_dir: &Path, migrations: &[(&str, &str)]) -> Result<Connection> {
    let path = db_path(data_dir);
    let conn = Connection::open(&path).with_context(|| format!("open {}", path.display()))?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version TEXT PRIMARY KEY,
            applied_at TEXT NOT NULL DEFAULT (datetime('now'))
        );",
    )?;
    for (version, sql) in migrations {
        let applied: Option<String> = conn
            .query_row(
                "SELECT version FROM schema_migrations WHERE version = ?1",
                [version],
                |row| row.get(0),
            )
            .ok();
        if applied.is_none() {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(sql)
                .with_context(|| format!("apply migration {version}"))?;
            tx.execute(
                "INSERT INTO schema_migrations(version) VALUES (?1)",
                [version],
            )?;
            tx.commit()?;
        }
    }
    let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    Ok(conn)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

pub fn sha256_file(path: &Path) -> Result<String> {
    let bytes = fs::read(path).with_context(|| format!("read {}", path.display()))?;
    Ok(sha256_hex(&bytes))
}

/// Append a simple provenance record to `<data-dir>/provenance.jsonl`.
pub fn record_provenance(data_dir: &Path, source: &str, sha256: &str, bytes: usize) -> Result<()> {
    use std::io::Write;
    let path = data_dir.join("provenance.jsonl");
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .with_context(|| format!("open {}", path.display()))?;
    let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    writeln!(
        file,
        "{}",
        json!({"source": source, "sha256": sha256, "bytes": bytes})
    )?;
    Ok(())
}

pub fn health_payload(port: &str, extra: Value) -> Value {
    let mut body = json!({
        "status": "ok",
        "port": port,
        "version": VERSION,
        "runtime": "rust-single-binary"
    });
    if let (Value::Object(base), Value::Object(add)) = (&mut body, extra) {
        for (k, v) in add {
            base.insert(k, v);
        }
    }
    body
}
