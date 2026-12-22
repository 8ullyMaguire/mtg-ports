//! Application state, feature-flag configuration, TTL cache and tool result envelopes.

use anyhow::{anyhow, Result};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const PORT_ID: &str = "p17-mtg-mcp-server";

#[derive(Clone, Debug)]
pub struct Config {
    pub data_dir: PathBuf,
    pub enable_17lands: bool,
    pub enable_edhrec: bool,
    pub enable_moxfield: bool,
    pub enable_spicerack: bool,
    pub enable_goldfish: bool,
    pub enable_bulk_data: bool,
    pub enable_rules: bool,
    pub disable_cache: bool,
    pub http_port: u16,
}

fn env_flag(name: &str, default: bool) -> bool {
    match std::env::var(name) {
        Ok(v) => !matches!(v.trim().to_lowercase().as_str(), "0" | "false" | "no" | "off"),
        Err(_) => default,
    }
}

impl Config {
    pub fn from_env(data_dir: PathBuf) -> Self {
        let http_port = std::env::var("MTG_MCP_HTTP_PORT")
            .ok()
            .and_then(|v| v.parse::<u16>().ok())
            .unwrap_or(8000);
        Config {
            data_dir,
            enable_17lands: env_flag("MTG_MCP_ENABLE_17LANDS", true),
            enable_edhrec: env_flag("MTG_MCP_ENABLE_EDHREC", true),
            enable_moxfield: env_flag("MTG_MCP_ENABLE_MOXFIELD", true),
            enable_spicerack: env_flag("MTG_MCP_ENABLE_SPICERACK", true),
            enable_goldfish: env_flag("MTG_MCP_ENABLE_GOLDFISH", true),
            enable_bulk_data: env_flag("MTG_MCP_ENABLE_BULK_DATA", true),
            enable_rules: env_flag("MTG_MCP_ENABLE_RULES", true),
            disable_cache: env_flag("MTG_MCP_DISABLE_CACHE", false),
            http_port,
        }
    }

    pub fn provider_enabled(&self, provider: &str) -> bool {
        match provider {
            "scryfall" | "workflows" | "local" => true,
            "draft" => self.enable_17lands,
            "edhrec" => self.enable_edhrec,
            "moxfield" => self.enable_moxfield,
            "spicerack" => self.enable_spicerack,
            "goldfish" => self.enable_goldfish,
            "bulk" => self.enable_bulk_data,
            "rules" => self.enable_rules,
            _ => true,
        }
    }

    pub fn flag_env_name(provider: &str) -> &'static str {
        match provider {
            "draft" => "MTG_MCP_ENABLE_17LANDS",
            "edhrec" => "MTG_MCP_ENABLE_EDHREC",
            "moxfield" => "MTG_MCP_ENABLE_MOXFIELD",
            "spicerack" => "MTG_MCP_ENABLE_SPICERACK",
            "goldfish" => "MTG_MCP_ENABLE_GOLDFISH",
            "bulk" => "MTG_MCP_ENABLE_BULK_DATA",
            "rules" => "MTG_MCP_ENABLE_RULES",
            _ => "",
        }
    }

    pub fn provider_label(provider: &str) -> &'static str {
        match provider {
            "draft" => "17Lands",
            "edhrec" => "EDHREC",
            "moxfield" => "Moxfield",
            "spicerack" => "Spicerack",
            "goldfish" => "MTGGoldfish",
            "bulk" => "Scryfall bulk data",
            "rules" => "Comprehensive Rules",
            _ => "Provider",
        }
    }

    pub fn as_value(&self) -> Value {
        json!({
            "port": PORT_ID,
            "runtime": "rust-single-binary",
            "version": port_core::VERSION,
            "transport_default": "stdio",
            "http_port": self.http_port,
            "data_dir": self.data_dir.display().to_string(),
            "feature_flags": {
                "MTG_MCP_ENABLE_17LANDS": self.enable_17lands,
                "MTG_MCP_ENABLE_EDHREC": self.enable_edhrec,
                "MTG_MCP_ENABLE_MOXFIELD": self.enable_moxfield,
                "MTG_MCP_ENABLE_SPICERACK": self.enable_spicerack,
                "MTG_MCP_ENABLE_GOLDFISH": self.enable_goldfish,
                "MTG_MCP_ENABLE_BULK_DATA": self.enable_bulk_data,
                "MTG_MCP_ENABLE_RULES": self.enable_rules,
                "MTG_MCP_DISABLE_CACHE": self.disable_cache,
            },
            "ttl_seconds": {
                "scryfall": {"card_by_name": 86400, "card_by_id": 86400, "search_cards": 3600, "rulings": 86400, "sets": 86400},
                "bulk": {"bulk_data_refresh_hours": 12},
                "spellbook": {"find_combos": 86400, "combo_details": 86400, "find_decklist_combos": 43200, "estimate_bracket": 43200},
                "draft": {"card_ratings": 14400, "archetype_stats": 14400},
                "edhrec": {"commander_staples": 86400, "card_synergy": 86400},
                "moxfield": {"deck": 14400, "deck_info": 14400, "search_decks": 3600, "user_decks": 14400},
                "spicerack": {"tournaments": 14400, "tournament_results": 14400, "format_decklists": 14400},
                "goldfish": {"metagame": 21600, "archetype": 43200, "format_staples": 43200, "deck_price": 86400},
                "rules": {"lookup": 604800}
            },
            "tool_count": crate::defs::tool_defs().len(),
            "prompt_count": crate::defs::prompt_defs().len(),
            "resource_count": crate::defs::resource_defs().len(),
        })
    }
}

#[derive(Clone, Debug)]
pub struct ToolOutcome {
    pub text: String,
    pub structured: Value,
    pub is_error: bool,
}

pub fn provider_attribution(provider: &str) -> &'static str {
    match provider {
        "scryfall" => "P01-derived local Scryfall-shaped fixture (mtg-platform m35_bulk_fixture.jsonl); no network calls",
        "bulk" => "local bulk-card fixture (same P01-derived catalogue); rate-limit-free local lookup",
        "spellbook" => "synthetic local combo sample fixture; not Commander Spellbook data and no remote fetch",
        "draft" => "synthetic local draft sample fixture; not 17Lands data and no remote fetch",
        "edhrec" => "synthetic local EDHREC-shaped sample fixture; not EDHREC data and no remote fetch",
        "moxfield" => "synthetic local deck sample fixture; never fetched or scraped from Moxfield",
        "spicerack" => "synthetic local tournament sample fixture; not Spicerack data and no remote fetch",
        "goldfish" => "synthetic local metagame sample fixture; never scraped from MTGGoldfish",
        "rules" => "clean-room rules facts authored locally; concise summaries, not official Comprehensive Rules text",
        "workflows" => "composed from the local fixtures of the providers named in each result",
        "local" => "local binary health check",
        _ => "local fixture",
    }
}

pub fn provider_meta(provider: &str) -> Value {
    json!({
        "provider": provider,
        "source": "local-fixture",
        "attribution": provider_attribution(provider),
        "licence": "GPL-3.0-only; see NOTICE.md",
        "network": false,
    })
}

pub fn tool_ok(provider: &str, mut structured: Value, text: String) -> ToolOutcome {
    let meta = provider_meta(provider);
    if let Value::Object(ref mut map) = structured {
        map.insert("_provenance".to_string(), meta);
    } else {
        structured = json!({"result": structured, "_provenance": meta});
    }
    let footer = format!(
        "\n\nData Sources: {} (provider: {}).",
        provider_attribution(provider),
        provider
    );
    let text = if text.is_empty() {
        footer.trim().to_string()
    } else {
        format!("{text}{footer}")
    };
    ToolOutcome { text, structured, is_error: false }
}

pub fn tool_err(message: &str) -> ToolOutcome {
    tool_err_code(message, "error")
}

pub fn tool_err_code(message: &str, code: &str) -> ToolOutcome {
    ToolOutcome {
        text: format!("Error: {message}"),
        structured: json!({"error": message, "code": code}),
        is_error: true,
    }
}

#[derive(Debug, Default)]
pub struct Cache {
    entries: HashMap<String, (Instant, Duration, ToolOutcome)>,
    pub hits: u64,
    pub misses: u64,
}

impl Cache {
    pub fn get(&mut self, key: &str) -> Option<ToolOutcome> {
        if let Some((at, ttl, value)) = self.entries.get(key) {
            if at.elapsed() <= *ttl {
                return Some(value.clone());
            }
        }
        self.entries.remove(key);
        None
    }
    pub fn insert(&mut self, key: String, outcome: ToolOutcome, ttl: Duration) {
        if self.entries.len() >= 1024 {
            if let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, (at, _, _))| *at)
                .map(|(k, _)| k.clone())
            {
                self.entries.remove(&oldest);
            }
        }
        self.entries.insert(key, (Instant::now(), ttl, outcome));
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn stats(&self) -> Value {
        json!({"entries": self.entries.len(), "hits": self.hits, "misses": self.misses})
    }
}

#[derive(Clone)]
pub struct App {
    pub db: Arc<Mutex<Connection>>,
    pub data_dir: PathBuf,
    pub config: Config,
    pub cache: Arc<Mutex<Cache>>,
    pub tool_calls: Arc<Mutex<u64>>,
}

pub fn ttl_for(provider: &str, tool: &str) -> Duration {
    let secs: u64 = match provider {
        "scryfall" => match tool {
            "scryfall_search_cards" => 3600,
            _ => 86400,
        },
        "bulk" => 43200,
        "spellbook" => match tool {
            "spellbook_find_decklist_combos" | "spellbook_estimate_bracket" => 43200,
            _ => 86400,
        },
        "draft" => 14400,
        "edhrec" => 86400,
        "moxfield" => match tool {
            "moxfield_search_decks" => 3600,
            _ => 14400,
        },
        "spicerack" => 14400,
        "goldfish" => match tool {
            "goldfish_metagame" | "goldfish_format_staples" => 21600,
            "goldfish_deck_price" => 86400,
            _ => 43200,
        },
        "rules" => 604800,
        _ => 0,
    };
    Duration::from_secs(secs)
}

fn canonical_json(v: &Value) -> String {
    match v {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let parts: Vec<String> = keys
                .into_iter()
                .map(|k| format!("{}:{}", serde_json::to_string(k).unwrap_or_default(), canonical_json(&map[k])))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        Value::Array(arr) => {
            let parts: Vec<String> = arr.iter().map(canonical_json).collect();
            format!("[{}]", parts.join(","))
        }
        _ => v.to_string(),
    }
}

impl App {
    pub fn new(conn: Connection, config: Config) -> Self {
        let data_dir = config.data_dir.clone();
        App {
            db: Arc::new(Mutex::new(conn)),
            data_dir,
            config,
            cache: Arc::new(Mutex::new(Cache::default())),
            tool_calls: Arc::new(Mutex::new(0)),
        }
    }

    pub fn ensure_provider(&self, provider: &str) -> Result<()> {
        if self.config.provider_enabled(provider) {
            Ok(())
        } else {
            Err(anyhow!(
                "{} is disabled. Set {}=true to enable it.",
                Config::provider_label(provider),
                Config::flag_env_name(provider)
            ))
        }
    }

    pub fn run_tool(&self, name: &str, args: &Value) -> ToolOutcome {
        let def = match crate::defs::tool_defs().into_iter().find(|d| d.name == name) {
            Some(d) => d,
            None => return tool_err_code(&format!("unknown tool: {name}"), "unknown_tool"),
        };
        if !self.config.provider_enabled(def.provider) {
            return tool_err_code(
                &format!(
                    "{} is disabled. Set {}=true to enable it.",
                    Config::provider_label(def.provider),
                    Config::flag_env_name(def.provider)
                ),
                "provider_disabled",
            );
        }
        let ttl = ttl_for(def.provider, name);
        let key = format!("{}:{}:{}", def.provider, name, canonical_json(args));
        if !self.config.disable_cache && !ttl.is_zero() {
            let hit = {
                let mut cache = self.cache.lock().unwrap();
                let found = cache.get(&key);
                if found.is_some() {
                    cache.hits += 1;
                } else {
                    cache.misses += 1;
                }
                found
            };
            if let Some(outcome) = hit {
                *self.tool_calls.lock().unwrap() += 1;
                return outcome;
            }
        }
        *self.tool_calls.lock().unwrap() += 1;
        let outcome = match crate::tools::dispatch_tool(self, name, args) {
            Ok(o) => o,
            Err(e) => tool_err(&e.to_string()),
        };
        if !self.config.disable_cache && !ttl.is_zero() && !outcome.is_error {
            let mut cache = self.cache.lock().unwrap();
            cache.insert(key, outcome.clone(), ttl);
        }
        outcome
    }

    pub fn cache_stats(&self) -> Value {
        let cache = self.cache.lock().unwrap();
        cache.stats()
    }

    pub fn tool_call_count(&self) -> u64 {
        *self.tool_calls.lock().unwrap()
    }
}

/// Convenience for structured health/config payloads.
pub fn json_object(pairs: Vec<(&str, Value)>) -> Value {
    let mut m = Map::new();
    for (k, v) in pairs {
        m.insert(k.to_string(), v);
    }
    Value::Object(m)
}
